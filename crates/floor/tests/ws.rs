//! WebSockets through a backend's own HTTP server (not TestApp's pipe): the upgrade, messages
//! both ways, a refusal before the upgrade, and plain routes beside it.

use std::time::Duration;

use floor::ws::{Message, Socket};
use floor::{App, Auth, Cx, Method, Result};
use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message as Frame;

async fn echo(_cx: Cx, mut socket: Socket) -> Result<()> {
    socket.send_text("hello").await?;
    while let Some(m) = socket.recv().await {
        if let Message::Text(t) = m {
            socket.send_text(format!("you said {t}")).await?;
        }
    }
    Ok(())
}

async fn health(_cx: Cx) -> Result<&'static str> {
    Ok("ok")
}

#[tokio::test]
async fn a_websocket_through_the_real_server() {
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    // This test's process only: floor::run reads where to listen from the environment.
    unsafe {
        std::env::set_var("FLOOR_HTTP", format!("127.0.0.1:{port}"));
        std::env::remove_var("FLOOR_LINK");
        std::env::remove_var("DATABASE_URL");
    }
    std::thread::spawn(|| {
        let mut app = App::new("ws-test", "0.1.0");
        app.ws("/api/echo", Auth::Public, echo);
        app.ws("/api/private", Auth::SignedIn, echo);
        app.route(Method::GET, "/api/health", Auth::Public, health);
        floor::run(app)
    });
    let base = format!("127.0.0.1:{port}");
    for _ in 0..50 {
        if tokio::net::TcpStream::connect(&base).await.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }

    let (mut ws, resp) = tokio_tungstenite::connect_async(format!("ws://{base}/api/echo"))
        .await
        .expect("the upgrade");
    assert_eq!(resp.status().as_u16(), 101);
    assert_eq!(ws.next().await.unwrap().unwrap(), Frame::text("hello"));
    ws.send(Frame::text("hi")).await.unwrap();
    assert_eq!(
        ws.next().await.unwrap().unwrap(),
        Frame::text("you said hi")
    );
    ws.close(None).await.unwrap();

    // Refused before the upgrade: nobody signed in (and no Floor to ask).
    match tokio_tungstenite::connect_async(format!("ws://{base}/api/private")).await {
        Err(tokio_tungstenite::tungstenite::Error::Http(r)) => assert_eq!(r.status().as_u16(), 401),
        other => panic!("expected a 401, got {other:?}"),
    }

    // Plain HTTP on the same server still answers.
    let mut s = tokio::net::TcpStream::connect(&base).await.unwrap();
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    s.write_all(b"GET /api/health HTTP/1.1\r\nhost: x\r\nconnection: close\r\n\r\n")
        .await
        .unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).await.unwrap();
    assert!(out.starts_with("HTTP/1.1 200"), "{out}");
}
