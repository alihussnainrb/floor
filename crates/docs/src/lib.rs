//! Where Floor's own site and docs are, and docs search for floord's agents.
//!
//! floord serves no docs and no landing page: both live on Floor's own site ([`FLOOR_SITE`]),
//! built from `site/` (the pages are `site/docs/`). The site also publishes the pages for
//! agents (`/docs/<path>.md`, `llms.txt`, `llms-full.txt`, `pages.json`). floord's MCP tools
//! `search_docs` and `read_doc` answer from `pages.json`, fetched in the background
//! ([`refresh_in_background`]).

mod pages;

pub use pages::{Hit, page_markdown, refresh_in_background, search};

/// Floor's own site, where its landing page is. Fixed here, not in any setting: a Floor
/// installed anywhere (every floord is a self-hosted Floor) links to Floor's site, never to a
/// copy of its own.
pub const FLOOR_SITE: &str = "https://floor.yarrel.com";

/// Floor's docs, on Floor's own site: where the console's Docs links and docs search lead.
pub const FLOOR_DOCS: &str = "https://floor.yarrel.com/docs";
