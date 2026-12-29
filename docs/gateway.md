# Gateway

The gateway is Floor's front door, built into floord. It ends TLS for every hostname Floor
serves, routes each request by hostname and path, and passes MQTT over TLS to the broker.

| Listener | Production | Does |
|---|---|---|
| HTTP | `:80` | Answers ACME challenges; redirects everything else to HTTPS |
| HTTPS | `:443` | HTTP/1.1 and HTTP/2; each request goes where its route says |
| MQTTS | `:8883` | TLS for MQTT hostnames, then the bytes go to floord's MQTT broker |

floord's own API listener (`server.listen`, `:8080`) stays on 127.0.0.1 behind it.

## Routes

A route is a hostname, a path prefix (`/` by default) and where requests go. The longest
matching prefix wins; `/api` covers `/api` and `/api/x`, not `/apix`.

| Kind | Goes to |
|---|---|
| `upstream` | The route's servers (`http://10.0.0.5:3000`, `https://…`). Requests take turns; a server that fails a TCP check (every 10 s) or a connection is skipped while others answer |
| `floor` | floord itself: API, console, OIDC sign-in, realtime |
| `media` | MediaMTX's WebRTC listener (WHEP playback). On a project's hostname only that project's paths (`/sl/…`) pass |
| `mqtt` | No HTTP; marks the hostname for the MQTTS listener |
| `redirect` | `308` to `redirect_to` plus the request's path and query |

```bash
floor gateway add app.usefloor.dev --kind floor
floor gateway add street-lights.example.com --project sl --upstream http://10.0.0.5:3000
floor gateway add street-lights.example.com --project sl --path /api --upstream http://10.0.0.6:4000 --strip-prefix --rate-limit 600
floor gateway add media.example.com --kind media
floor gateway add mqtt.example.com --kind mqtt
floor gateway routes
```

- **Hostnames and projects.** A project's route must use one of the project's hostnames
  (`floor projects update sl --host …`). If the hostname later leaves the project, the route
  stops serving and says why. Hostnames of no project are Floor's own (`floor`, `media`, `mqtt`).
- **Options.**
  - `--strip-prefix` removes the prefix before passing the path on.
  - `--rate-limit N` allows N requests per clock minute from one client address, then answers
    `429` with `Retry-After`.
  - `floor gateway update <id> --enabled false` takes a route out of service without deleting it.
- **What upstreams receive.**
  - The original `Host`.
  - `X-Forwarded-For`, `X-Forwarded-Proto`, `X-Forwarded-Host`, `X-Real-IP`.
  - `X-Request-Id`, also returned to the client.
  - Spoofed forwarding headers from clients are replaced.
  - Websockets pass through (HTTP/1.1 upgrade).
- **Timeouts and failures.** An upstream has 60 s (`upstream_timeout`) to start answering
  (`504` otherwise); an unreachable one is `502`. Requests that wait for a device (Floor Connect's
  commands, logs and files) have 6 minutes (`crates/core/src/patience.rs`).

## Certificates

