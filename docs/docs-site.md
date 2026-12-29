# The public site: the landing page and the docs (usefloor.dev)

Floor's guides and reference for product developers and their AI agents, public, on Floor's own
site (`floor_docs::FLOOR_SITE`, today https://usefloor.dev, on Vercel until it switches to
Cloudflare: [cloudflare.md](cloudflare.md)). floord serves no
docs and no landing page: `/` on any Floor is the console, which sends anyone not signed in to
its sign-in page, and the console's Docs links lead to Floor's site. Its parts:

- **`site/docs/`**: the pages, Markdown (`.md`) or MDX (`.mdx`), each with a YAML front matter,
  and `meta.json`, which orders them into the sidebar's sections.
- **`site/app/`**: the site, built with [Fumadocs](https://fumadocs.dev) (Next.js, static
  export). `bun run build` first runs `scripts/agent-docs.mjs`, which writes the docs for agents
  into `public/docs/` (and stops the build if a link between pages is broken), then exports
  everything to `site/app/out`.
- **`crates/docs`** (`floor-docs`, in floord): Floor's site and docs addresses as constants
  (`FLOOR_SITE`, `FLOOR_DOCS`; the console has the same in `src/lib/floor.ts`), and the MCP
  tools `search_docs` and `read_doc`, which answer from the site's `pages.json`, fetched when
  floord starts and every hour after.

| Address on Floor's site | What |
|---|---|
| `/docs` | The Introduction (`site/docs/index.mdx`) |
| `/docs/<path>` | A page, e.g. `/docs/build/triggers` from `site/docs/build/triggers.md` |
| `/docs/<path>.md` | The same page as Markdown (title, description, body); MDX cards become a list |
| `/docs/llms.txt` | Every page's title, link and description, for agents |
| `/docs/llms-full.txt` | Every page in one Markdown file |
| `/docs/pages.json` | Every page's Markdown with the sidebar's sections, for floord's docs search |
| `/docs/search.json` | The search index the site's search box (Ctrl K) reads, built by Fumadocs |

## Search and share cards

Every page sets its description, canonical link, Open Graph tags and X card through
`site/app/lib/seo.ts` (`pageMeta`); the docs pages take theirs from each page's front matter.
The site also serves `/robots.txt`, `/sitemap.xml` (the landing page and every docs page) and
`/manifest.webmanifest` (`site/app/app/robots.ts`, `sitemap.ts`, `manifest.ts`). The share image
(`public/og.png`, 1200x630) and the app icons (`apple-touch-icon.png`, `icon-192.png`,
`icon-512.png`) are committed PNGs made by `node scripts/brand-images.mjs`: run it again after
changing the headline (`headline` in `lib/seo.ts`, which the home page shows too), the colours or
the mark. A new headline also goes in the image's description in `console/index.html`, and in the demo
video (`public/demo/floor-fleet.mp4`), which shows it at the start and end, with its captions (`.vtt`).

The console's card is in `console/index.html`, with the same image from Floor's site. Every console
page has that one card: link previews don't run scripts, and nothing about a project may show in one.

Floor's addresses are in the code, not settings: no floord.toml key or environment variable
changes them; only an install's own address (`server.public_url`) differs.

## Adding or changing a page

1. Write `site/docs/<section>/<name>.md`, starting with its front matter:

   ```markdown
   ---
   title: "Jobs and schedules"
   description: "One sentence: what the reader gets from this page."
   ---
   ```

2. Put `./<section>/<name>` in `site/docs/meta.json`, under its section's `---Title---`
   separator, in reading order. A page that isn't there isn't in the sidebar, llms.txt or MCP
   search.
3. Preview: `cd site/app && bun install && bun run dev`, then http://localhost:3000/docs (it
   reloads as you edit; the `.md` versions and llms.txt are written when it starts).
4. `bun run build` (CI runs it) checks that every link between pages reaches a page and its
   heading. Anchors are Fumadocs' (GitHub's): `## 1. Make the crate` is `#1-make-the-crate`, a
   repeat gets `-1`.

Guides are step by step (numbered `##` steps, each with its command or code and what you should
see); reference pages give each item a `###` heading and its signature. Link pages as
`/docs/<section>/<name>`.

In `.mdx` pages, Fumadocs' components work as tags: `<Callout>`, `<Cards>`/`<Card>`, `<Tabs>`,
`<Steps>`. Pages can't import packages (they live outside the app); icons for cards come from
`site/app/components/mdx.tsx`, where a new one is added. Keep MDX to what reads well as Markdown
too: the `.md` version keeps cards (as a list) and callouts (as quotes) and drops other tags.

The docs are public: no secrets, server addresses or customer data.

## The landing page (`/`)

The same app builds the landing page, `site/app/app/(home)/page.tsx`, which Floor's own site
serves (`floor_docs::FLOOR_SITE`). floord doesn't: a Floor installed anywhere has no landing
page, and its `/` is the console.

The page was built from the approved design (artifact H6MFY79v6tR6jrXXy7UyCK): its sections are
in `components/landing/` (`sections.tsx` and `mocks.tsx` came from the design's HTML; `nav.tsx`,
`ways.tsx` and `more.tsx` are written by hand), its products and links in `data.ts`, and its
styles in `landing.css`, all under `.f-lp`. Its links are plain `<a>`s: the docs and the console
are other pages, not routes of this one. "Start a project" goes to the console's `/new`, which
asks for sign-in first.

## The docs site

`site/app` is Fumadocs' Notebook layout with the navigation on top: Floor's logo, search,
Guides, Reference, llms.txt and the console; the sidebar from `meta.json`; "On this page" on the
right; Copy Markdown and Open (the `.md`, or the page in ChatGPT, Claude, Cursor or Scira) on every
page. Colours are Floor's
(`app/global.css`): ink and snow, Geist, Signal green for what's current. Dark by default.

There is no "Ask AI" chat: the site is static and Floor has no docs assistant yet.
