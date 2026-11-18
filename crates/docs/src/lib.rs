//! Floor's public docs, at `/docs` on floord's own hostname (no sign-in).
//!
//! The pages are Markdown under `site/docs/` (built into floord), each with a TOML front matter
//! (`title`, `description`) and placed in the sidebar by `site/docs/nav.toml`. One text serves
//! every reader:
//!
//! - `GET /docs`, `/docs/<path>`: the page, for people;
//! - `GET /docs/<path>.md` (and `/docs/index.md`): the same page as Markdown;
//! - `GET /docs/llms.txt`: every page, title and description, for agents;
//! - `GET /docs/llms-full.txt`: all of it in one Markdown file;
//! - `GET /docs/search.json`: the index the search box reads;
//! - [`search`] and [`page_markdown`], for floord's MCP server (`search_docs`, `read_doc`).

mod html;
mod pages;

use axum::Router;
use axum::extract::Path;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;

pub use pages::{Hit, search};

/// The docs' routes, merged at the root of floord's router.
pub fn router<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route("/docs", get(home))
        .route("/docs/", get(|| async { Redirect::permanent("/docs") }))
        .route("/docs/{*path}", get(page))
}

/// The docs' pages may run only their own script and load only their own styles and fonts, and
/// can't be framed.
const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self'; font-src 'self'; \
    img-src 'self' data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; \
    form-action 'none'";

fn respond(content_type: &'static str, body: impl Into<String>, cache: &'static str) -> Response {
    let mut res = (StatusCode::OK, body.into()).into_response();
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    if content_type.starts_with("text/html") {
        h.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(CSP),
        );
        h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
        // Fetch a docs page before its link is clicked (html::SPECULATION).
        h.insert(
            "speculation-rules",
            HeaderValue::from_static("\"/docs/assets/speculation.json\""),
        );
    }
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    // Agents find the Markdown and the index from any page.
    h.insert(
        header::LINK,
        HeaderValue::from_static("</docs/llms.txt>; rel=\"alternate\"; type=\"text/plain\""),
    );
    res
}

const PAGE_CACHE: &str = "public, max-age=300";

async fn home() -> Response {
    respond(
        "text/html; charset=utf-8",
        html::home(pages::docs()),
        PAGE_CACHE,
    )
}

async fn page(Path(path): Path<String>) -> Response {
    let docs = pages::docs();
    match path.as_str() {
        "llms.txt" => return respond("text/plain; charset=utf-8", docs.llms_txt(), PAGE_CACHE),
        "llms-full.txt" => {
            return respond("text/plain; charset=utf-8", docs.llms_full(), PAGE_CACHE);
        }
        "search.json" => return respond("application/json", docs.search_json(), PAGE_CACHE),
        "assets/docs.css" => {
            return respond(
                "text/css; charset=utf-8",
                html::CSS,
                "public, max-age=31536000, immutable",
            );
        }
        "assets/speculation.json" => {
            return respond(
                "application/speculationrules+json",
                html::SPECULATION,
                "public, max-age=3600",
            );
        }
        "assets/docs.js" => {
            return respond(
                "text/javascript; charset=utf-8",
                html::JS,
                "public, max-age=31536000, immutable",
            );
        }
        _ => {}
    }
    if let Some(name) = path.strip_prefix("assets/fonts/")
        && let Some((_, bytes)) = html::FONTS.iter().find(|(n, _)| *n == name)
    {
        let mut res = (StatusCode::OK, *bytes).into_response();
        let h = res.headers_mut();
        h.insert(header::CONTENT_TYPE, HeaderValue::from_static("font/woff2"));
        h.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("public, max-age=31536000, immutable"),
        );
        return res;
    }
    let trimmed = path.trim_end_matches('/');
    if let Some(md) = trimmed.strip_suffix(".md") {
        return match docs.markdown(md) {
            Some(text) => respond("text/markdown; charset=utf-8", text, PAGE_CACHE),
            None => not_found(),
        };
    }
    match docs.get(trimmed) {
        Some(p) => respond("text/html; charset=utf-8", html::page(docs, p), PAGE_CACHE),
        None => not_found(),
    }
}

fn not_found() -> Response {
    let mut res = respond(
        "text/html; charset=utf-8",
        html::not_found(pages::docs()),
        "no-store",
    );
    *res.status_mut() = StatusCode::NOT_FOUND;
    res
}

