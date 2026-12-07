//! The pages, as Floor's site publishes them for agents (`/docs/pages.json`, written by
//! `site/app/scripts/agent-docs.mjs`): fetched from [`crate::FLOOR_DOCS`] when floord starts and
//! again every hour, and indexed for the MCP tools' docs search. floord holds no docs itself.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use serde::{Deserialize, Serialize};

/// `/docs/pages.json`: the sidebar's sections and every page's Markdown body.
#[derive(Deserialize)]
struct Index {
    sections: Vec<Section>,
    pages: Vec<IndexPage>,
}

#[derive(Deserialize)]
struct IndexPage {
    path: String,
    title: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    section: String,
    body: String,
}

#[derive(Deserialize)]
pub struct Section {
    /// The section's pages in order (its title is on each page).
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
    /// The Markdown after the title and description.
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

static DOCS: RwLock<Option<Arc<Docs>>> = RwLock::new(None);

/// The pages last fetched from Floor's site; none until the first fetch works.
fn current() -> Option<Arc<Docs>> {
    DOCS.read().ok().and_then(|d| d.clone())
}

fn set(docs: Docs) {
    if let Ok(mut d) = DOCS.write() {
        *d = Some(Arc::new(docs));
    }
}

/// Fetches the pages from Floor's site now and every hour after (every five minutes while it
/// fails), so docs search answers without asking the site each time. Call it once, inside
/// floord's runtime.
pub fn refresh_in_background() {
    tokio::spawn(async {
        let url = format!("{}/pages.json", crate::FLOOR_DOCS);
        let Ok(http) = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .user_agent(concat!("floord/", env!("CARGO_PKG_VERSION")))
            .build()
        else {
            return;
        };
        loop {
            let fetched = async {
                let res = http.get(&url).send().await?.error_for_status()?;
                res.json::<Index>().await
            }
            .await;
            let wait = match fetched {
                Ok(index) => {
                    let docs = Docs::from_index(index);
                    tracing::debug!(pages = docs.pages.len(), "fetched Floor's docs");
                    set(docs);
                    Duration::from_secs(3600)
                }
                Err(e) => {
                    tracing::warn!(%url, error = %e, "couldn't fetch Floor's docs; docs search waits for them");
                    Duration::from_secs(300)
                }
            };
            tokio::time::sleep(wait).await;
        }
    });
}

/// A page as Markdown, by its path from search (`index` for the home page). None while the
/// docs haven't been fetched, or for a page there isn't.
pub fn page_markdown(path: &str) -> Option<String> {
    current()?.markdown(path.trim_start_matches("/docs/").trim_end_matches(".md"))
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
    fn from_index(index: Index) -> Self {
        let pages = index
            .pages
            .into_iter()
            .map(|p| {
                let (headings, text) = outline(&p.body);
                let page = Page {
                    path: p.path.clone(),
                    title: p.title,
                    description: p.description,
                    section: p.section,
                    body: p.body,
                    headings,
                    text,
                };
                (p.path, page)
            })
            .collect();
        Self {
            sections: index.sections,
            pages,
        }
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

    /// A page as Markdown, as the site serves it at `/docs/<path>.md`: its title as `#`, its
    /// description, then its body.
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
    let Some(docs) = current() else {
        return vec![];
    };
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

    fn fixture() -> Docs {
        let index = serde_json::json!({
            "sections": [{"title": "Start", "pages": ["start/install"]}],
            "pages": [
                {"path": "index", "title": "Floor", "description": "What it is", "body": "Intro."},
                {
                    "path": "start/install",
                    "title": "Install",
                    "description": "Get the CLI",
                    "section": "Start",
                    "body": "## Get the gate\n\nThe gate opens when a known plate arrives."
                }
            ]
        });
        Docs::from_index(serde_json::from_value(index).unwrap())
    }

    #[test]
    fn anchors_as_fumadocs_makes_them() {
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
    fn search_and_read_the_fetched_pages() {
        assert!(
            search("plate", 5).is_empty(),
            "nothing before the first fetch"
        );
        set(fixture());
        let hits = search("known plate", 5);
        assert_eq!(hits[0].path, "start/install");
        assert_eq!(hits[0].url, format!("{}/start/install", crate::FLOOR_DOCS));
        assert!(hits[0].snippet.contains("known plate"));
        // A word in a heading points at it.
        let hits = search("gate", 5);
        assert_eq!(
            hits[0].url,
            format!("{}/start/install#get-the-gate", crate::FLOOR_DOCS)
        );
        assert_eq!(
            page_markdown("/docs/start/install.md").unwrap(),
            "# Install\n\n> Get the CLI\n\n## Get the gate\n\nThe gate opens when a known plate arrives.\n"
        );
        assert!(page_markdown("nope").is_none());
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
