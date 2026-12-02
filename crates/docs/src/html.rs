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

/// Floor's logo, Parquet, as the console draws it (`FloorLogo` in console/src/components/brand/FloorLogo.tsx):
/// the small lockup in snow with its lit tile in Signal green, for the dark top bar.
const LOGO: &str = r##"<svg width="70.12" height="22" viewBox="6 6 280.47 88" role="img" aria-label="Floor"><path fill="#F2F4F7" d="M6 16C6 10.48 10.48 6 16 6L59.75 6C60.3 6 60.75 6.45 60.75 7L60.75 31.75C60.75 32.3 60.3 32.75 59.75 32.75L7 32.75C6.45 32.75 6 32.3 6 31.75ZM67.25 7C67.25 6.45 67.7 6 68.25 6L84 6C89.52 6 94 10.48 94 16L94 59.75C94 60.3 93.55 60.75 93 60.75L68.25 60.75C67.7 60.75 67.25 60.3 67.25 59.75ZM39.25 68.25C39.25 67.7 39.7 67.25 40.25 67.25L93 67.25C93.55 67.25 94 67.7 94 68.25L94 84C94 89.52 89.52 94 84 94L40.25 94C39.7 94 39.25 93.55 39.25 93ZM6 40.25C6 39.7 6.45 39.25 7 39.25L31.75 39.25C32.3 39.25 32.75 39.7 32.75 40.25L32.75 93C32.75 93.55 32.3 94 31.75 94L16 94C10.48 94 6 89.52 6 84Z"/><path fill="#4CC38A" d="M39.25 40.25C39.25 39.7 39.7 39.25 40.25 39.25L59.75 39.25C60.3 39.25 60.75 39.7 60.75 40.25L60.75 59.75C60.75 60.3 60.3 60.75 59.75 60.75L40.25 60.75C39.7 60.75 39.25 60.3 39.25 59.75Z"/><path fill="#F2F4F7" d="M147.55 28.79L147.55 37.39L120.4 37.39L120.4 28.79ZM128.07 71.21L128.07 22.89Q128.07 19.08 129.58 16.53Q131.08 13.98 134.03 12.67Q136.99 11.37 141.32 11.37Q143.29 11.37 145.08 11.37Q146.87 11.37 147.55 11.37L147.55 19.96Q147.07 19.96 145.76 19.96Q144.46 19.96 143.57 19.96Q141.04 19.96 139.96 21.04Q138.87 22.13 138.87 24.7L138.87 71.21ZM163.21 11.37L163.21 71.21L152.41 71.21L152.41 11.37ZM189.68 72.17Q183.37 72.17 178.59 69.4Q173.81 66.63 171.16 61.65Q168.51 56.67 168.51 50.04Q168.51 43.41 171.16 38.41Q173.81 33.41 178.59 30.62Q183.37 27.83 189.68 27.83Q196.02 27.83 200.78 30.62Q205.54 33.41 208.19 38.41Q210.84 43.41 210.84 50.04Q210.84 56.67 208.19 61.65Q205.54 66.63 200.78 69.4Q196.02 72.17 189.68 72.17ZM189.68 63.25Q192.77 63.25 195.08 61.67Q197.39 60.08 198.65 57.11Q199.92 54.14 199.92 50.04Q199.92 45.9 198.65 42.93Q197.39 39.96 195.08 38.35Q192.77 36.75 189.68 36.75Q186.59 36.75 184.28 38.35Q181.97 39.96 180.7 42.93Q179.44 45.9 179.44 50.04Q179.44 54.14 180.7 57.11Q181.97 60.08 184.28 61.67Q186.59 63.25 189.68 63.25ZM235.54 72.17Q229.24 72.17 224.46 69.4Q219.68 66.63 217.03 61.65Q214.38 56.67 214.38 50.04Q214.38 43.41 217.03 38.41Q219.68 33.41 224.46 30.62Q229.24 27.83 235.54 27.83Q241.89 27.83 246.65 30.62Q251.41 33.41 254.06 38.41Q256.71 43.41 256.71 50.04Q256.71 56.67 254.06 61.65Q251.41 66.63 246.65 69.4Q241.89 72.17 235.54 72.17ZM235.54 63.25Q238.63 63.25 240.94 61.67Q243.25 60.08 244.52 57.11Q245.78 54.14 245.78 50.04Q245.78 45.9 244.52 42.93Q243.25 39.96 240.94 38.35Q238.63 36.75 235.54 36.75Q232.45 36.75 230.14 38.35Q227.83 39.96 226.57 42.93Q225.3 45.9 225.3 50.04Q225.3 54.14 226.57 57.11Q227.83 60.08 230.14 61.67Q232.45 63.25 235.54 63.25ZM262.25 71.21L262.25 28.79L272.65 28.79L272.65 35.9L272.77 35.9Q273.94 32.17 276.45 30.3Q278.96 28.43 283.09 28.43Q284.14 28.43 284.98 28.47Q285.82 28.51 286.47 28.55L286.47 37.99Q285.86 37.91 284.46 37.81Q283.05 37.71 281.57 37.71Q279.16 37.71 277.23 38.82Q275.3 39.92 274.18 42.11Q273.05 44.3 273.05 47.59L273.05 71.21Z"/></svg>"##;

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
<a class="brand" href="/docs">{LOGO}</a>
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
