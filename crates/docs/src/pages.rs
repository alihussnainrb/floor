//! The pages: read once from the embedded files, rendered to HTML, indexed for search.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::OnceLock;

use pulldown_cmark::{CowStr, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use serde::{Deserialize, Serialize};

mod files {
    include!(concat!(env!("OUT_DIR"), "/files.rs"));
}

#[derive(Deserialize)]
struct Nav {
    #[serde(default)]
    section: Vec<NavSection>,
}

#[derive(Deserialize)]
struct NavSection {
    title: String,
    pages: Vec<String>,
}

#[derive(Deserialize, Default)]
struct Front {
    title: String,
    #[serde(default)]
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
    pub html: String,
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
    let nav: Nav = files::FILES
        .iter()
        .find(|(p, _)| *p == "nav.toml")
        .and_then(|(_, t)| toml::from_str(t).ok())
        .unwrap_or(Nav { section: vec![] });
    let mut section_of = HashMap::new();
    for s in &nav.section {
        for p in &s.pages {
            section_of.insert(p.clone(), s.title.clone());
        }
    }
    let mut pages = HashMap::new();
    for (file, text) in files::FILES {
        let Some(path) = file.strip_suffix(".md") else {
            continue;
        };
        let (front, body) = split_front(text);
        let (html, headings, plain) = render(body);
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
                body: body.trim().to_owned(),
                html,
                headings,
                text: plain,
            },
        );
    }
    // Only pages that exist stay in the sidebar (a page still being written isn't a dead link).
    let sections = nav
        .section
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

/// `+++\ntitle = "…"\n+++\nbody` → the front matter and the body.
fn split_front(text: &str) -> (Front, &str) {
    let text = text.trim_start_matches('\u{feff}');
    let Some(rest) = text
        .strip_prefix("+++\n")
        .or_else(|| text.strip_prefix("+++\r\n"))
    else {
        return (Front::default(), text);
    };
    match rest.find("\n+++") {
        Some(end) => {
            let front = toml::from_str(&rest[..end]).unwrap_or_default();
            let body = rest[end + 4..].trim_start_matches(['\r', '\n']);
            (front, body)
        }
        None => (Front::default(), text),
    }
}

/// A heading's anchor: lower case, words joined with `-`.
pub fn slug(text: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in text.chars() {
        if c.is_alphanumeric() {
            if dash && !out.is_empty() {
                out.push('-');
            }
            dash = false;
            out.extend(c.to_lowercase());
        } else {
            dash = true;
        }
    }
    if out.is_empty() {
        "section".into()
    } else {
        out
    }
}

fn render(body: &str) -> (String, Vec<Heading>, String) {
    let opts = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_HEADING_ATTRIBUTES
        | Options::ENABLE_SMART_PUNCTUATION;
    let events: Vec<Event> = Parser::new_ext(body, opts).collect();
    let mut out: Vec<Event> = Vec::with_capacity(events.len());
    let mut headings = Vec::new();
    let mut used: HashMap<String, usize> = HashMap::new();
    let mut plain = String::new();
    let mut i = 0;
    while i < events.len() {
        match &events[i] {
            Event::Start(Tag::Heading {
                level,
                id,
                classes,
                attrs,
            }) => {
                // The heading's text, for its anchor and the page's contents.
                let mut text = String::new();
                let mut j = i + 1;
                while j < events.len() && !matches!(events[j], Event::End(TagEnd::Heading(_))) {
                    if let Event::Text(t) | Event::Code(t) = &events[j] {
                        text.push_str(t);
                    }
                    j += 1;
                }
                let base = id.as_ref().map_or_else(|| slug(&text), |s| s.to_string());
                let n = used.entry(base.clone()).or_insert(0);
                *n += 1;
                let anchor = if *n == 1 { base } else { format!("{base}-{n}") };
                let lvl = match level {
                    HeadingLevel::H1 => 1,
                    HeadingLevel::H2 => 2,
                    HeadingLevel::H3 => 3,
                    _ => 4,
                };
                headings.push(Heading {
                    level: lvl,
                    id: anchor.clone(),
                    text: text.clone(),
                });
                let _ = writeln!(plain, "{text}");
                out.push(Event::Start(Tag::Heading {
                    level: *level,
                    id: Some(CowStr::from(anchor)),
                    classes: classes.clone(),
                    attrs: attrs.clone(),
                }));
            }
            Event::Text(t) | Event::Code(t) => {
                plain.push_str(t);
                plain.push(' ');
                out.push(events[i].clone());
            }
            // Pages are ours, but raw HTML in them is shown as text: one less way in.
            Event::Html(h) | Event::InlineHtml(h) => out.push(Event::Text(h.clone())),
            e => out.push(e.clone()),
        }
        i += 1;
    }
    let mut html = String::new();
    pulldown_cmark::html::push_html(&mut html, out.into_iter());
    (html, headings, plain)
}

impl Docs {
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

    /// The pages before and after `path` in the sidebar.
    pub fn neighbours(&self, path: &str) -> (Option<&Page>, Option<&Page>) {
        let all: Vec<&Page> = self.ordered().collect();
        match all.iter().position(|p| p.path == path) {
            Some(i) => (i.checked_sub(1).map(|j| all[j]), all.get(i + 1).copied()),
            None => (None, None),
        }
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
            "# Floor\n\n> InLights' platform: product backends in Rust (the `floor` crate), devices and MQTT, files, messages, sign-in, deploys. These are its public docs; every page is also Markdown at its URL plus `.md`.\n\n",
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

    /// What the search box reads: per page its title, section, headings and text.
    pub fn search_json(&self) -> String {
        let items: Vec<serde_json::Value> = self
            .ordered()
            .map(|p| {
                serde_json::json!({
                    "path": p.path,
                    "title": p.title,
                    "section": p.section,
                    "description": p.description,
                    "headings": p.headings.iter().filter(|h| h.level <= 3).map(|h| serde_json::json!({"id": h.id, "text": h.text})).collect::<Vec<_>>(),
                    "text": p.text.split_whitespace().collect::<Vec<_>>().join(" "),
                })
            })
            .collect();
        serde_json::to_string(&items).unwrap_or_else(|_| "[]".into())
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
                    Some(h) => format!("/docs/{}#{}", p.path, h.id),
                    None => format!("/docs/{}", p.path),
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
        let (f, body) =
            split_front("+++\ntitle = \"Hello\"\ndescription = \"D\"\n+++\n\n## 1. Make it\ntext");
        assert_eq!((f.title.as_str(), f.description.as_str()), ("Hello", "D"));
        assert!(body.starts_with("## 1. Make it"));
        let (html, headings, _) = render(
            "## 1. Make the crate\n\n## Make the crate\n\n## Make the crate\n\n<script>x</script>\n",
        );
        assert_eq!(headings[0].id, "1-make-the-crate");
        assert_eq!(headings[2].id, "make-the-crate-2");
        assert!(html.contains("id=\"1-make-the-crate\""));
        assert!(
            !html.contains("<script>"),
            "raw HTML is shown as text: {html}"
        );
        assert_eq!(slug("`cx.notify`"), "cx-notify");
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
