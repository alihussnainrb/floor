//! MQTT over WebSocket (`/mqtt`, subprotocol `mqtt`), for devices that can't open a raw MQTT
//! connection (behind an HTTPS-only proxy). Each binary WebSocket message carries MQTT bytes;
//! they go to the broker as one stream.

use std::net::{IpAddr, SocketAddr};

use axum::extract::State;
use axum::extract::ws::{Message, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};
use floor_core::{ProjectAddress, addresses};
use floor_mqtt::At;
use futures_util::{SinkExt, StreamExt};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::RealtimeState;

/// `GET /mqtt`, at the root (as EMQX served it), outside `/v1`.
pub fn router(state: RealtimeState) -> Router {
    Router::new().route("/mqtt", get(upgrade)).with_state(state)
}

async fn upgrade(
    State(s): State<RealtimeState>,
    project: Option<Extension<ProjectAddress>>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    let Some(broker) = s.bridge.broker() else {
        return (StatusCode::SERVICE_UNAVAILABLE, "MQTT isn't running here").into_response();
    };
    // floord's front door sets X-Real-IP to the client's address (see floord's client_address).
    let peer = headers
        .get("x-real-ip")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<IpAddr>().ok())
        .map(|ip| SocketAddr::new(ip, 0));
    let at = At {
        host: addresses::host_of(&headers),
        project: project.map(|Extension(p)| p.project),
    };
    ws.protocols(["mqtt"])
        .max_message_size(1024 * 1024)
        .on_upgrade(move |socket| async move {
            let (ours, theirs) = tokio::io::duplex(64 * 1024);
            let serving = tokio::spawn(async move { broker.serve_stream(theirs, peer, at).await });
            let (mut from_broker, mut to_broker) = tokio::io::split(ours);
            let (mut sink, mut stream) = socket.split();
            let up = async {
                while let Some(Ok(msg)) = stream.next().await {
                    match msg {
                        Message::Binary(b) => {
                            if to_broker.write_all(&b).await.is_err() {
                                break;
                            }
                        }
                        Message::Close(_) => break,
                        _ => {}
                    }
                }
                let _ = to_broker.shutdown().await;
            };
            // What the broker writes goes to the client; once the client is gone it's read and
            // dropped, so the broker never blocks writing and finishes its session.
            let down = async {
                let mut buf = vec![0u8; 16 * 1024];
                let mut open = true;
                loop {
                    match from_broker.read(&mut buf).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            if open
                                && sink
                                    .send(Message::Binary(buf[..n].to_vec().into()))
                                    .await
                                    .is_err()
                            {
                                open = false;
                            }
                        }
                    }
                }
                if open {
                    let _ = sink.send(Message::Close(None)).await;
                }
            };
            tokio::pin!(up, down);
            tokio::select! {
                // The broker ended the connection.
                () = &mut down => {}
                // The client went: the broker hears end-of-stream (no DISCONNECT, so its will
                // goes out), cleans up the session and closes; keep draining until it has.
                () = &mut up => {
                    let _ = tokio::time::timeout(std::time::Duration::from_secs(30), &mut down).await;
                }
            }
            // Never cut a session short: that skips presence, the will and the cleanup.
            if tokio::time::timeout(std::time::Duration::from_secs(30), serving)
                .await
                .is_err()
            {
                tracing::warn!("an MQTT-over-WebSocket session didn't end within 30 s of its socket");
            }
        })
}
