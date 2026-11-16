# Changelog

`inlights-floor` (the client) and `inlights-floor-api` (its types) share version numbers.

## 0.3.0 (2026-11-16)

Published to Floor's own registry (`registry = "floor"`) from now on, not crates.io.

- **Fixed:** names and keys that are `.` or `..` (also as `%2e`) no longer reach another route:
  keys with such segments are refused, and such a name becomes one Floor refuses.

## 0.2.0 (2026-11-13)

**Breaking:** uploads are signed for their exact size.
- `UploadUrlRequest` has a `size` field, which Floor requires: a struct literal needs it (or
  `..Default::default()`).
- `blobs().upload(key, bytes)` fills it in from the bytes.

Projects also have a blob quota now (50 GiB by default). An upload that wouldn't fit is refused
with `409 conflict`.

## 0.1.0 (2026-11-13)

First release.
