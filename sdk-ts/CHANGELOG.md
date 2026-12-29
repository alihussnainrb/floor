# Changelog

## Unreleased

- **Removed:** `floor.ai.ocr`, `OcrResult` and `OcrLine`. Floor no longer reads text in images.
- **New:** a phone number given at sign-up beside an email signs nobody in until it's confirmed.
  Signed in, `sendCode({ phone })` and `verifyCode` confirm it, once the email is. Users carry
  `phone_confirmed`, and access tokens `email_verified` and `phone_number_verified`.
- **New:** organizations on `FloorAuth` (when the project turns them on): `orgs`, `createOrg`,
  `getOrg`, `updateOrg`, `deleteOrg`, `setActiveOrg` (a new access token, the refresh token
  kept), `activeOrg` and `has({ permission | role })` from the token, `needsOrg`, `members`,
  `updateMember`, `removeMember`, `leaveOrg`, `invitations`, `invite`, `revokeInvitation`,
  `myInvitations`, `acceptInvitation`, `acceptOrgInvitation` for an emailed link
  (`handleLink` returns `type: 'org_invite'`), `domains`, `addDomain`, `updateDomain`,
  `removeDomain`, `verifyDomain` and `roles`. `updateUser` takes `unsafeMetadata`, and users
  carry `public_metadata` and `unsafe_metadata`.
- **New:** `realtime.publish(channel, data, { org })` sends to one organization's members only,
  and `AccessClaims` has `org_id`, `org_role`, `org_permissions` and `pending`.

- **New:** `blobs.downloadUrl(key, { filename })`: the browser saves the file under that name.
- **Fixed:** a sign-in or confirm link leaves the address bar once `handleLink` has used it, so
  reloading the page no longer tries it again and fails. Overlapping `handleLink` calls (React's
  development mode runs effects twice) share one answer.
- **Fixed:** two tabs that refreshed the same `FloorAuth` session at the same moment could both
  end up signed out. They take turns (a Web Lock), and a tab uses the session another stored.
- **Fixed:** rolling the project's publishable key no longer signs out everyone whose app is
  still open with the old one: the session is kept until the page is loaded again.

- **Fixed:** `jobs.work` stops as soon as its `signal` aborts (it could wait up to 20 seconds
  for the next job, and take it), and while Floor can't be reached it asks less and less often.

## 0.4.2 (2026-12-05)

- Published from this repository's GitHub workflow with npm provenance, and `package.json`
  names the repository; the code is the same as 0.4.1.

## 0.4.1 (2026-12-05)

- **Renamed and moved:** the package is `@usefloor/floor`, on npmjs. Remove the
  old package's registry line from `.npmrc`, `bun add @usefloor/floor` and change the imports;
  nothing else changed.

## 0.4.0 (2026-11-19)

- **New:** `createAuth` / `FloorAuth`, a product's own sign-in on Floor Auth: `settings`,
  `signUp`, `signInWithPassword` (email or username), `sendCode` and `verifyCode` (email or
  phone), `handleLink` for magic, confirm, reset and invite links, `resetPassword`,
  `setPassword`, `acceptInvite`, `user`, `updateUser`, `signOut`, and `accessToken()` for the
  product's API. The session is kept in `localStorage` and refreshed before it runs out (one
  refresh for calls at the same time); other tabs follow sign-ins and sign-outs.

## 0.3.0 (2026-11-16)

Published to Floor's own registry (`https://usefloor.dev/packages/npm/`) from now on,
not npmjs.

- **Fixed:** `workers.invoke` and every other call refuse `.` and `..` path segments, encoded
  (`%2e`) or not. Before, `workers.invoke('w', '/../../kv/x')` could reach another of the
  project's routes.
- **Fixed:** `blobs.upload` with a `ReadableStream` works on Node (it is sent with its length;
  before, Node sent it chunked and blob storage refused it). In a browser the stream is read
  first, since a browser can't set the length.
- **Fixed:** `realtime.subscribe` closes its connection when `onMessage` throws, and `close()`
  ends the wait before a reconnect at once.
- **New:** `FloorSignIn.tokenSource(tokens, onChange, { load })`. With `load` (read the tokens
  stored now), tabs sharing tokens refresh one at a time (a Web Lock) and use each other's new
  tokens, instead of each using the same refresh token, which ends the sign-in. A refresh that
  fails while the access token still works returns that token.

## 0.2.0 (2026-11-13)

**Breaking:** uploads are signed for their exact size.
- `blobs.uploadUrl(key, { size })`: `size` is required. The URL accepts a body of exactly that
  many bytes.
- `blobs.upload(key, body)` reads the size from strings, buffers and Blobs. A stream needs
  `{ size }`.

Projects also have a blob quota now (50 GiB by default). An upload that wouldn't fit is refused
with `409`.

## 0.1.0 (2026-11-13)

First release.
