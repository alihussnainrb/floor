//! A connection to Postgres that hangs up once the server has sent more than an allowed size.
//!
//! The SQL editor needs it, and whatever else runs a customer's SQL: Postgres sends one value of up to 1 GB as one message (a row, an
//! error, a notice), and sqlx reads a whole message into memory before anyone can look at it.
//! Nothing in Postgres holds that back for every kind of statement. So the bytes come through a
//! relay on a socket only Floor can open, which counts them.

use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use sqlx::postgres::PgConnectOptions;
use sqlx::{Connection, PgConnection};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpStream, UnixListener, UnixStream};

/// Whether the connection was cut because the server sent too much.
#[derive(Clone, Default)]
pub struct Over(Arc<AtomicBool>);

impl Over {
    pub fn is(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// The folder of the relay's socket, gone when dropped (a connection made stays).
struct Folder(PathBuf);

impl Folder {
    fn new() -> std::io::Result<Self> {
        let id = getrandom::u32().map_err(std::io::Error::other)?;
        let path = std::env::temp_dir().join(format!("floor-sql-{id:08x}"));
        std::fs::DirBuilder::new().mode(0o700).create(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Connects as `opts` says, for at most `most` bytes of answers.
pub async fn connect(
    opts: &PgConnectOptions,
    most: u64,
) -> Result<(PgConnection, Over), sqlx::Error> {
    let folder = Folder::new()?;
    let name = format!(".s.PGSQL.{}", opts.get_port());
    let listener = UnixListener::bind(folder.0.join(&name))?;
    let over = Over::default();
    let host = opts.get_host().to_owned();
    // As sqlx reads them: a folder of sockets, by itself or as the host.
    let socket = opts
        .get_socket()
        .cloned()
        .or_else(|| host.starts_with('/').then(|| PathBuf::from(&host)))
        .map(|folder| folder.join(&name));
    let port = opts.get_port();
    let cut = over.clone();
    tokio::spawn(async move {
        let accepted = tokio::time::timeout(Duration::from_secs(10), listener.accept()).await;
        let Ok(Ok((near, _))) = accepted else {
            return;
        };
        let relayed = match &socket {
            Some(path) => relay_to_socket(near, path, most, &cut).await,
            None => match TcpStream::connect((host.as_str(), port)).await {
                Ok(far) => {
                    let _ = far.set_nodelay(true);
                    relay(near, far, most, &cut).await;
                    Ok(())
                }
                Err(e) => Err(e),
            },
        };
        if let Err(e) = relayed {
            tracing::warn!(error = %e, "couldn't reach a project's database server");
        }
    });
    let conn = PgConnection::connect_with(&opts.clone().socket(&folder.0)).await?;
    Ok((conn, over))
}

async fn relay_to_socket(
    near: UnixStream,
    path: &Path,
    most: u64,
    over: &Over,
) -> std::io::Result<()> {
    relay(near, UnixStream::connect(path).await?, most, over).await;
    Ok(())
}

/// Copies both ways until either side hangs up, or the server sent more than `most` bytes.
async fn relay(near: UnixStream, far: impl AsyncRead + AsyncWrite, most: u64, over: &Over) {
    let (mut from_near, mut to_near) = near.into_split();
    let (mut from_far, mut to_far) = tokio::io::split(far);
    let asks = async {
        let _ = tokio::io::copy(&mut from_near, &mut to_far).await;
        let _ = to_far.shutdown().await;
    };
    let answers = async {
        let mut left = most;
        let mut buf = vec![0; 64 * 1024];
        loop {
            let n = match from_far.read(&mut buf).await {
                Ok(0) | Err(_) => return,
                Ok(n) => n,
            };
            let Some(rest) = left.checked_sub(n as u64) else {
                over.0.store(true, Ordering::Release);
                return;
            };
            left = rest;
            if to_near.write_all(&buf[..n]).await.is_err() {
                return;
            }
        }
    };
    tokio::select! {
        () = asks => {}
        () = answers => {}
    }
}
