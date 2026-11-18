//! The pages' HTML: Floor's console look (Direction A: dark top bar, the grouped sidebar, the
//! page, "On this page"), with the search dialog and "Copy page as Markdown" in docs.js.

use std::fmt::Write as _;

use crate::pages::{Docs, Page};

pub const CSS: &str = include_str!("docs.css");
pub const JS: &str = include_str!("docs.js");

/// The docs' fonts, the same files the console bundles (SIL Open Font License, beside them in
/// `fonts/`): served from floord, so a page never waits on another host.
pub const FONTS: [(&str, &[u8]); 3] = [
    ("manrope.woff2", include_bytes!("fonts/manrope.woff2")),
    (
        "jetbrains-mono-400.woff2",
        include_bytes!("fonts/jetbrains-mono-400.woff2"),
    ),
    (
        "jetbrains-mono-500.woff2",
        include_bytes!("fonts/jetbrains-mono-500.woff2"),
    ),
];

/// Speculation rules: Chromium fetches a docs page when the pointer rests on its link, and
/// renders it ahead when the click starts, so the click shows it at once.
pub const SPECULATION: &str = r#"{"prefetch":[{"where":{"and":[{"href_matches":"/docs/*"},{"not":{"href_matches":"/docs/*.md"}},{"not":{"href_matches":"/docs/*.txt"}},{"not":{"href_matches":"/docs/*.json"}},{"not":{"href_matches":"/docs/assets/*"}}]},"eagerness":"moderate"}],"prerender":[{"where":{"and":[{"href_matches":"/docs/*"},{"not":{"href_matches":"/docs/*.md"}},{"not":{"href_matches":"/docs/*.txt"}},{"not":{"href_matches":"/docs/*.json"}},{"not":{"href_matches":"/docs/assets/*"}}]},"eagerness":"conservative"}]}"#;

/// A hash of the stylesheet and script, in their links: a change is never served stale from a
/// cache.
fn asset_version() -> &'static str {
    use std::hash::{Hash, Hasher};
    static V: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    V.get_or_init(|| {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        CSS.hash(&mut h);
        JS.hash(&mut h);
        format!("{:x}", h.finish())
    })
}

pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// Floor's mark, as the console draws it (`FloorMark` in console/src/components/layout/ScopeSwitcher.tsx),
/// in its colours for a dark background.
const LOGO: &str = r##"<svg width="22" height="22" viewBox="0 0 64 64" aria-hidden="true"><rect x="4" y="4" width="16" height="16" rx="4" fill="#1aa8c6"/><rect x="24" y="4" width="16" height="16" rx="4" fill="#1aa8c6"/><rect x="44" y="4" width="16" height="16" rx="4" fill="#1aa8c6"/><rect x="4" y="24" width="16" height="16" rx="4" fill="#1aa8c6"/><rect x="24" y="24" width="16" height="16" rx="4" fill="#1aa8c6"/><rect x="44" y="24" width="16" height="16" rx="4" fill="rgba(255,255,255,0.1)"/><rect x="4" y="44" width="16" height="16" rx="4" fill="#1aa8c6"/><rect x="24" y="44" width="16" height="16" rx="4" fill="rgba(255,255,255,0.1)"/><rect x="44" y="44" width="16" height="16" rx="4" fill="rgba(255,255,255,0.1)"/></svg>"##;

fn head(title: &str, description: &str, md: &str) -> String {
    format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title>
<meta name="description" content="{description}">
<link rel="alternate" type="text/markdown" href="{md}">
<link rel="alternate" type="text/plain" title="llms.txt" href="/docs/llms.txt">
<link rel="icon" type="image/svg+xml" href="/favicon.svg">
<link rel="preload" href="/docs/assets/fonts/manrope.woff2" as="font" type="font/woff2" crossorigin>
<link rel="stylesheet" href="/docs/assets/docs.css?v={v}">
<script src="/docs/assets/docs.js?v={v}" defer></script>
</head>
<body>
"#,
        title = escape(title),
        description = escape(description),
        md = escape(md),
        v = asset_version(),
    )
}

