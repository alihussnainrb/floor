# usefloor

Floor in one crate: the framework for product backends, the `floor` command-line tool, and a
typed client for Floor's API. The library is named `floor`:

```toml
[dependencies]
floor = { package = "usefloor", version = "0.6" }

[build-dependencies]
floor = { package = "usefloor", version = "0.6", default-features = false, features = ["build"] }
```

Features pick the part you need: `app` (the default) is the framework, `build` is for a
backend's `build.rs`, `client` is the API client, and `cli` is the `floor` tool.

Install the CLI with `curl -fsSL https://usefloor.dev/install.sh | sh`, or
`cargo install usefloor --features cli`.

Docs: <https://usefloor.dev/docs>.

## License

Apache-2.0.
