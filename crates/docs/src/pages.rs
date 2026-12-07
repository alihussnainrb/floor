//! The pages: read once from the embedded files (`site/docs`), indexed for search and served as
//! Markdown. People read the same pages on the Fumadocs site (`site/app`), which floord serves
//! as files; the sidebar for both is `site/docs/meta.json`.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::OnceLock;

use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use serde::{Deserialize, Serialize};

mod files {
    include!(concat!(env!("OUT_DIR"), "/files.rs"));
}

/// `site/docs/meta.json`, Fumadocs' sidebar: `"index"`, then `"---Section---"` separators each
/// followed by its pages as `"./start/install"`.
#[derive(Deserialize)]
struct Meta {
    #[serde(default)]
    pages: Vec<String>,
}

#[derive(Default)]
struct Front {
    title: String,
    description: String,
}

pub struct Section {
    pub title: String,
    pub pages: Vec<String>,
}

pub struct Heading {
    pub level: u8,
    pub id: String,
    pub text: String,
}

pub struct Page {
    /// `start/first-backend`, or `index` for the home page.
    pub path: String,
    pub title: String,
    pub description: String,
    /// The section's title, `""` for the home page.
    pub section: String,
    /// The Markdown after the front matter.
    pub body: String,
    pub headings: Vec<Heading>,
    /// Plain text, for search.
    text: String,
}

pub struct Docs {
    pub sections: Vec<Section>,
    pages: HashMap<String, Page>,
}

/// One search result.
#[derive(Debug, Clone, Serialize)]
pub struct Hit {
    pub path: String,
    pub url: String,
    pub title: String,
    pub section: String,
    /// The heading the match is under, when it isn't the page's top.
    pub heading: Option<String>,
    pub snippet: String,
}

/// Every page, parsed on first use.
pub fn docs() -> &'static Docs {
    static DOCS: OnceLock<Docs> = OnceLock::new();
    DOCS.get_or_init(load)
}

fn load() -> Docs {
    let meta: Meta = files::FILES
        .iter()
        .find(|(p, _)| *p == "meta.json")
        .and_then(|(_, t)| serde_json::from_str(t).ok())
        .unwrap_or(Meta { pages: vec![] });
    let mut nav: Vec<Section> = Vec::new();
    for item in &meta.pages {
        if let Some(title) = item.strip_prefix("---").and_then(|t| t.strip_suffix("---")) {
            nav.push(Section {
                title: title.to_owned(),
                pages: vec![],
            });
        } else if let Some(section) = nav.last_mut()
            && !item.starts_with('[')
            && !item.starts_with("...")
        {
            section.pages.push(item.trim_start_matches("./").to_owned());
        }
    }
    let mut section_of = HashMap::new();
    for s in &nav {
        for p in &s.pages {
            section_of.insert(p.clone(), s.title.clone());
        }
    }
    let mut pages = HashMap::new();
    for (file, text) in files::FILES {
        let (path, mdx) = match (file.strip_suffix(".md"), file.strip_suffix(".mdx")) {
            (Some(p), _) => (p, false),
            (_, Some(p)) => (p, true),
            _ => continue,
        };
        let (front, body) = split_front(text);
        let body = if mdx {
            mdx_to_markdown(body)
        } else {
            body.trim().to_owned()
        };
        let (headings, plain) = outline(&body);
        pages.insert(
            path.to_owned(),
            Page {
                path: path.to_owned(),
                title: if front.title.is_empty() {
                    path.rsplit('/').next().unwrap_or(path).replace('-', " ")
                } else {
                    front.title
                },
                description: front.description,
                section: section_of.get(path).cloned().unwrap_or_default(),
                body,
                headings,
                text: plain,
            },
        );
    }
    // Only pages that exist stay in the sidebar (a page still being written isn't a dead link).
    let sections = nav
        .into_iter()
        .map(|s| Section {
            title: s.title,
            pages: s
                .pages
                .into_iter()
                .filter(|p| pages.contains_key(p))
                .collect(),
        })
        .filter(|s| !s.pages.is_empty())
        .collect();
    Docs { sections, pages }
}