/// A page as Markdown, with its title as a heading: `start/first-backend`, or `index`.
pub fn page_markdown(path: &str) -> Option<String> {
    pages::docs().markdown(path.trim_start_matches("/docs/").trim_end_matches(".md"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    async fn get(path: &str) -> (StatusCode, String, String) {
        let app: Router = router();
        let res = app
            .oneshot(axum::http::Request::get(path).body(Body::empty()).unwrap())
            .await
            .unwrap();
        let status = res.status();
        let ct = res
            .headers()
            .get(header::CONTENT_TYPE)
            .map(|v| v.to_str().unwrap().to_owned())
            .unwrap_or_default();
        let body = res.into_body().collect().await.unwrap().to_bytes();
        (status, ct, String::from_utf8_lossy(&body).into_owned())
    }

    #[tokio::test]
    async fn every_page_in_the_sidebar_serves_as_html_and_markdown() {
        let docs = pages::docs();
        assert!(!docs.sections.is_empty());
        for s in &docs.sections {
            for p in &s.pages {
                let (status, ct, body) = get(&format!("/docs/{p}")).await;
                assert_eq!(status, StatusCode::OK, "/docs/{p}");
                assert!(ct.starts_with("text/html"));
                let title = &docs.get(p).unwrap().title;
                assert!(
                    body.contains(&html::escape(title)),
                    "/docs/{p} shows its title"
                );
                let (status, ct, md) = get(&format!("/docs/{p}.md")).await;
                assert_eq!(status, StatusCode::OK);
                assert!(ct.starts_with("text/markdown"));
                assert!(md.starts_with(&format!("# {title}")));
            }
        }
        let (status, _, home) = get("/docs").await;
        assert_eq!(status, StatusCode::OK);
        assert!(home.contains("llms.txt"));
        assert_eq!(get("/docs/no/such/page").await.0, StatusCode::NOT_FOUND);
        assert_eq!(get("/docs/no-such.md").await.0, StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn pages_load_only_from_floor_and_fetch_ahead() {
        // Fonts come from floord, never another host a page would wait on.
        let (_, _, home) = get("/docs").await;
        assert!(!home.contains("googleapis") && !home.contains("gstatic"));
        for (name, bytes) in html::FONTS {
            let (status, ct, _) = get(&format!("/docs/assets/fonts/{name}")).await;
            assert_eq!(status, StatusCode::OK, "{name}");
            assert_eq!(ct, "font/woff2");
            assert!(bytes.starts_with(b"wOF2"), "{name} is a woff2 file");
            assert!(html::CSS.contains(&format!("/docs/assets/fonts/{name}")));
        }
        assert_eq!(
            get("/docs/assets/fonts/nope.woff2").await.0,
            StatusCode::NOT_FOUND
        );
        // Pages name their speculation rules, which are valid JSON.
        let app: Router = router();
        let res = app
            .oneshot(
                axum::http::Request::get("/docs")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            res.headers()["speculation-rules"],
            "\"/docs/assets/speculation.json\""
        );
        let (status, ct, rules) = get("/docs/assets/speculation.json").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(ct, "application/speculationrules+json");
        let rules: serde_json::Value = serde_json::from_str(&rules).unwrap();
        assert!(rules["prefetch"].is_array() && rules["prerender"].is_array());
    }

    #[tokio::test]
    async fn agents_get_an_index_and_everything() {
        let (status, ct, llms) = get("/docs/llms.txt").await;
        assert_eq!(status, StatusCode::OK);
        assert!(ct.starts_with("text/plain"));
        assert!(llms.starts_with("# Floor"));
        let docs = pages::docs();
        for s in &docs.sections {
            assert!(llms.contains(&format!("## {}", s.title)));
            for p in &s.pages {
                assert!(llms.contains(&format!("/docs/{p}.md")), "{p} in llms.txt");
            }
        }
        let (_, _, full) = get("/docs/llms-full.txt").await;
        assert!(full.len() > llms.len());
        let (_, ct, idx) = get("/docs/search.json").await;
        assert_eq!(ct, "application/json");
        let v: serde_json::Value = serde_json::from_str(&idx).unwrap();
        assert!(v.as_array().unwrap().len() > 3);
    }

    #[test]
    fn links_between_pages_reach_a_page_and_its_heading() {
        let docs = pages::docs();
        let specials = ["llms.txt", "llms-full.txt", "search.json"];
        let mut broken = Vec::new();
        for p in docs.home().into_iter().chain(docs.ordered()) {
            for part in p.html.split("href=\"").skip(1) {
                let href = &part[..part.find('"').unwrap_or(0)];
                let (target, anchor) = match href.split_once('#') {
                    Some((t, a)) => (t, Some(a)),
                    None => (href, None),
                };
                let path = if target.is_empty() {
                    p.path.as_str()
                } else if let Some(t) = target.strip_prefix("/docs/") {
                    t.trim_end_matches('/').trim_end_matches(".md")
                } else if target == "/docs" {
                    "index"
                } else {
                    continue;
                };
                if specials.contains(&path) {
                    continue;
                }
                match docs.get(path) {
                    None => broken.push(format!("{}: {href}", p.path)),
                    Some(t) => {
                        if let Some(a) = anchor
                            && !t.headings.iter().any(|h| h.id == a)
                        {
                            broken.push(format!("{}: {href} (no such heading)", p.path));
                        }
                    }
                }
            }
        }
        assert!(broken.is_empty(), "broken links:\n{}", broken.join("\n"));
    }

    #[test]
    fn search_finds_by_title_and_text() {
        let docs = pages::docs();
        let first = &docs.sections[0].pages[0];
        let title = docs.get(first).unwrap().title.clone();
        let hits = search(&title, 5);
        assert_eq!(hits.first().map(|h| h.path.as_str()), Some(first.as_str()));
        assert!(search("zzzz-nothing-matches-this", 5).is_empty());
    }
}
