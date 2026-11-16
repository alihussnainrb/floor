# SDKs

Two clients wrap Floor's v1 API:

- **`@inlights/floor`** (`sdk-ts/`) is for JavaScript and TypeScript products: Bun or Node
  backends, dashboards and apps.
- **`floor`**'s `client` feature (`floor::client`, with its types in `floor::api`) is for Rust:
  tools, scripts and services, and the `floor` CLI itself. It's in Floor's Cargo registry:
  `floor = { version = "0.3", registry = "floor", default-features = false, features =
  ["client"] }`. A framework backend reaches Floor through `Cx` instead.

Both cover the same project APIs:

| | TypeScript | Rust |
|---|---|---|
| KV (TTL, paging) | `floor.kv` | `project.kv()` |
| Blob storage (presigned) | `floor.blobs` | `project.blobs()` |
| Job queues | `floor.jobs`, `jobs.work()` worker loop | `project.jobs()` |
| Realtime | `floor.realtime.publish / subscribe` (SSE, reconnects) | `project.realtime()` (SSE stream) |
| Messages and push | `floor.messages`, `floor.push` | `project.messages()` |
| Device config and commands | `floor.devices` | `project.devices()` |
| AI chat and OCR | `floor.ai` | `project.ai()` |
| Camera leases, snapshots | `floor.media` | `project.media()` |
| Calling a worker | `floor.workers.invoke` | the raw `Client` |
| Service tokens | `serviceToken()` | `ServiceToken` |
| Browser sign-in (OIDC + PKCE) | `FloorSignIn` | — |
| Checking Floor's tokens | `verifyToken()` (ES256, JWKS) | — |
| Checking webhooks | `verifyWebhook()` | `webhooks::verify()` |

## Tokens

- **A product backend:** its service client (`client_credentials`). Both SDKs fetch, cache and
  renew the token.
- **A dashboard or app:** the signed-in user's access token. With it, a user can listen on
  realtime.
- **Scripts and tools:** an operator's access token (`flp_…`, see [mcp.md](mcp.md)).

## Errors

Error answers become typed errors:

- **TypeScript:** `FloorError`, with `status`, `code` and `retryable`.
- **Rust:** `floor::client::Error::Api`, with `status`, `code` and `message`, and
  `is_retryable()`.

A missing KV key is `null` / `None`, not an error.

## Tests

- **Both:** checked against the same webhook signature vector as floord.
- **`sdk-ts`:** `bun test` runs against a fake floord.
- **`floor::client`:** unit tests cover webhooks and SSE parsing.

Both were also run against a dev floord: KV, realtime round trip, typed errors and messages.
The CLI's `floor kv` commands use `floor::client`.