/// `---\ntitle: "…"\ndescription: "…"\n---\nbody` → the front matter and the body. Values are
/// YAML scalars as the pages write them: in double quotes (JSON's escapes) or bare.
fn split_front(text: &str) -> (Front, &str) {
    let text = text.trim_start_matches('\u{feff}');
    let Some(rest) = text
        .strip_prefix("---\n")
        .or_else(|| text.strip_prefix("---\r\n"))
    else {
        return (Front::default(), text);
    };
    let Some(end) = rest.find("\n---") else {
        return (Front::default(), text);
    };
    let mut front = Front::default();
    for line in rest[..end].lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        let value = if value.starts_with('"') {
            serde_json::from_str::<String>(value).unwrap_or_default()
        } else {
            value.trim_matches('\'').to_owned()
        };
        match key.trim() {
            "title" => front.title = value,
            "description" => front.description = value,
            _ => {}
        }
    }
    let body = rest[end + 4..].trim_start_matches(['\r', '\n']);
    (front, body)
}

/// An MDX page's body as plain Markdown, for agents and search: `<Card title href>text</Card>`
/// becomes a link in a list, a `<Callout>`'s lines a quote, and other tags go.
fn mdx_to_markdown(body: &str) -> String {
    fn attr(tag: &str, name: &str) -> Option<String> {
        let start = tag.find(&format!("{name}=\""))? + name.len() + 2;
        let len = tag[start..].find('"')?;
        Some(tag[start..start + len].to_owned())
    }
    let mut out = String::new();
    let mut callout = false;
    let mut fenced = false;
    for line in body.trim().lines() {
        let t = line.trim();
        if t.starts_with("```") {
            fenced = !fenced;
        }
        if fenced || t.starts_with("```") {
            out.push_str(line);
            out.push('\n');
            continue;
        }
        if t.starts_with("import ") || t.starts_with("export ") {
            continue;
        }
        if t.starts_with("<Card ") {
            // The opening tag ends at the first `>` outside quotes and `{…}` (an
            // `icon={<Cpu />}` has its own).
            let (mut depth, mut quoted, mut end) = (0usize, false, None);
            for (i, c) in t.char_indices() {
                match c {
                    '"' if depth == 0 => quoted = !quoted,
                    '{' if !quoted => depth += 1,
                    '}' if !quoted => depth = depth.saturating_sub(1),
                    '>' if !quoted && depth == 0 => {
                        end = Some(i);
                        break;
                    }
                    _ => {}
                }
            }
            let (tag, rest) = end.map_or((t, ""), |i| (&t[..i], &t[i + 1..]));
            let title = attr(tag, "title").unwrap_or_default();
            let href = attr(tag, "href").unwrap_or_default();
            let text = Some(rest.trim_end_matches("</Card>").trim())
                .filter(|r| !r.is_empty() && !tag.ends_with('/'));
            match text {
                Some(text) => {
                    let _ = writeln!(out, "- [{title}]({href}): {text}");
                }
                None => {
                    let _ = writeln!(out, "- [{title}]({href})");
                }
            }
            continue;
        }
        if t.starts_with("<Callout") {
            callout = true;
            continue;
        }
        if t == "</Callout>" {
            callout = false;
            out.push('\n');
            continue;
        }
        if t.starts_with('<') && t.ends_with('>') && !t.contains(' ') {
            // <Cards>, </Cards> and the like.
            continue;
        }
        if callout {
            let _ = writeln!(out, "> {t}");
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    // Collapse the blank lines the dropped tags leave.
    let mut tidy = String::new();
    let mut blank = 0;
    for line in out.lines() {
        if line.trim().is_empty() {
            blank += 1;
            if blank > 1 {
                continue;
            }
        } else {
            blank = 0;
        }
        tidy.push_str(line);
        tidy.push('\n');
    }
    tidy.trim().to_owned()
}

/// A heading's anchor, as Fumadocs makes it (github-slugger): lower case, letters, digits, `-`
/// and `_` kept, each space a `-`, everything else dropped.
pub fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.trim().chars() {
        if c.is_alphanumeric() || c == '-' || c == '_' {
            out.extend(c.to_lowercase());
        } else if c == ' ' {
            out.push('-');
        }
    }
    if out.is_empty() {
        "section".into()
    } else {
        out
    }
}

/// A page's headings (with the anchors Fumadocs gives them) and its plain text, for search.
/// The site renders the page itself.
fn outline(body: &str) -> (Vec<Heading>, String) {
    let opts = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_HEADING_ATTRIBUTES
        | Options::ENABLE_SMART_PUNCTUATION;
    let mut headings = Vec::new();
    let mut used: HashMap<String, usize> = HashMap::new();
    let mut plain = String::new();
    let mut heading: Option<(u8, Option<String>, String)> = None;
    for event in Parser::new_ext(body, opts) {
        match event {
            Event::Start(Tag::Heading { level, id, .. }) => {
                let lvl = match level {
                    HeadingLevel::H1 => 1,
                    HeadingLevel::H2 => 2,
                    HeadingLevel::H3 => 3,
                    _ => 4,
                };
                heading = Some((lvl, id.map(|s| s.to_string()), String::new()));
            }
            Event::End(TagEnd::Heading(_)) => {
                let Some((level, id, text)) = heading.take() else {
                    continue;
                };
                let base = id.unwrap_or_else(|| slug(&text));
                // Repeats get -1, -2, … like github-slugger.
                let n = used.entry(base.clone()).or_insert(0);
                let anchor = if *n == 0 { base } else { format!("{base}-{n}") };
                *n += 1;
                let _ = writeln!(plain, "{text}");
                headings.push(Heading {
                    level,
                    id: anchor,
                    text,
                });
            }
            Event::Text(t) | Event::Code(t) => match &mut heading {
                Some((_, _, text)) => text.push_str(&t),
                None => {
                    plain.push_str(&t);
                    plain.push(' ');
                }
            },
            _ => {}
        }
    }
    (headings, plain)
}

impl Docs {
    #[cfg(test)]
    pub fn get(&self, path: &str) -> Option<&Page> {
        self.pages.get(path)
    }

    /// The home page (`site/docs/index.md`), when there is one.
    pub fn home(&self) -> Option<&Page> {
        self.pages.get("index")
    }

    /// Pages in sidebar order.
    pub fn ordered(&self) -> impl Iterator<Item = &Page> {
        self.sections
            .iter()
            .flat_map(|s| s.pages.iter())
            .filter_map(|p| self.pages.get(p))
    }

    /// A page as Markdown: its title as `#`, its description, then its body.
    pub fn markdown(&self, path: &str) -> Option<String> {
        let p = self.pages.get(path)?;
        let mut out = format!("# {}\n\n", p.title);
        if !p.description.is_empty() {
            let _ = write!(out, "> {}\n\n", p.description);
        }
        out.push_str(&p.body);
        out.push('\n');
        Some(out)
    }

    /// llms.txt: what Floor is, then every page with its link (as Markdown) and description.
    pub fn llms_txt(&self) -> String {
        let mut out = String::from(
            "# Floor\n\n> An open platform for connected products: product backends in Rust (the `floor` crate), devices and MQTT, files, messages, sign-in, deploys. These are its public docs; every page is also Markdown at its URL plus `.md`.\n\n",
        );
        if let Some(h) = self.home() {
            let _ = write!(
                out,
                "- [{}](/docs/index.md): {}\n\n",
                h.title, h.description
            );
        }
        for s in &self.sections {
            let _ = writeln!(out, "## {}\n", s.title);
            for p in s.pages.iter().filter_map(|p| self.pages.get(p)) {
                let _ = writeln!(
                    out,
                    "- [{}](/docs/{}.md): {}",
                    p.title, p.path, p.description
                );
            }
            out.push('\n');
        }
        out
    }

    /// Every page in one Markdown file, in sidebar order.
    pub fn llms_full(&self) -> String {
        let mut out = String::from("# Floor docs\n\n");
        let pages = self.home().into_iter().chain(self.ordered());
        for p in pages {
            let _ = write!(out, "---\n\nSource: /docs/{}\n\n", p.path);
            out.push_str(&self.markdown(&p.path).unwrap_or_default());
            out.push('\n');
        }
        out
    }
}

/// The pages that best match `query`: every word must appear; the title counts most, then
/// headings, then the text.
pub fn search(query: &str, limit: usize) -> Vec<Hit> {
    let words: Vec<String> = query
        .split_whitespace()
        .map(str::to_lowercase)
        .filter(|w| !w.is_empty())
        .collect();
    if words.is_empty() {
        return vec![];
    }
    let docs = docs();
    let mut scored: Vec<(u32, Hit)> = Vec::new();
    for p in docs.home().into_iter().chain(docs.ordered()) {
        let title = p.title.to_lowercase();
        let text = p.text.to_lowercase();
        let desc = p.description.to_lowercase();
        if !words
            .iter()
            .all(|w| title.contains(w) || text.contains(w) || desc.contains(w))
        {
            continue;
        }
        let mut score = 0u32;
        let mut heading = None;
        for w in &words {
            if title.contains(w) {
                score += 10;
            }
            if desc.contains(w) {
                score += 3;
            }
            score += text.matches(w.as_str()).count().min(10) as u32;
        }
        let best = p
            .headings
            .iter()
            .filter(|h| h.level >= 2)
            .map(|h| {
                let t = h.text.to_lowercase();
                (words.iter().filter(|w| t.contains(w.as_str())).count(), h)
            })
            .filter(|(n, _)| *n > 0)
            .max_by_key(|(n, _)| *n);
        if let Some((n, h)) = best {
            score += 5 * n as u32;
            heading = Some(h);
        }
        let snippet = snippet(&p.text, &words[0]);
        scored.push((
            score,
            Hit {
                path: p.path.clone(),
                url: match heading {
                    Some(h) => format!("{}/{}#{}", crate::FLOOR_DOCS, p.path, h.id),
                    None => format!("{}/{}", crate::FLOOR_DOCS, p.path),
                },
                title: p.title.clone(),
                section: p.section.clone(),
                heading: heading.map(|h| h.text.clone()),
                snippet: if snippet.is_empty() {
                    p.description.clone()
                } else {
                    snippet
                },
            },
        ));
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.path.cmp(&b.1.path)));
    scored.into_iter().take(limit).map(|(_, h)| h).collect()
}