fn top_bar() -> String {
    format!(
        r#"<header class="top">
<button type="button" class="menu" aria-label="All docs" aria-controls="sidebar" aria-expanded="false"><svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><path d="M4 7h16M4 12h16M4 17h16"/></svg></button>
<a class="brand" href="/docs">{LOGO}<span>Floor</span></a>
<span class="crumb">Docs</span>
<button type="button" class="search-open" aria-haspopup="dialog"><svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><circle cx="11" cy="11" r="7"/><path d="m20 20-3.5-3.5"/></svg><span>Search the docs</span><kbd>Ctrl K</kbd></button>
<a class="agents" href="/docs/llms.txt">For agents: llms.txt</a>
<a class="console" href="/">Open the console</a>
</header>
"#
    )
}

fn sidebar(docs: &Docs, current: &str) -> String {
    let mut out = String::from(r#"<nav id="sidebar" class="sidebar" aria-label="Docs">"#);
    for s in &docs.sections {
        let _ = write!(
            out,
            r#"<div class="group"><span class="group-title">{}</span>"#,
            escape(&s.title)
        );
        for path in &s.pages {
            let Some(p) = docs.get(path) else { continue };
            let here = if p.path == current {
                r#" aria-current="page""#
            } else {
                ""
            };
            let _ = write!(
                out,
                r#"<a href="/docs/{}"{here}>{}</a>"#,
                escape(&p.path),
                escape(&p.title)
            );
        }
        out.push_str("</div>");
    }
    out.push_str("</nav>");
    out
}

fn search_dialog() -> &'static str {
    r#"<div class="search" hidden>
<div class="search-box" role="dialog" aria-modal="true" aria-label="Search the docs">
<label class="search-field"><svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><circle cx="11" cy="11" r="7"/><path d="m20 20-3.5-3.5"/></svg><span class="sr">Search</span><input type="search" autocomplete="off" spellcheck="false" placeholder="Search guides and reference"><kbd>Esc</kbd></label>
<div class="search-results" role="listbox" aria-label="Results"></div>
<div class="search-foot"><span><kbd>↑ ↓</kbd> to move</span><span><kbd>Enter</kbd> to open</span><span class="right">Agents: search_docs on Floor's MCP</span></div>
</div>
</div>
"#
}

