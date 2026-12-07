# The public site: the landing page and the docs (usefloor.dev)

Floor's guides and reference for product developers and their AI agents, public, served by
floord itself. Two parts read the same pages:

- **`site/docs/`**: the pages, Markdown (`.md`) or MDX (`.mdx`), each with a YAML front matter,
  and `meta.json`, which orders them into the sidebar's sections.
- **`site/app/`**: the site people read, built with [Fumadocs](https://fumadocs.dev) (Next.js,
  static export). `bun run build` writes `site/app/out`, which floord serves at `/docs` from
  `server.docs_dir`. Releases ship it next to the console (`/usr/share/floor/docs`).
- **`crates/docs`** (`floor-docs`, built into floord): serves those files, and from the
  Markdown it embeds at build time, everything agents read.

| Address | What |
|---|---|
| `/docs` | The Introduction (`site/docs/index.mdx`) |
| `/docs/<path>` | A page, e.g. `/docs/build/triggers` from `site/docs/build/triggers.md` |
| `/docs/<path>.md` | The same page as Markdown (title, description, body); MDX cards become a list |
| `/docs/llms.txt` | Every page's title, link and description, for agents |
| `/docs/llms-full.txt` | Every page in one Markdown file |
| `/docs/search.json` | The search index the site's search box (Ctrl K) reads, built by Fumadocs |

Agents connected to Floor's MCP server also get `search_docs` and `read_doc`. Without a built
site (`docs_dir` unset or missing), the `.md` pages, llms.txt and MCP search still work and the
pages say how to build it.

The site's own `index.html` is also Floor's landing page, shown at `/` to anyone not signed in
only where `server.landing = "site"`: Floor's hosted service. Self-hosted Floor has no landing
page: `landing` defaults to `"console"`, so `/` is the console and visitors land on its sign-in
page. `landing = "https://…"` sends them to a landing page elsewhere instead. The install
script sets it from `FLOOR_LANDING`.

Pages are sent with `Cache-Control: no-cache` (revalidated by Last-Modified, so a deploy shows
at once); Next's hashed `_next/static` files are kept for a year. Responses are gzipped.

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
   reloads as you edit). To see it the way floord serves it: `bun run build`, then run floord
   with `deploy/floord.dev.toml` (its `docs_dir` is `site/app/out`) and open
   http://localhost:8080/docs.
4. `cargo test -p floor-docs` checks that every page in the sidebar serves as Markdown and that
   every link between pages reaches a page and its heading. Anchors are Fumadocs' (GitHub's):
   `## 1. Make the crate` is `#1-make-the-crate`, a repeat gets `-1`.

Guides are step by step (numbered `##` steps, each with its command or code and what you should
see); reference pages give each item a `###` heading and its signature. Link pages as
`/docs/<section>/<name>`.

In `.mdx` pages, Fumadocs' components work as tags: `<Callout>`, `<Cards>`/`<Card>`, `<Tabs>`,
`<Steps>`. Pages can't import packages (they live outside the app); icons for cards come from
`site/app/components/mdx.tsx`, where a new one is added. Keep MDX to what reads well as Markdown
too: the `.md` version keeps cards (as a list) and callouts (as quotes) and drops other tags.

The docs are public: no secrets, server addresses or customer data.

## The landing page (`/`)

The same app builds the landing page, `site/app/app/(home)/page.tsx`, to `out/index.html`. floord
gives it to `GET /` from anyone not signed in to the console (`floor_docs::landing`); everyone
else gets the console there. The console's sign-in is a token in the browser's storage, which
floord can't see, so the console sets a cookie, `floor_console=1`, while someone is signed in
(`console/src/lib/auth.tsx`). It's only a hint: it picks the page, and the console still needs
its token. `/` varies by that cookie and is checked on every visit, so neither page is kept in
place of the other.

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
