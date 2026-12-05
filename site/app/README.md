# Floor's public site

The landing page (`/`, `app/(home)`, in `components/landing`) and the docs people read at
usefloor.dev/docs, built with [Fumadocs](https://fumadocs.dev) on
Next.js as static files. The pages themselves are `../docs` (Markdown and MDX, ordered by
`../docs/meta.json`); floord serves this site's build and, from the same pages, the `.md`
versions, llms.txt and MCP search. See `docs/docs-site.md` at the repo root.

```bash
bun install
bun run dev     # http://localhost:3000/docs, reloads as you edit ../docs
bun run build   # writes out/, which floord serves from server.docs_dir
```

## The landing page on Vercel

For now the landing page is also on Vercel, at floor.yarrel.com: a Vercel project with Root
Directory `site/app` (and "Include files outside the Root Directory" on, since the pages are
`../docs`) builds this same export. `vercel.json` serves the landing's assets (asked for under
`/docs/_next`) and sends `/docs/…` and `/new` to the Floor host, `https://floor.inlights.ai`,
which serves the docs, their Markdown and llms.txt, and the console. The early-access form
(`components/landing/early-access.tsx`) posts straight to that host's API (`FLOOR_ORIGIN` in
`data.ts`), which lets any site send it.

| File | What |
|---|---|
| `lib/source.ts` | Reads `../docs` |
| `lib/layout.shared.tsx` | The top bar: logo, links |
| `app/docs/layout.tsx` | The Notebook layout |
| `app/docs/[[...slug]]/page.tsx` | A page: title, Copy Markdown, body |
| `app/docs/search.json/route.ts` | The static search index |
| `components/mdx.tsx` | Components and icons pages can use |
| `app/global.css` | Floor's colours |