pub fn page(docs: &Docs, p: &Page) -> String {
    let title = format!("{} · Floor docs", p.title);
    let md = format!("/docs/{}.md", p.path);
    let mut out = head(&title, &p.description, &md);
    out.push_str(&top_bar());
    out.push_str(r#"<div class="layout">"#);
    out.push_str(&sidebar(docs, &p.path));
    out.push_str(r#"<main class="main"><article class="doc">"#);
    let file = format!("{}.md", p.path.rsplit('/').next().unwrap_or(&p.path));
    let _ = write!(
        out,
        r#"<div class="doc-top"><div class="crumbs">{section}<span>{title}</span></div><div class="doc-actions"><button type="button" class="copy-page" data-md="{md}"><svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true"><rect x="8" y="8" width="12" height="12" rx="2"/><path d="M4 16V6a2 2 0 0 1 2-2h10"/></svg><span>Copy page as Markdown</span></button><a class="md-link" href="{md}">{file}</a></div></div>"#,
        section = if p.section.is_empty() {
            String::new()
        } else {
            format!(
                r#"<span>{}</span><span aria-hidden="true">/</span>"#,
                escape(&p.section)
            )
        },
        title = escape(&p.title),
        md = escape(&md),
        file = escape(&file),
    );
    let _ = write!(out, "<h1>{}</h1>", escape(&p.title));
    if !p.description.is_empty() {
        let _ = write!(out, r#"<p class="lede">{}</p>"#, escape(&p.description));
    }
    out.push_str(&p.html);
    let (prev, next) = docs.neighbours(&p.path);
    if prev.is_some() || next.is_some() {
        out.push_str(r#"<nav class="pager" aria-label="Next and previous">"#);
        if let Some(pr) = prev {
            let _ = write!(
                out,
                r#"<a href="/docs/{}"><span>Previous</span><strong>{}</strong></a>"#,
                escape(&pr.path),
                escape(&pr.title)
            );
        } else {
            out.push_str("<span></span>");
        }
        if let Some(nx) = next {
            let _ = write!(
                out,
                r#"<a class="next" href="/docs/{}"><span>Next</span><strong>{}</strong></a>"#,
                escape(&nx.path),
                escape(&nx.title)
            );
        }
        out.push_str("</nav>");
    }
    out.push_str("</article>");
    let toc: Vec<_> = p.headings.iter().filter(|h| h.level == 2).collect();
    out.push_str(r#"<aside class="toc" aria-label="On this page">"#);
    if !toc.is_empty() {
        out.push_str(r#"<span class="group-title">On this page</span>"#);
        for h in toc {
            let _ = write!(
                out,
                r##"<a href="#{}">{}</a>"##,
                escape(&h.id),
                escape(&h.text)
            );
        }
    }
    let _ = write!(
        out,
        r#"<div class="toc-foot"><a href="{}">This page as Markdown</a><a href="/docs/llms.txt">All pages, for agents</a></div></aside>"#,
        escape(&md)
    );
    out.push_str("</main></div>");
    out.push_str(search_dialog());
    out.push_str("</body></html>\n");
    out
}

pub fn home(docs: &Docs) -> String {
    let (title, description, intro) = match docs.home() {
        Some(h) => (h.title.as_str(), h.description.as_str(), h.html.as_str()),
        None => ("Floor docs", "", ""),
    };
    let mut out = head(
        &format!("{title} · Floor docs"),
        description,
        "/docs/index.md",
    );
    out.push_str(&top_bar());
    out.push_str(r#"<main class="home">"#);
    let _ = write!(
        out,
        r#"<section class="hero"><h1>{}</h1><p class="lede">{}</p>{intro}"#,
        escape(title),
        escape(description)
    );
    if let Some(first) = docs.sections.first().and_then(|s| s.pages.last()) {
        let _ = write!(
            out,
            r#"<div class="hero-actions"><a class="button primary" href="/docs/{}">Build your first backend</a><a class="button" href="/docs/start/install">Install the floor CLI</a></div>"#,
            escape(first)
        );
    }
    out.push_str("</section>");
    out.push_str(
        r#"<section class="install" aria-label="Install"><span>Install</span><code>curl -fsSL https://floor.inlights.ai/install.sh | sh</code><button type="button" class="copy-text" data-text="curl -fsSL https://floor.inlights.ai/install.sh | sh">Copy</button></section>"#,
    );
    for s in &docs.sections {
        let _ = write!(
            out,
            r#"<section class="cards-section"><h2>{}</h2><div class="cards">"#,
            escape(&s.title)
        );
        for path in &s.pages {
            let Some(p) = docs.get(path) else { continue };
            let _ = write!(
                out,
                r#"<a class="card" href="/docs/{}"><strong>{}</strong><span>{}</span></a>"#,
                escape(&p.path),
                escape(&p.title),
                escape(&p.description)
            );
        }
        out.push_str("</div></section>");
    }
    out.push_str(
        r#"<section class="agents-card"><h2>For AI agents</h2><p><a href="/docs/llms.txt">/docs/llms.txt</a> lists every page; <a href="/docs/llms-full.txt">/docs/llms-full.txt</a> is all of them in one Markdown file; any page is Markdown at its address plus <code>.md</code>. Connected to Floor's MCP server, an agent can call <code>search_docs</code> and <code>read_doc</code>.</p></section>"#,
    );
    out.push_str("</main>");
    out.push_str(search_dialog());
    out.push_str("</body></html>\n");
    out
}

pub fn not_found(docs: &Docs) -> String {
    let mut out = head("Not found · Floor docs", "", "/docs/llms.txt");
    out.push_str(&top_bar());
    out.push_str(r#"<div class="layout">"#);
    out.push_str(&sidebar(docs, ""));
    out.push_str(r#"<main class="main"><article class="doc"><h1>No page here</h1><p class="lede">It may have moved. Search the docs, or start from <a href="/docs">the docs' home</a>.</p></article></main></div>"#);
    out.push_str(search_dialog());
    out.push_str("</body></html>\n");
    out
}
