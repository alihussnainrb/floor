# inlights-floor

The Rust client for InLights Floor, for product backends and tools. It covers:

- KV (TTL, paging);
- blob storage (presigned uploads and downloads);
- job queues;
- realtime (SSE);
- messages and push;
- device config and commands;
- AI chat and OCR;
- camera leases and snapshots;
- webhook signature checks.

```toml
[dependencies]
inlights-floor = "0.1"
inlights-floor-api = "0.1"
```

The libraries are imported as `floor_client` and `floor_api`:

```rust,no_run
use floor_client::{Client, ServiceToken};

# async fn demo() -> floor_client::Result<()> {
let url = "https://floor.inlights.ai";
let floor = Client::new(url)?.with_service_token(ServiceToken::new(url, "sl-backend", "…"));
let sl = floor.project("sl");
sl.kv().put_json("sites/lahore", &serde_json::json!({ "lights": 1200 }), Some(3600)).await?;
# Ok(()) }
```

The service client's secret belongs on servers only.

## Errors

Failed calls return `floor_client::Error::Api`, with `status`, Floor's `code` and `message`.
`is_retryable()` is true for 429, 5xx and dropped connections. A missing KV key is `None`; an
unknown project is an error.

## Realtime

`project.realtime().subscribe(&["devices"])` is a stream of messages. It ends with an error
when the connection breaks, or after 45 s with nothing from Floor (it sends a keep-alive every
15 s). Reconnect when it ends.

The TypeScript client is [`@inlights/floor`](https://www.npmjs.com/package/@inlights/floor).
