# The gate, as Rust functions

What [`../gate`](../gate) does, on the Rust framework: a camera's plate reads become visits, an
allowed vehicle opens the barrier, guards see it live, and a finished visit gets a receipt.

`floor deploy` builds the crate and ships it. The app is an ordinary backend on the framework
([docs/framework.md](../../../docs/framework.md)): `[functions]` in `floor.toml` instead of
`[backend]` is what makes Floor start it when there's something to do and stop it after.
[docs/functions.md](../../../docs/functions.md#rust) says what differs.
