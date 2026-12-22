# Floor

## Paddle (billing)

How Floor bills is in `docs/billing.md`; the code is `crates/floord/src/billing/` and
`console/src/pages/team/Billing.tsx`. When you change either:

- Check Paddle's current docs first: the `paddle-docs` MCP server from the Paddle plugin, or any page
  of developer.paddle.com with `.md` on the end. Don't go by memory.
- Paddle has no Rust SDK. Calls go through `Api` in `paddle.rs`; the console uses `@paddle/paddle-js`.
- Work in the sandbox: API keys start `pdl_sdbx_`, client tokens `test_`. Use the `paddle-sandbox` MCP
  server, and `paddle-live` only when asked for live, production or real customers.
- Make products, prices, tokens and webhooks with `floord paddle-setup`, not by hand, so sandbox and
  live stay the same.
- Ask before anything that can't be undone in a Paddle account: changing a price, archiving a
  product, cancelling a subscription, a refund.
- Never act on a webhook before `Paddle::verify`, and expect events twice and out of order.
- API keys and webhook secrets live in the environment (`FLOORD_BILLING__PADDLE__…`), never in the
  repository.
- Tests run against a stand-in for Paddle and a real Postgres: `cargo test -p floord billing`, with
  `DATABASE_URL` set.
