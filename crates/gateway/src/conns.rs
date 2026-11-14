//! Limits on the gateway's connections themselves:
//! - how many one address may hold open;
//! - closing a connection that has carried nothing for a while (an HTTP/2 or keep-alive
//!   connection with nothing to do, a client that stopped sending its body).

use std::collections::HashMap;
use std::io;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::time::{Instant, Sleep};

/// Open connections one address may hold (per listener). Cloudflare's addresses and this
/// machine aren't counted: everything arriving through Cloudflare comes from a few of them.
pub const PER_ADDRESS: usize = 256;

/// A connection that carries nothing either way for this long is closed. SSE streams send a
/// heartbeat every 15 s and MQTT clients ping, so only truly idle connections go.
pub const IDLE: Duration = Duration::from_secs(300);

/// The key an address is counted under: IPv4 (also as IPv4-mapped IPv6) as itself, IPv6 by
/// its /64 (one customer's network).
pub fn bucket(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(v6) => {
            let s = v6.segments();
            IpAddr::from([s[0], s[1], s[2], s[3], 0, 0, 0, 0])
        }
        v4 => v4,
    }
}

#[derive(Default, Clone)]
pub struct PerAddress(Arc<Mutex<HashMap<IpAddr, usize>>>);

/// Held for as long as its connection is open.
pub struct Slot {
    of: PerAddress,
    key: IpAddr,
}

impl PerAddress {
    /// A slot for a new connection from `ip`, or `None` when it already holds `max`.
    pub fn acquire(&self, ip: IpAddr, max: usize) -> Option<Slot> {
        let key = bucket(ip);
        let mut m = self.0.lock().expect("connections lock");
        let n = m.entry(key).or_insert(0);
        if *n >= max {
            return None;
        }
        *n += 1;
        Some(Slot {
            of: self.clone(),
            key,
        })
    }

    #[cfg(test)]
    fn open(&self, ip: IpAddr) -> usize {
        self.0
            .lock()
            .expect("connections lock")
            .get(&bucket(ip))
            .copied()
            .unwrap_or(0)
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut m = self.of.0.lock().expect("connections lock");
        if let Some(n) = m.get_mut(&self.key) {
            *n -= 1;
            if *n == 0 {
                m.remove(&self.key);
            }
        }
    }
}

/// A connection that fails once nothing has moved through it for `idle`.
pub struct IdleIo<T> {
    inner: T,
    idle: Duration,
    deadline: Pin<Box<Sleep>>,
}

impl<T> IdleIo<T> {
    pub fn new(inner: T, idle: Duration) -> Self {
        Self {
            inner,
            idle,
            deadline: Box::pin(tokio::time::sleep(idle)),
        }
    }

    fn touched(&mut self) {
        self.deadline.as_mut().reset(Instant::now() + self.idle);
    }

    fn lapsed(&mut self, cx: &mut Context<'_>) -> bool {
        self.deadline.as_mut().poll(cx).is_ready()
    }
}

fn idle_error() -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, "the connection was idle")
}

impl<T: AsyncRead + Unpin> AsyncRead for IdleIo<T> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        match Pin::new(&mut self.inner).poll_read(cx, buf) {
            Poll::Ready(Ok(())) => {
                if buf.filled().len() > before {
                    self.touched();
                }
                Poll::Ready(Ok(()))
            }
            Poll::Pending if self.lapsed(cx) => Poll::Ready(Err(idle_error())),
            other => other,
        }
    }
}

impl<T: AsyncWrite + Unpin> AsyncWrite for IdleIo<T> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        match Pin::new(&mut self.inner).poll_write(cx, buf) {
            Poll::Ready(Ok(n)) => {
                if n > 0 {
                    self.touched();
                }
                Poll::Ready(Ok(n))
            }
            // A client that stopped reading is as idle as one that stopped sending.
            Poll::Pending if self.lapsed(cx) => Poll::Ready(Err(idle_error())),
            other => other,
        }
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn addresses_are_counted_per_customer() {
        let p = PerAddress::default();
        let a: IpAddr = "203.0.113.5".parse().unwrap();
        let mapped: IpAddr = "::ffff:203.0.113.5".parse().unwrap();
        let s1 = p.acquire(a, 2).unwrap();
        let _s2 = p.acquire(mapped, 2).unwrap();
        assert!(p.acquire(a, 2).is_none(), "IPv4-mapped is the same address");
        drop(s1);
        assert_eq!(p.open(a), 1);
        // One /64 is one customer; another /64 isn't.
        let v6a: IpAddr = "2001:db8:1:2::1".parse().unwrap();
        let v6b: IpAddr = "2001:db8:1:2::ffff".parse().unwrap();
        let v6c: IpAddr = "2001:db8:1:3::1".parse().unwrap();
        let _x = p.acquire(v6a, 1).unwrap();
        assert!(p.acquire(v6b, 1).is_none());
        assert!(p.acquire(v6c, 1).is_some());
    }

    #[tokio::test]
    async fn idle_connections_close() {
        let (client, server) = tokio::io::duplex(64);
        let mut io = IdleIo::new(server, Duration::from_millis(300));
        let mut client = client;
        client.write_all(b"hi").await.unwrap();
        let mut b = [0u8; 2];
        io.read_exact(&mut b).await.unwrap();
        // Activity keeps it open; a quiet spell closes it.
        tokio::time::sleep(Duration::from_millis(200)).await;
        client.write_all(b"x").await.unwrap();
        io.read_exact(&mut b[..1]).await.unwrap();
        let started = tokio::time::Instant::now();
        let err = io.read(&mut b).await.unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::TimedOut);
        assert!(started.elapsed() >= Duration::from_millis(250));
    }
}
