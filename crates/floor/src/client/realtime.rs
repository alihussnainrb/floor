//! Listening on Floor's realtime channels over Server-Sent Events.

use bytes::Bytes;
use futures_util::{Stream, StreamExt};
use serde::Deserialize;

use crate::client::error::{Error, Result};

/// One message on a channel: `devices`, `app:<name>`, `mqtt:<topic>`; or `_ready` (connected)
/// and `_lagged` (this listener fell behind and missed some).
#[derive(Debug, Clone, Deserialize)]
pub struct RealtimeMessage {
    pub channel: String,
    #[serde(default)]
    pub data: serde_json::Value,
    #[serde(default)]
    pub at: Option<String>,
}

/// No bytes (not even a keep-alive) for this long and the stream is taken as dead.
pub const IDLE: std::time::Duration = std::time::Duration::from_secs(45);

/// Turn an SSE byte stream into its `data:` payloads.
pub fn sse_data<S, E>(bytes: S) -> impl Stream<Item = Result<String>>
where
    S: Stream<Item = std::result::Result<Bytes, E>> + Unpin,
    E: std::fmt::Display,
{
    futures_util::stream::unfold(
        (
            bytes,
            Vec::<u8>::new(),
            Vec::<String>::new(),
            Vec::<String>::new(),
            false,
        ),
        |(mut bytes, mut buf, mut data, mut ready, dead)| async move {
            if dead {
                return None;
            }
            loop {
                if let Some(d) = ready.pop() {
                    return Some((Ok(d), (bytes, buf, data, ready, false)));
                }
                // Floor sends a keep-alive every 15 s: silence this long means the connection
                // is dead (half-open), so the stream ends with an error and the caller reconnects.
                let next = match tokio::time::timeout(IDLE, bytes.next()).await {
                    Ok(next) => next,
                    Err(_) => {
                        return Some((
                            Err(Error::Decode(format!(
                                "nothing from Floor for {} s; reconnect",
                                IDLE.as_secs()
                            ))),
                            (bytes, buf, data, ready, true),
                        ));
                    }
                };
                match next {
                    None => return None,
                    Some(Err(e)) => {
                        return Some((
                            Err(Error::Decode(format!("the stream broke: {e}"))),
                            (bytes, buf, data, ready, true),
                        ));
                    }
                    Some(Ok(chunk)) => {
                        buf.extend_from_slice(&chunk);
                        let mut out = Vec::new();
                        while let Some(i) = buf.iter().position(|&b| b == b'\n') {
                            let line: Vec<u8> = buf.drain(..=i).collect();
                            let line = String::from_utf8_lossy(&line);
                            let line = line.trim_end_matches(['\n', '\r']);
                            if line.is_empty() {
                                if !data.is_empty() {
                                    out.push(data.join("\n"));
                                    data.clear();
                                }
                            } else if let Some(d) = line.strip_prefix("data:") {
                                data.push(d.strip_prefix(' ').unwrap_or(d).to_owned());
                            }
                        }
                        out.reverse();
                        ready = out;
                    }
                }
            }
        },
    )
}

/// Parsed messages from an SSE byte stream.
pub fn messages<S, E>(bytes: S) -> impl Stream<Item = Result<RealtimeMessage>>
where
    S: Stream<Item = std::result::Result<Bytes, E>> + Unpin,
    E: std::fmt::Display,
{
    sse_data(bytes)
        .map(|d| d.and_then(|d| serde_json::from_str(&d).map_err(|e| Error::Decode(e.to_string()))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn splits_events_across_chunks() {
        let chunks: Vec<std::result::Result<Bytes, String>> = vec![
            Ok(Bytes::from_static(
                b"data: {\"channel\":\"_ready\",\"data\":{\"channels\":1}}\n\n:ke",
            )),
            Ok(Bytes::from_static(b"ep\n\ndata: {\"channel\":\"app:x\",")),
            Ok(Bytes::from_static(b"\"data\":1}\r\n\r\n")),
        ];
        let got: Vec<String> = messages(futures_util::stream::iter(chunks))
            .map(|m| m.unwrap().channel)
            .collect()
            .await;
        assert_eq!(got, ["_ready", "app:x"]);
    }
}
