//! Connections to upstreams on this machine. Apps share its loopback, so a port says nothing of
//! who answers on it: before a new connection carries a request, floord's deploys confirm that
//! the app the port belongs to is the one listening there ([`GatewayState::set_port_check`]).
//!
//! [`GatewayState::set_port_check`]: crate::GatewayState::set_port_check

use std::future::Future;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::{Arc, RwLock};
use std::task::{Context, Poll};

use http::Uri;
use hyper_util::client::legacy::connect::HttpConnector;
use hyper_util::rt::TokioIo;
use tokio::net::TcpStream;
use tower::Service;

use crate::proxy::BoxError;

/// Whether the right program listens on this port of this machine, or what's wrong. None: the
/// port isn't an app's, and needs no check.
pub type PortCheck = Arc<dyn Fn(u16) -> Option<Checking> + Send + Sync>;
type Checking = Pin<Box<dyn Future<Output = Result<(), String>> + Send>>;

#[derive(Clone)]
pub(crate) struct Connect {
    http: HttpConnector,
    check: Arc<RwLock<Option<PortCheck>>>,
}

impl Connect {
    pub(crate) fn new(http: HttpConnector, check: Arc<RwLock<Option<PortCheck>>>) -> Self {
        Self { http, check }
    }
}

impl Service<Uri> for Connect {
    type Response = TokioIo<TcpStream>;
    type Error = BoxError;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, BoxError>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), BoxError>> {
        self.http.poll_ready(cx).map_err(Into::into)
    }

    fn call(&mut self, uri: Uri) -> Self::Future {
        let connecting = self.http.call(uri.clone());
        let check = self.check.read().expect("port check lock").clone();
        let confirm = move |address: IpAddr, port: u16| {
            address
                .to_canonical()
                .is_loopback()
                .then(|| check.as_ref()?(port))
                .flatten()
        };
        Box::pin(async move {
            // Before and after: listening only while the connection is made isn't enough.
            if let Some(address) = uri.host().and_then(|h| h.parse().ok())
                && let Some(checking) = confirm(address, uri.port_u16().unwrap_or(80))
            {
                checking.await?;
            }
            let stream = connecting.await?;
            let peer = stream.inner().peer_addr()?;
            if let Some(checking) = confirm(peer.ip(), peer.port()) {
                checking.await?;
            }
            Ok(stream)
        })
    }
}
