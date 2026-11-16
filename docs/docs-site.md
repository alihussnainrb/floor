# The public docs (floor.inlights.ai/docs)

Floor's guides and reference for product developers and their AI agents, public, served by
floord itself (`crates/docs`). The pages are Markdown in `site/docs/`, built into floord.

| Address | What |
|---|---|
| `/docs` | The home page (`site/docs/index.md`, then a card per page) |
| `/docs/<path>` | A page, e.g. `/docs/build/triggers` from `site/docs/build/triggers.md` |
| `/docs/<path>.md` | The same page as Markdown (title, description, body) |
| `/docs/llms.txt` | Every page's title, link and description, for agents |
| `/docs/llms-full.txt` | Every page in one Markdown file |
| `/docs/search.json` | What the search box (Ctrl K, `/`) reads |

Agents connected to Floor's MCP server also get `search_docs` and `read_doc`.

## Adding or changing a page

1. Write `site/docs/<section>/<name>.md`, starting with its front matter:

   ```markdown
   +++
   title = "Jobs and schedules"
   description = "One sentence: what the reader gets from this page."
   +++
   ```

2. Put its path in `site/docs/nav.toml`, in its section, in reading order. A page that isn't
   there is still served, but isn't in the sidebar, the home page, llms.txt or search.
3. Preview: `cargo run -p floor-docs --example preview`, then http://127.0.0.1:4100/docs.
   `cargo test -p floor-docs` checks that every page in the sidebar renders.

Guides are step by step (numbered `##` steps, each with its command or code and what you should
see); reference pages give each item a `###` heading and its signature. Link pages as
`/docs/<section>/<name>`. Raw HTML in a page is shown as text. The docs are public: no secrets,
server addresses or customer data.
