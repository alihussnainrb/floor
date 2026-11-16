//! One backend's link: hello, welcome, then triggers out, acks and calls in.

use std::time::Duration;

use floor::link::{ToBackend, ToFloor, VERSION, Welcome, decode, encode, read_frame};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;

use crate::{EngineState, check_specs};

/// How long a new connection has to say hello.
const HELLO_WITHIN: Duration = Duration::from_secs(5);
/// Frames waiting to go to one backend.
const OUTBOX: usize = 4096;

/// Takes backends' connections at the engine's `listen` address until floord stops.
pub async fn serve(engine: EngineState) -> anyhow::Result<()> {
    let listen = engine.config().listen.clone();
    if let Some(path) = listen.strip_prefix("unix:") {
        #[cfg(unix)]
        {
            let _ = std::fs::remove_file(path);
            if let Some(dir) = std::path::Path::new(path).parent() {
                std::fs::create_dir_all(dir)?;
            }
            let listener = tokio::net::UnixListener::bind(path)?;
            // Deployed backends run as users of their own (floor-app@'s DynamicUser): they may
            // connect, and a connection still needs a sealed token to get anywhere.
            {
                use std::os::unix::fs::PermissionsExt as _;
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o666))?;
            }
            tracing::info!(%listen, "the engine takes backends");
            loop {
                let (stream, _) = listener.accept().await?;
                tokio::spawn(handle(engine.clone(), stream));
            }
        }
        #[cfg(not(unix))]
        {
            let _ = path;
            anyhow::bail!("engine.listen {listen:?}: Unix sockets need Unix; use 127.0.0.1:<port>");
        }
    }
    let listener = tokio::net::TcpListener::bind(&listen).await?;
    tracing::info!(%listen, "the engine takes backends");
    loop {
        let (stream, peer) = listener.accept().await?;
        if !peer.ip().is_loopback() {
            tracing::warn!(%peer, "refused a link connection from another machine");
            continue;
        }
        let _ = stream.set_nodelay(true);
        tokio::spawn(handle(engine.clone(), stream));
    }
}

/// One connection, start to end.
pub async fn handle<S>(engine: EngineState, stream: S)
where
    S: AsyncRead + AsyncWrite + Send + 'static,
{
    let (mut rd, mut wr) = tokio::io::split(stream);
    let refuse = |reason: String| encode(&ToBackend::Refused { reason }).unwrap_or_default();

    let hello = match tokio::time::timeout(HELLO_WITHIN, read_frame(&mut rd)).await {
        Ok(Ok(Some(body))) => match decode::<ToFloor>(&body) {
            Ok(ToFloor::Hello(h)) => h,
            _ => {
                let _ = wr
                    .write_all(&refuse("the first message must be a hello".into()))
                    .await;
                return;
            }
        },
        _ => return,
    };
    if hello.version != VERSION {
        let _ = wr
            .write_all(&refuse(format!(
                "this floord speaks link version {VERSION}, not {}",
                hello.version
            )))
            .await;
        return;
    }
    let who = match engine.verify_token(&hello.token) {
        Ok(w) => w,
        Err(e) => {
            tracing::warn!(backend = %hello.name, "a backend's link token was refused");
            let _ = wr.write_all(&refuse(e)).await;
            return;
        }
    };
    let specs = match check_specs(&who.project, hello.triggers) {
        Ok(s) => s,
        Err(e) => {
            let _ = wr.write_all(&refuse(e)).await;
            return;
        }
    };
    let welcome = ToBackend::Welcome(Welcome {
        version: VERSION,
        project: who.project.clone(),
        deployment: who.deployment.clone(),
    });
    match encode(&welcome) {
        Ok(f) if wr.write_all(&f).await.is_ok() => {}
        _ => return,
    }

    let (tx, mut out) = mpsc::channel::<ToBackend>(OUTBOX);
    let conn = engine.connect(&who, hello.name.clone(), hello.pid, specs, tx.clone());
    tracing::info!(project = %who.project, backend = %hello.name, pid = hello.pid, deployment = ?who.deployment, "a backend connected");

    let writer = tokio::spawn(async move {
        while let Some(msg) = out.recv().await {
            let Ok(frame) = encode(&msg) else { continue };
            if wr.write_all(&frame).await.is_err() {
                break;
            }
        }
    });

    loop {
        let msg = match read_frame(&mut rd).await {
            Ok(Some(body)) => match decode::<ToFloor>(&body) {
                Ok(m) => m,
                Err(e) => {
                    tracing::warn!(project = %who.project, error = %e, "a backend sent a frame that didn't decode");
                    break;
                }
            },
            Ok(None) => break,
            Err(e) => {
                tracing::debug!(project = %who.project, error = %e, "a backend's link ended");
                break;
            }
        };
        match msg {
            ToFloor::Ready => engine.ready(&who.project, conn),
            ToFloor::Ack { id, error } => engine.ack(&who.project, conn, id, error),
            ToFloor::Call { id, call } => {
                let (engine, who, tx) = (engine.clone(), who.clone(), tx.clone());
                tokio::spawn(async move {
                    let result = engine.services().call(&who, call).await;
                    let _ = tx.send(ToBackend::Reply { id, result }).await;
                });
            }
            ToFloor::Hello(_) => break,
        }
    }

    engine.disconnect(&who.project, conn);
    writer.abort();
    tracing::info!(project = %who.project, backend = %hello.name, "a backend disconnected");
}
