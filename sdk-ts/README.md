# @usefloor/floor

The Floor client for products: product backends (Node, Bun, Deno), dashboards and
apps (browsers). It covers:

- KV and blob storage;
- job queues, including a worker loop;
- realtime;
- WhatsApp, email and push messages;
- device config and commands;
- AI chat;
- camera leases;
- calling workers;
- signing users in, and checking Floor's tokens and webhooks.

It has no dependencies; it uses `fetch` and WebCrypto. ESM, Node 20 or later.

```bash
bun add @usefloor/floor
```

## A product's backend

```ts
import { Floor, serviceToken } from '@usefloor/floor'

const url = 'https://app.usefloor.dev'
const floor = new Floor({
  url,
  project: 'sl',
  // The project's service client (Identity → Sign-in clients). Cached and renewed for you.
  token: serviceToken({ url, clientId: 'sl-backend', clientSecret: process.env.FLOOR_CLIENT_SECRET! }),
})

await floor.kv.put('sites/lahore', { lights: 1200 }, { ttlSecs: 3600 })
const site = await floor.kv.getJson<{ lights: number }>('sites/lahore')
for await (const k of floor.kv.keys('sites/')) console.log(k.key)

await floor.messages.send({ to: '+923001234567', template: 'sl_fault_alert', lang: 'ur', vars: { pole: 'P-17' } })
await floor.jobs.enqueue('reports', { day: '2026-11-13' }, { dedupeKey: 'report-2026-11-13' })
await floor.realtime.publish('app:faults', { pole: 'P-17', state: 'dark' })
await floor.devices.patchConfig('SL-GW-0142', { set: { schedule_version: 15 } })
const answer = await floor.ai.chat({ messages: [{ role: 'user', content: 'Summarise today’s faults' }] })
```

### A job worker

```ts
const stop = new AbortController()
await floor.jobs.work<{ day: string }>('reports', async (payload) => {
  await buildReport(payload.day) // throwing fails the attempt; Floor retries with backoff
}, { concurrency: 4, signal: stop.signal })
```

### Checking a signed-in user's token

```ts
import { verifyToken } from '@usefloor/floor'

const claims = await verifyToken(bearer, { issuer: 'https://app.usefloor.dev', project: 'sl' })
claims.roles // ['operator'], as granted in Floor
```

Only user access tokens pass by default. Floor signs other tokens with the same keys (ID tokens,
deploy tokens). To also accept another product's service token, pass
`uses: ['access', 'service']`.

### Receiving webhooks

```ts
import { verifyWebhook } from '@usefloor/floor'

// The raw body, exactly as received: verify before parsing.
const event = await verifyWebhook(process.env.FLOOR_WEBHOOK_SECRET!, req.headers.get('floor-signature'), await req.text())
if (event.type === 'device.offline') { /* … */ }
```

## A product's own sign-in (Floor Auth)

Each product has its own users and draws its own sign-in pages; `createAuth` does the calls,
keeps the session (in `localStorage`) and refreshes it. Only the methods the project turned
on in the console (Auth › Sign-in methods) work: ask `settings()` and draw those. The `url` is
the project's own address: copy the whole call from Auth › Keys and URLs.

```ts
import { createAuth } from '@usefloor/floor'

const auth = createAuth({ url: 'https://sac.floor.example', project: 'sac', key: 'pk_sac_…' })
const { methods } = await auth.settings()

await auth.signInWithPassword({ email, password })        // or { username, password }
await auth.sendCode({ email })                             // or { phone }: a code by WhatsApp
await auth.verifyCode({ email, code })
await auth.resetPassword({ email })                        // emails a reset link

// On the page links open (#type=…&token=…): a magic or confirm link signs in; for a reset or
// an invite, ask for a password.
const { link } = await auth.handleLink()
if (link?.type === 'reset') await auth.setPassword({ token: link.token, password })
if (link?.type === 'invite') await auth.acceptInvite({ token: link.token, password, name })

auth.onChange((session) => render(session?.user ?? null))
const api = createClient({ token: () => auth.accessToken() })  // the backend's own client
await auth.signOut()
```

The publishable key only names the project, so it's safe in an app. The backend reads the
person with `cx.user()` and `cx.can()`, as before.

## A dashboard or app (browser)

```ts
import { Floor, FloorSignIn } from '@usefloor/floor'

const auth = new FloorSignIn({
  issuer: 'https://app.usefloor.dev',
  clientId: 'sl-dashboard',
  redirectUri: `${location.origin}/callback`,
})
// Sign-in button:
await auth.signIn({ returnTo: location.pathname })
// On /callback:
const tokens = await auth.handleRedirect()

// Refreshes the access token a minute before it expires; store what `onChange` gets (the
// refresh token changes each time).
const token = auth.tokenSource(tokens, (t) => saveTokens(t))
const floor = new Floor({ url: 'https://app.usefloor.dev', project: 'sl', token })
const sub = floor.realtime.subscribe(['devices', 'app:faults'], {
  onMessage: (m) => console.log(m.channel, m.data),
})
// later: sub.close()
```

A subscription reconnects by itself:

- after a dropped connection;
- after 45 s with nothing from Floor (it sends a keep-alive every 15 s);
- once after a 401, reading the token again.

A second refusal in a row stops it: `onError(e, false)`, then `done` resolves.

What a browser can call depends on the token:

- **Signed-in users** can listen on realtime.
- **Service tokens and operators** can do the rest.

Keep service secrets on servers.

## Errors

Failed calls throw `FloorError`, with these fields:

- `status`: the HTTP status;
- `code`: Floor's code, e.g. `not_found`, `forbidden`;
- `message`;
- `retryable`: true for 429 and 5xx.

`kv.get` answers `null` for a missing key instead of throwing. An unknown project still throws.

Keys can't have `.` or `..` segments: the SDK refuses them before sending anything.

`workers.invoke` hands back the worker's own answer, whatever its status. It throws only when
Floor refuses the call.

## Development

```bash
bun install
bun test           # unit tests (a fake floord)
bun run typecheck
bun run build      # dist/
```

## License

Apache-2.0.
