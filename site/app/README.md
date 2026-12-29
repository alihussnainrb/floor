# Floor's public site

The landing page (`/`, `app/(home)`, in `components/landing`) and the docs people read at
usefloor.dev/docs, built with [Fumadocs](https://fumadocs.dev) on
Next.js as static files. The pages themselves are `../docs` (Markdown and MDX, ordered by
`../docs/meta.json`); `scripts/agent-docs.mjs` writes the same pages for agents (`.md`
versions, llms.txt, llms-full.txt, and pages.json, which floord's MCP docs search reads). floord
serves none of it. See `docs/docs-site.md` at the repo root.

```bash
bun install
bun run dev     # http://localhost:3000/docs, reloads as you edit ../docs
bun run build   # agent docs into public/docs, then the static site into out/
```

## The landing page on Vercel

Until usefloor.dev switches to Cloudflare, which gets the same export on every deploy
(`docs/cloudflare.md`). A redirect added to `vercel.json` goes into
`deploy/cloudflare/site/_redirects` too.

The landing page and the docs are on Vercel, at usefloor.dev: a Vercel project with Root
Directory `site/app` (and "Include files outside the Root Directory" on, since the pages are
`../docs`) builds this export, agent docs included. `vercel.json`:

- serves Next's assets, which pages ask for under `/docs/_next`;
- sends `/login`, `/new` and `/onboard` to the Floor host, where the console is.

It also serves Floor's one installer at `/install.sh` (`curl -fsSL https://usefloor.dev/install.sh
| sh`, with `-s -- --server` for a whole server through `floor server install`) and the Windows one
at `/install.ps1`: `app/install.sh/route.ts` and `app/install.ps1/route.ts` write
`deploy/install-floor.sh` and `.ps1` into the export at build time.

The early-access form (`components/landing/early-access.tsx`) posts straight to the Floor host's
API (`FLOOR_ORIGIN` in `data.ts`), which lets any site send it.

| File | What |
|---|---|
| `lib/source.ts` | Reads `../docs` |
| `scripts/agent-docs.mjs` | The docs for agents, and the check of links between pages |
| `lib/layout.shared.tsx` | The top bar: logo, links |
| `app/docs/layout.tsx` | The Notebook layout |
| `app/docs/[[...slug]]/page.tsx` | A page: title, Copy Markdown, body |
| `app/docs/search.json/route.ts` | The static search index |
| `components/mdx.tsx` | Components and icons pages can use |
| `app/global.css` | Floor's colours |
