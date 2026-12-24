//! MQTT over TLS: devices connect to `<mqtt hostname>:8883`; the gateway ends TLS with that
//! hostname's certificate and passes the bytes to the broker's plain listener. Only Floor's own
//! hostname, the addresses of projects with devices (for that project's devices only) and those
//! with an `mqtt` route are accepted. With `mqtt_proxy_protocol`, a PROXY protocol v2 header
//! tells the broker the device's real address.

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio_rustls::TlsAcceptor;

use crate::GatewayState;

/// For TLS. On a 2G or satellite link it takes several slow round trips, with some lost.
const HANDSHAKE: Duration = Duration::from_secs(30);

pub(crate) async fn serve(
    state: GatewayState,
    listener: TcpListener,
    acceptor: TlsAcceptor,
    mut stop: watch::Receiver<bool>,
) -> anyhow::Result<()> {
    let upstream: Arc<str> = state
        .config
        .mqtt_upstream
        .clone()
        .unwrap_or_default()
        .into();
    loop {
        let (tcp, peer) = tokio::select! {
            r = listener.accept() => match r {
                Ok(c) => c,
                Err(e) => {
                    tracing::warn!(error = %e, "mqtts accept failed");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                }
            },
            () = crate::stopped(&mut stop) => return Ok(()),
        };
        let state = state.clone();
        let acceptor = acceptor.clone();
        let upstream = upstream.clone();
        let stop = stop.clone();
        tokio::spawn(async move {
            if let Err(e) = connection(&state, tcp, peer, acceptor, &upstream, stop).await {
                tracing::debug!(%peer, error = %e, "mqtts connection ended");
            }
        });
    }
}

async fn connection(
    state: &GatewayState,
    tcp: TcpStream,
    peer: SocketAddr,
    acceptor: TlsAcceptor,
    upstream: &str,
    mut stop: watch::Receiver<bool>,
) -> anyhow::Result<()> {
    let local = tcp.local_addr()?;
    let mut tls = tokio::time::timeout(HANDSHAKE, acceptor.accept(tcp)).await??;
    let host = tls
        .get_ref()
        .1
        .server_name()
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let floors = state.config.server_hostname.as_ref() == Some(&host);
    let table = state.table();
    // A project's own address, for its devices only: the broker checks, which knows whose they
    // are. An `mqtt` route is an operator's, and takes any project's.
    let project = if floors || table.is_mqtt_host(&host) {
        None
    } else if let Some(address) = table.address(&host) {
        address.route.project.clone()
    } else {
        let _ = tls.shutdown().await;
        anyhow::bail!("{host:?} is not an MQTT hostname");
    };
    if project.is_some() && !state.config.mqtt_proxy_protocol {
        let _ = tls.shutdown().await;
        anyhow::bail!("{host:?} needs gateway.mqtt_proxy_protocol, to tell the broker its project");
    }
    let mut broker =
        tokio::time::timeout(Duration::from_secs(5), TcpStream::connect(upstream)).await??;
    broker.set_nodelay(true)?;
    if state.config.mqtt_proxy_protocol {
        broker
            .write_all(&proxy_v2(peer, local, &host, project.as_deref()))
            .await?;
    }
    state.mqtt_open.fetch_add(1, Ordering::Relaxed);
    metrics::gauge!("floor_gateway_mqtt_connections").increment(1.0);
    tracing::debug!(%peer, %host, "mqtts connected");
    let result = tokio::select! {
        r = tokio::io::copy_bidirectional(&mut tls, &mut broker) => r.map(|_| ()),
        () = crate::stopped(&mut stop) => Ok(()),
    };
    state.mqtt_open.fetch_sub(1, Ordering::Relaxed);
    metrics::gauge!("floor_gateway_mqtt_connections").decrement(1.0);
    Ok(result?)
}

/// The PROXY v2 fields the broker reads (the same values as in floor-mqtt, which the gateway
/// doesn't otherwise need): the hostname the device asked for, and whose address that is.
const AUTHORITY: u8 = 0x02;
const PROJECT: u8 = 0xe0;

/// A PROXY protocol v2 header for a TCP connection from `src` to `dst`, made to `host`.
pub(crate) fn proxy_v2(
    src: SocketAddr,
    dst: SocketAddr,
    host: &str,
    project: Option<&str>,
) -> Vec<u8> {
    let mut fields = Vec::new();
    for (kind, value) in [(AUTHORITY, Some(host)), (PROJECT, project)] {
        if let Some(v) = value {
            fields.push(kind);
            fields.extend_from_slice(&(v.len() as u16).to_be_bytes());
            fields.extend_from_slice(v.as_bytes());
        }
    }
    let len = |addresses: u16| (addresses + fields.len() as u16).to_be_bytes();
    const SIG: [u8; 12] = *b"\r\n\r\n\0\r\nQUIT\n";
    let mut out = SIG.to_vec();
    out.push(0x21); // version 2, PROXY
    let (src, dst) = match (src, dst) {
        (SocketAddr::V4(s), SocketAddr::V4(d)) => {
            out.push(0x11); // TCP over IPv4
            out.extend_from_slice(&len(12));
            out.extend_from_slice(&s.ip().octets());
            out.extend_from_slice(&d.ip().octets());
            (s.port(), d.port())
        }
        (s, d) => {
            let v6 = |a: SocketAddr| match a {
                SocketAddr::V4(v4) => v4.ip().to_ipv6_mapped(),
                SocketAddr::V6(v6) => *v6.ip(),
            };
            out.push(0x21); // TCP over IPv6
            out.extend_from_slice(&len(36));
            out.extend_from_slice(&v6(s).octets());
            out.extend_from_slice(&v6(d).octets());
            (s.port(), d.port())
        }
    };
    out.extend_from_slice(&src.to_be_bytes());
    out.extend_from_slice(&dst.to_be_bytes());
    out.extend_from_slice(&fields);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_header_v4() {
        let h = proxy_v2(
            "203.0.113.7:51000".parse().unwrap(),
            "10.0.0.2:8883".parse().unwrap(),
            "a.example",
            Some("sl"),
        );
        let fields = b"\x02\x00\x09a.example\xe0\x00\x02sl";
        assert_eq!(h.len(), 16 + 12 + fields.len());
        assert_eq!(&h[12..16], &[0x21, 0x11, 0, 12 + fields.len() as u8]);
        assert_eq!(&h[28..], fields);
        assert_eq!(&h[16..20], &[203, 0, 113, 7]);
        assert_eq!(&h[24..26], &51000u16.to_be_bytes());
        let h6 = proxy_v2(
            "[::1]:5".parse().unwrap(),
            "10.0.0.2:8883".parse().unwrap(),
            "b.example",
            None,
        );
        assert_eq!(h6.len(), 16 + 36 + 12);
        assert_eq!(h6[13], 0x21);
    }
}
