//! One backend's link: hello, welcome, then triggers out, acks and calls in.

use std::sync::Arc;
use std::time::Duration;

use std::collections::HashMap;

use floor::link::{Call, Reply, ToBackend, ToFloor, VERSION, Welcome, decode, encode, read_frame};
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;

use crate::{EngineState, check_specs};

/// How long a new connection has to say hello.
const HELLO_WITHIN: Duration = Duration::from_secs(5);
/// Frames waiting to go to one backend.
const OUTBOX: usize = 4096;
/// Realtime subscriptions one backend may hold.
const MAX_SUBSCRIPTIONS: usize = 1000;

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
    // A token outlives its project otherwise, and reaches whatever takes the project's name.
    match engine
        .services()
        .is_project(&who.project, who.project_id)
        .await
    {
        Ok(true) => {}
        Ok(false) => {
            tracing::warn!(project = %who.project, backend = %hello.name, "a backend of a deleted project was refused");
            let _ = wr
                .write_all(&refuse(format!("the project {} was deleted", who.project)))
                .await;
            return;
        }
        // The backend tries again; a refusal would stop it.
        Err(e) => {
            tracing::warn!(project = %who.project, error = %e, "couldn't check a backend's project");
            return;
        }
    }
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
    let close = Arc::new(tokio::sync::Notify::new());
    let conn = engine.connect(
        &who,
        hello.name.clone(),
        hello.pid,
        specs,
        tx.clone(),
        close.clone(),
    );
    let mut who = who;
    who.link = engine.link_name(conn);
    let mut subs: HashMap<u64, tokio::task::AbortHandle> = HashMap::new();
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
        let frame = tokio::select! {
            f = read_frame(&mut rd) => f,
            () = close.notified() => break,
        };
        let msg = match frame {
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
            ToFloor::Call {
                id,
                call: Call::Subscribe { sub, channels, org },
            } => {
                let result = subscribe(&engine, &who, &tx, &mut subs, sub, &channels, org);
                let _ = tx.send(ToBackend::Reply { id, result }).await;
            }
            ToFloor::Call {
                id,
                call: Call::Unsubscribe { sub },
            } => {
                if let Some(h) = subs.remove(&sub) {
                    h.abort();
                }
                let _ = tx
                    .send(ToBackend::Reply {
                        id,
                        result: Ok(Reply::Done),
                    })
                    .await;
            }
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

    for (_, h) in subs.drain() {
        h.abort();
    }
    engine.disconnect(&who.project, conn);
    engine.services().link_closed(&who).await;
    writer.abort();
    tracing::info!(project = %who.project, backend = %hello.name, "a backend disconnected");
}

/// Starts forwarding the project's realtime messages on `channels` to this backend, tagged
/// `sub`. A backend that doesn't keep up misses messages (its outbox is shared with triggers,
/// which must not wait behind them) and is told with `_lagged`.
fn subscribe(
    engine: &EngineState,
    who: &crate::Who,
    tx: &mpsc::Sender<ToBackend>,
    subs: &mut HashMap<u64, tokio::task::AbortHandle>,
    sub: u64,
    channels: &[String],
    org: Option<String>,
) -> Result<Reply, String> {
    if subs.contains_key(&sub) {
        return Err(format!("invalid: subscription {sub} is already open"));
    }
    if subs.len() >= MAX_SUBSCRIPTIONS {
        return Err(format!(
            "too_many: a backend holds at most {MAX_SUBSCRIPTIONS} realtime subscriptions"
        ));
    }
    let patterns = floor_realtime::hub::parse_patterns(&who.project, &channels.join(","))
        .map_err(|e| format!("invalid: {e}"))?;
    if patterns.is_empty() {
        return Err("invalid: name at least one channel".into());
    }
    let Some(mut rx) = engine.services().realtime(&who.project) else {
        return Err("realtime isn't available".into());
    };
    let tx = tx.clone();
    let task = tokio::spawn(async move {
        use tokio::sync::broadcast::error::RecvError;
        let mut missed: u64 = 0;
        loop {
            let m = match rx.recv().await {
                Ok(m) => m,
                Err(RecvError::Lagged(n)) => {
                    missed += n;
                    continue;
                }
                Err(RecvError::Closed) => break,
            };
            if !patterns.iter().any(|p| p.matches(&m.channel)) {
                continue;
            }
            if let (Some(want), Some(has)) = (&org, &m.org)
                && **has != **want
            {
                continue;
            }
            let at = (m.at.unix_timestamp_nanos() / 1_000_000) as i64;
            if missed > 0 {
                let lagged = ToBackend::Realtime {
                    sub,
                    channel: "_lagged".into(),
                    json: format!("{{\"missed\":{missed}}}"),
                    at,
                };
                match tx.try_send(lagged) {
                    Ok(()) => missed = 0,
                    Err(mpsc::error::TrySendError::Closed(_)) => break,
                    Err(mpsc::error::TrySendError::Full(_)) => {
                        missed += 1;
                        continue;
                    }
                }
            }
            let msg = ToBackend::Realtime {
                sub,
                channel: m.channel.clone(),
                json: m.data.to_string(),
                at,
            };
            match tx.try_send(msg) {
                Ok(()) => {}
                Err(mpsc::error::TrySendError::Full(_)) => missed += 1,
                Err(mpsc::error::TrySendError::Closed(_)) => break,
            }
        }
    });
    subs.insert(sub, task.abort_handle());
    Ok(Reply::Done)
}
