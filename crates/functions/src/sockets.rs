//! The project's database, as a socket in the instance's folder. An instance can't reach the
//! server's loopback, where Postgres listens; this socket goes to its own project's Postgres and
//! nowhere else. Postgres still asks for the project's password.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use tokio::net::{TcpStream, UnixListener};
use tokio::sync::Semaphore;
use tokio::task::JoinHandle;
use url::Url;

/// What clients look for in the folder `host` names in a database URL.
pub(crate) const POSTGRES: &str = ".s.PGSQL.5432";
/// Connections one instance may have open; more wait for one of them to close.
const MAX_CONNECTIONS: usize = 20;
const CONNECT_WITHIN: Duration = Duration::from_secs(5);

/// A database URL as the server has it: the address to connect to, and the URL for an instance,
/// through the socket in `folder`.
pub(crate) fn through_socket(url: &str, folder: &str) -> Result<(String, String), String> {
    let mut u = Url::parse(url).map_err(|e| format!("the project's database URL: {e}"))?;
    let host = u
        .host_str()
        .ok_or("the project's database URL has no host")?;
    let to = format!("{host}:{}", u.port().unwrap_or(5432));
    let rest: Vec<(String, String)> = u
        .query_pairs()
        // On a socket there's nothing for TLS to protect, and Postgres refuses it there.
        .filter(|(k, _)| k != "sslmode" && k != "host")
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    let bad = |()| "the project's database URL can't be changed".to_owned();
    u.set_host(Some("localhost")).map_err(|e| e.to_string())?;
    u.set_port(None).map_err(bad)?;
    u.query_pairs_mut()
        .clear()
        .extend_pairs(rest)
        .append_pair("host", folder);
    Ok((to, u.into()))
}

/// Passes connections on the socket at `path` to `to`, until it's dropped.
pub(crate) struct Forward(JoinHandle<()>);

impl Drop for Forward {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub(crate) fn forward(path: &Path, to: String) -> std::io::Result<Forward> {
    use std::os::unix::fs::PermissionsExt as _;

    let listener = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o666))?;
    let free = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    Ok(Forward(tokio::spawn(async move {
        // Ends the connections with the listener.
        let mut open = tokio::task::JoinSet::new();
        loop {
            let Ok(place) = free.clone().acquire_owned().await else {
                return;
            };
            while open.try_join_next().is_some() {}
            let mut from = match listener.accept().await {
                Ok((s, _)) => s,
                Err(e) => {
                    tracing::warn!(error = %e, "a function's database socket");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                }
            };
            let to = to.clone();
            open.spawn(async move {
                let _place = place;
                match tokio::time::timeout(CONNECT_WITHIN, TcpStream::connect(&to)).await {
                    Ok(Ok(mut db)) => {
                        let _ = db.set_nodelay(true);
                        let _ = tokio::io::copy_bidirectional(&mut from, &mut db).await;
                    }
                    Ok(Err(e)) => {
                        tracing::warn!(error = %e, "a function's database can't be reached")
                    }
                    Err(_) => tracing::warn!("a function's database doesn't answer"),
                }
            });
        }
    })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    #[test]
    fn the_url_goes_through_the_socket_with_the_rest_as_it_was() {
        let (to, url) = through_socket(
            "postgres://gate:p%40ss@127.0.0.1:6432/gate?sslmode=disable&application_name=x",
            "/run/floor",
        )
        .unwrap();
        assert_eq!(to, "127.0.0.1:6432");
        assert_eq!(
            url,
            "postgres://gate:p%40ss@localhost/gate?application_name=x&host=%2Frun%2Ffloor"
        );
        let (to, _) = through_socket("postgres://u:p@db.internal/x", "/run/floor").unwrap();
        assert_eq!(to, "db.internal:5432");
        assert!(through_socket("nope", "/run/floor").is_err());
    }

    #[tokio::test]
    async fn bytes_go_both_ways_and_stop_with_it() {
        let echo = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let to = echo.local_addr().unwrap().to_string();
        tokio::spawn(async move {
            loop {
                let (mut s, _) = echo.accept().await.unwrap();
                tokio::spawn(async move {
                    let (mut r, mut w) = s.split();
                    let _ = tokio::io::copy(&mut r, &mut w).await;
                });
            }
        });
        let path = std::env::temp_dir().join(format!("floor-{}", uuid::Uuid::now_v7().simple()));
        let f = forward(&path, to).unwrap();
        let mut c = tokio::net::UnixStream::connect(&path).await.unwrap();
        c.write_all(b"hello").await.unwrap();
        let mut b = [0; 5];
        c.read_exact(&mut b).await.unwrap();
        assert_eq!(&b, b"hello");
        drop(f);
        // Its open connections go with it.
        let n = tokio::time::timeout(Duration::from_secs(2), c.read(&mut b)).await;
        assert!(matches!(n, Ok(Ok(0) | Err(_))), "{n:?}");
        std::fs::remove_file(path).unwrap();
    }
}