/// About 160 characters of `text` around the first `word`.
fn snippet(text: &str, word: &str) -> String {
    let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let lower = flat.to_lowercase();
    let Some(at) = lower.find(word) else {
        return String::new();
    };
    let start = flat[..at]
        .char_indices()
        .rev()
        .nth(60)
        .map_or(0, |(i, _)| i);
    let end = flat[at..]
        .char_indices()
        .nth(100)
        .map_or(flat.len(), |(i, _)| at + i);
    let mut s = String::new();
    if start > 0 {
        s.push('…');
    }
    s.push_str(flat[start..end].trim());
    if end < flat.len() {
        s.push('…');
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn front_matter_and_anchors() {
        let (f, body) = split_front(
            "---\ntitle: \"Hello \\\"you\\\"\"\ndescription: D\n---\n\n## 1. Make it\ntext",
        );
        assert_eq!(
            (f.title.as_str(), f.description.as_str()),
            ("Hello \"you\"", "D")
        );
        assert!(body.starts_with("## 1. Make it"));
        let (headings, plain) = outline(
            "## 1. Make the `crate`\n\nSome text.\n\n## Make the crate\n\n## Make the crate\n",
        );
        assert_eq!(headings[0].id, "1-make-the-crate");
        assert_eq!(headings[0].text, "1. Make the crate");
        assert_eq!(headings[1].id, "make-the-crate");
        assert_eq!(headings[2].id, "make-the-crate-1");
        assert!(plain.contains("Some text."));
        assert_eq!(slug("cx.notify"), "cxnotify");
        assert_eq!(slug("What's in it?"), "whats-in-it");
    }

    #[test]
    fn mdx_pages_read_as_markdown() {
        let md = mdx_to_markdown(
            "Intro.\n\n<Cards>\n<Card title=\"Install\" href=\"/docs/start/install\">Get the CLI.</Card>\n<Card title=\"Rules\" href=\"/docs/rules\" />\n<Card icon={<Cpu className=\"x\" />} title=\"Devices\" href=\"/docs/devices\">Hear them.</Card>\n</Cards>\n\n<Callout title=\"For agents\">\nRead llms.txt.\n</Callout>\n\n```tsx\n<Card title=\"kept\" />\n```",
        );
        assert!(md.contains("- [Install](/docs/start/install): Get the CLI."));
        assert!(md.contains("- [Rules](/docs/rules)\n"));
        assert!(
            md.contains("- [Devices](/docs/devices): Hear them.\n"),
            "{md}"
        );
        assert!(md.contains("> Read llms.txt."));
        assert!(!md.contains("<Cards>") && !md.contains("Callout"));
        assert!(
            md.contains("<Card title=\"kept\" />"),
            "code stays as written"
        );
    }

    #[test]
    fn snippets_sit_around_the_word() {
        let s = snippet(
            "a b c the gate opens when a known plate arrives d e f",
            "plate",
        );
        assert!(s.contains("known plate"));
    }
}
