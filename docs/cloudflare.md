# Floor's pages on Cloudflare

Floor's own pages move from Vercel (the site and docs) and its server (the console and the admin
panel) to Cloudflare, as static files on Workers. Only Floor's hosted service does this: a
self-hosted floord keeps serving the console itself.

| Worker | For | What it is |
|---|---|---|
| `floor-site` | `usefloor.dev` | The landing page and the docs. Files only |
| `floor-www` | `www.usefloor.dev` | Sends people to `usefloor.dev` |
| `floor-console` | `app.usefloor.dev` and `admin.usefloor.dev`, later | The console's files; floord's own paths go on to the server |

Everything is in [`deploy/cloudflare/`](../deploy/cloudflare): each Worker's settings, `build.sh`
(puts the built files together in `dist/`) and `deploy.sh`. CI runs both, with `--dry-run`.

**Deploys.** The `pages` job of `.github/workflows/deploy.yml` runs after the server has the
release, with the console files the server got, so a page never needs an API that isn't live yet.
It needs two Actions secrets: `CLOUDFLARE_API_TOKEN`, from Cloudflare's "Edit Cloudflare Workers"
template, and `CLOUDFLARE_ACCOUNT_ID`.

**Switching a hostname.** A Worker's route works only while the hostname's DNS record is proxied
(the orange cloud). So a deploy changes nothing for visitors: turning the cloud on switches the
hostname to Cloudflare, and turning it off switches it back, in about five minutes. The token
can't change DNS records; a person does it in Cloudflare's dashboard.

## The site's switch

1. Look at the site on `floor-site.<account>.workers.dev`: a docs page, search, a `.md` page,
   `/install.sh`, the landing page's video (in Safari too).
2. In the `usefloor.dev` zone, turn the proxy on for `usefloor.dev` (both of its A records) first, and for `www` once that
   answers. Vercel sends `usefloor.dev` to `www`, and Cloudflare does the opposite: with only `www`
   switched, the two send people round in circles.
3. Check that `https://usefloor.dev/docs/pages.json` answers: every floord's docs search reads it.
4. After a week without trouble, remove the Vercel project, `site/app/vercel.json` and what
   `site/app/README.md` says about it.

## The console's switch

`floor-console` is deployed with every release but has no routes, so nothing reaches it. Before
`app.usefloor.dev/*` and `admin.usefloor.dev/*` are added to its `wrangler.jsonc` and their DNS
records are proxied:

- **Devices:** none has used `app.usefloor.dev` on port 8883 for 7 days. Cloudflare's proxy doesn't
  pass that port.
- **Large uploads:** Cloudflare refuses requests over 100 MB. Site deploys may be 200 MB and a CLI
  release 400 MB, so uploads go to `api.usefloor.dev` first.
- **Long waits:** Floor Connect waits up to 6 minutes for a device. Check that against how long
  Cloudflare's proxy waits for an answer.
- **This server's address:** set `[gateway] public_ips`. Without it floord takes what
  `app.usefloor.dev` resolves to as its own address, which would be Cloudflare's, and customers' own
  domains would stop checking out.
- **The server's certificates:** the gateway calls a proxied hostname `proxied` and waits for DNS
  before it asks for a certificate ([gateway.md](gateway.md#certificates)). Make sure the ones for
  `app` and `admin` still renew, and set the zone's SSL mode to *Full (strict)*.
- **Requests:** each request the Worker passes on counts towards Workers' free 100,000 a day, after
  which Cloudflare answers with an error. Count what the server gets first; routes without a Worker
  for `/v1/*` and the like skip it, and so does the paid plan.

`domains.usefloor.dev` and `*.app.usefloor.dev` stay as they are, straight to the server.

When floord gets a new path of its own outside `/v1`, add it to `run_worker_first` in
`deploy/cloudflare/console/wrangler.jsonc`; otherwise Cloudflare answers it with the console. When
its headers for the console change, change `console/_headers` too (a test in `server.rs` compares
the policy).