Every hostname with an enabled route gets its own certificate, issued as soon as the route
exists and renewed 30 days before it expires. So does the
[address of a project with devices or users](#project-addresses):

- **Production**: Let's Encrypt through ACME HTTP-01. Let's Encrypt fetches
  `http://<hostname>/.well-known/acme-challenge/…` from the gateway, so the hostname's DNS must
  point at this server and port 80 must be open.
- **Development** (no `[gateway.acme]`): self-signed, 90 days.

**DNS first.** Before asking Let's Encrypt, floord looks the hostname up in public DNS (A,
AAAA, CNAME, and the zone's NS records) and compares it with this server: its public addresses
(`gateway.public_ips`, else what `server.public_url`'s hostname resolves to) and floord's own
hostname. Each address is then one of:

- `valid`: its records point here; the certificate is requested.
- `pending_dns`: no records yet.
- `wrong_records`: they point elsewhere, or an AAAA record does while the A record is right
  (Let's Encrypt tries IPv6 first).
- `proxied`: Cloudflare's proxy answers for it. Set the record to DNS only.
- `unknown`: the lookup failed, or this server's address isn't known; the certificate is tried
  anyway.

For an address that isn't connected, `GET /v1/admin/domains/addresses` gives the records to add: a CNAME
to floord's hostname for a subdomain (with A records as the other way), A (and AAAA) records for
a zone's apex. It also gives the records to remove and the DNS provider, read from the
nameservers. The console's Gateway page shows them with copy buttons.

Certificates wait for DNS, so a hostname that doesn't point here never uses up Let's Encrypt's
failed-validation limit. Addresses not yet connected are checked again every minute for their
first hour, then every 10 minutes. The certificate is requested the moment one points here;
`POST /v1/admin/domains/addresses/<hostname>/check` checks it now. Let's Encrypt's errors are shown in
plain words, with its own message under "Details".

Keys are sealed under the master key in `gateway.certificates`; new certificates are served at
once, without a restart. A failed request is retried after 5 min, 30 min, 2 h, 6 h, then daily
(Let's Encrypt allows 5 failed validations per hostname per hour). A failing renewal keeps the
current certificate serving.

```bash
floor gateway certs                         # status, issuer, expiry, next renewal or the last error
floor gateway renew street-lights.example.com   # ask again now (after fixing DNS, say)
```

**Wildcards (DNS-01):** the domain projects get addresses on (`[deploys] projects_domain`,
[deploys.md](deploys.md#project-addresses)) gets one wildcard certificate (`*.floor-apps.example`)
that covers every address one label under it, so a first deploy never waits for a certificate.
The old preview domain (`preview_domain`) has one too.

- **Validation:** Let's Encrypt validates a wildcard only over DNS-01. floord writes the
  `_acme-challenge` TXT record through Cloudflare's API, waits for it to spread, and removes it
  afterwards.
- **The token:** a Cloudflare token allowed `Zone:DNS:Edit` on that zone.
- **Without `[gateway.acme.dns]`:** each covered hostname gets its own certificate over HTTP-01
  instead.
- **In development:** the wildcard is self-signed.

```toml
[gateway.acme.dns]
provider = "cloudflare"
api_token = "…"
# provider = "challtestsrv"           # Pebble's test DNS (compose profile acme)
# url = "http://127.0.0.1:8055"
```

If the CA no longer knows the stored ACME account (a reset, or Pebble restarted), floord makes a
new one and tries again.

**Cloudflare DNS:**

- **MQTT and media hostnames** must be DNS-only (grey cloud). Cloudflare doesn't proxy port
  8883, and WebRTC media goes straight to MediaMTX.
- **Web hostnames** can be proxied (orange cloud) with SSL mode *Full (strict)*. Keep "Always
  Use HTTPS" off for them until the first certificate is issued, so the HTTP-01 challenge
  reaches the gateway.
- **Client addresses:** add `trusted_proxies = ["cloudflare"]` so rate limits and logs use the
  visitor's address (`CF-Connecting-IP`), not Cloudflare's.

## Connections

- **10,000 open connections** per listener at most.
- **256 per address.** IPv4 counts per address (an IPv4-mapped IPv6 address included). IPv6
  counts per /64, which is one customer's network. Cloudflare's addresses and this machine
  aren't limited, since everything proxied through Cloudflare comes from a few of them.
- **Idle connections close after 5 minutes** with nothing sent either way:
  - HTTP/1 keep-alive and HTTP/2 connections;
  - WebSocket and other upgraded tunnels;
  - clients that stopped sending a body or reading an answer.

  SSE streams stay open, since they send a heartbeat every 15 s, and MQTT clients ping.
- **Tunnels** (WebSocket and other upgrades) copy both ways at once. One side closing its
  sending half lets the other finish.

## MQTT over TLS

Devices connect to `mqtt.example.com:8883`, check the certificate as usual (Let's Encrypt is in
every trust store, ESP-IDF's bundle included), and sign in to floord's broker with their Floor
device token ([mqtt.md](mqtt.md)).

- **Hostname check.** The gateway accepts TLS only for floord's own hostname
  (`server.public_url`'s), for [projects' addresses](#project-addresses), and for hostnames with
  an `mqtt` route.
- **Broker connection.** It connects to `mqtt_upstream` and passes the bytes both ways.
- **Device addresses.** `mqtt_proxy_protocol` (on by default) sends a PROXY v2 header, so the
  broker sees each device's real address, the hostname it called, and whose address that is. The
  broker believes the header only from this machine. With it off, projects' addresses are refused
  on this port: the broker couldn't keep other projects' devices out.
- **Status.** `floor gateway status` shows open connections.

## Project addresses

With `[deploys] projects_domain` set ([deploys.md](deploys.md#project-addresses)), a project's
devices use its own address for everything: `gate.floor-apps.example` on 443 and 8883. Its users
sign in and follow live updates there too. Floor answers these there itself, whatever the project
deploys, each path exactly as written:

| Request | For |
|---|---|
| `POST /v1/devices/claim` | [Claiming](devices.md#2-claim-once-and-again-after-a-factory-reset) |
| `POST /v1/devices/token` | [Device tokens](devices.md#3-get-a-device-token-every-hour) |
| WebSocket at `/v1/connect/agent` | [Floor Connect](devices.md#floor-connect-a-shell-on-a-linux-device) |
| WebSocket at `/mqtt` | MQTT over WebSocket |
| `/auth/v1/gate`, and everything under it | [Its users' sign-in](auth.md#at-the-projects-own-address) |
| `/v1/projects/gate/realtime/sse`, `…/ws` and `…/publish` | [Live updates](realtime.md) |

Everything else there is the project's: another method, a page at `/mqtt`, `/v1/devices/other`.
The list is `FLOORS` in `crates/core/src/addresses.rs`, and the gateway, floord and deploys all go
by it.

- **That project only.** Another project's device is refused at the address, on both ports. Paths
  that name another project (`/auth/v1/lamp/token`) aren't Floor's there: a 404, unless an app of
  the project's covers them.
- **When it starts.** The address gets its certificate when the project gets its first device,
  claim code, device type or enrollment group, its first user, or when someone in its team first
  opens Auth › Keys and URLs, with nothing deployed. Not earlier, because
  Let's Encrypt limits how many new certificates a domain gets in a week. Until then TLS to it
  fails. A project from before `projects_domain` was set gets its address within a minute of its
  first device or of being set up for sign-in.
- **When the domain changes.** Set another `projects_domain` and these projects get an
  address there too; the old one keeps working for the devices and apps that have it built in, for as long
  as its DNS record points here and it stays among the project's hostnames.
- **Customers' own hostnames.** Floor answers the same requests there too, unless a route of the
  project covers the path: then the project's app gets them, as it always did.
- **Which address devices use.** A device's `address` is the URL it last signed in at, and
  `mqtt_host` the hostname it last connected to MQTT at. Floor's own address goes on working for
  every project's devices.

## Customers' own domains

A team's owner adds `app.example.com` to a project in its Settings › General, with
`floor domains add`, or with `POST /v1/projects/<slug>/domains`. The code is
`crates/gateway/src/own.rs`, the table `core.domains`.

- **Proof first.** Floor gives a TXT record to make: `_floor.app.example.com` holding
  `floor-domain=<token>`. The hostname joins `core.project_hostnames` when that's found. Routes,
  certificates, deploys and sign-in go by that table, so an unproven name is served nowhere and
  asks for no certificate. Several projects may wait for one hostname; the first to prove it has
  it.
- **Where Floor looks.** The TXT record, and any answer of "nothing there", is asked of the zone's
  own nameservers, because public resolvers remember that a record was missing.
- **When.** Every minute for the first hour, every 10 minutes up to 3 days, then not until someone
  asks. A connected one every 30 minutes. A lookup that fails changes nothing.
- **Letting go.** A proven domain that points elsewhere for 14 days leaves the project, and its
  certificate isn't renewed. The team's owners get an email after an hour (after 8 days for one
  that never pointed here), always at least 6 days before. It comes back if it points here again
  and nobody else has proven it.
- **Who.** Owners add and remove; everyone in the team can list and check. A hostname that a super
  user or the admin token adds counts as vouched for: no proof, and never let go. So do the ones
  projects had before this existed.
- **Environments.** `staging.app.example.com` on `oak-staging` goes by the proof of
  `app.example.com` on `oak`.
- **Not allowed:** Floor's own hostnames and anything under them, and names on `projects_domain`.
- **Limits.** 25 domains a project. A team may ask for 30 certificates in 3 hours, because Let's
  Encrypt gives a whole Floor 300, and one hostname 4 in an hour. More wait 15 minutes at a time.
  Floor's own team isn't counted.
- **Alerts.** [Two rules](observability.md#alerts) fire for a certificate that keeps failing and a
  domain that points elsewhere.

**`domains_host`** is the hostname customers' CNAMEs hold; without it, `server.public_url`'s. Those
records are in other people's DNS, so moving the console elsewhere later breaks them. On a Floor
with customers, set a name kept for this (`domains.example.com`, straight to this server) before
the first one is added. `FLOOR_DOMAINS_HOST` sets it with `install.sh`; Floor's own server has
`domains.usefloor.dev`, from `deploy.yml`.

## Access logs and traffic

Every request is recorded in four places:

- **floord's log**, as one line with target `floor_gateway::access`: host, method, path (never
  the query), status, milliseconds, bytes, client, project, upstream and request id. It lands in
  the journal with the rest of floord's log.
- **Metrics**: `floor_gateway_requests_total{host,status}`,
  `floor_gateway_request_duration_seconds{host}` and `floor_gateway_mqtt_connections`.
- **Recent requests**: the last 1,000, in memory. `GET /v1/admin/domains/requests?host=&project=&errors=true`
  or `floor gateway logs [--errors] [--follow]`.
- **Per-route totals** per minute in `gateway.traffic`, kept 14 days:
  `GET /v1/admin/domains/traffic?hours=24`. Each route also shows its last 24 hours.

## Configuration

```toml
[server]
listen = "127.0.0.1:8080"          # behind the gateway

[gateway]
http = "0.0.0.0:80"
https = "0.0.0.0:443"
mqtts = "0.0.0.0:8883"
media_upstream = "http://127.0.0.1:8889"
mqtt_upstream = "127.0.0.1:1883"
mqtt_proxy_protocol = true                   # devices' addresses to the broker (the default)
# floor_upstream = "http://127.0.0.1:8080"   # defaults to server.listen
# redirect_http = true
# upstream_timeout = "60s"
trusted_proxies = ["cloudflare"]
# public_ips = ["203.0.113.10"]              # this server's public addresses; default: what
                                             # server.public_url's hostname resolves to
# domains_host = "domains.example.com"       # what customers' domains CNAME to; default:
                                             # server.public_url's hostname

[gateway.acme]
contact = ["mailto:ops@example.com"]
# directory = "https://acme-staging-v02.api.letsencrypt.org/directory"   # default: production
# check_dns = true                           # wait for DNS to point here before asking
```

Set `public_ips` when floord's own hostname is behind a proxy (Cloudflare's orange cloud): Floor
can't learn the server's address from it then.

Without `[gateway]` floord serves only its API listener; routes can still be prepared. Binding
80 and 443 as a non-root user needs `CAP_NET_BIND_SERVICE` (systemd `AmbientCapabilities`).

**Development** (`deploy/floord.dev.toml`): the gateway listens on 8081, 8443 and 8883 with
self-signed certificates.

- `*.localhost` names resolve to 127.0.0.1, so routes like `floor.localhost` work with
  `curl -k https://floor.localhost:8443/healthz`.
- To try real ACME issuance, run Pebble (Let's Encrypt's test CA) with
  `docker compose -f deploy/compose.yml --profile acme up -d pebble`. Then start floord with
  `FLOORD_GATEWAY__ACME__DIRECTORY=https://127.0.0.1:14000/dir` and
  `FLOORD_GATEWAY__ACME__CA_PEM=deploy/pebble/pebble.minica.pem` and
  `FLOORD_GATEWAY__ACME__CHECK_DNS=false` (public DNS doesn't know Pebble's names). Pebble
  validates against the gateway's port 8081.

## Why not Pingora

The plan named Pingora. Its 0.8 release can't serve one certificate per hostname with rustls:
the rustls backend loads a single certificate from files, and the per-hostname resolver exists
only in unreleased code. Its OpenSSL and BoringSSL backends need native builds. Pingora also
runs its own process model with its own runtimes and signal handling.

The gateway instead uses hyper and rustls, the same stack as axum, inside floord's runtime,
with instant-acme for ACME. Routing, certificates and logs live behind `floor-gateway`'s
narrow interface, so swapping the proxy engine later wouldn't touch the API, CLI or data.

## Not built yet

- **Console screens**: routes, certificates and traffic are in the API and CLI; the screens
  need a design first.
- **Load-balancing options**: weights, sticky sessions, retries on another upstream, and
  active HTTP health checks (the check is TCP connect).
- **More certificate options**: wildcards for a project's own domain, uploaded
  certificates, and HSTS.
- **Wider limits**: rate limits per project or per API key, rather than per client address.
