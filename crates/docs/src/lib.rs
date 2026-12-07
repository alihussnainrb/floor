//! Floor's public site on floord's own hostname (no sign-in): the docs at `/docs`, and the
//! landing page at `/` for anyone not signed in to the console ([`landing`]).
//!
//! The pages are Markdown (and MDX) under `site/docs/`, built into floord, each with a YAML front
//! matter (`title`, `description`); `site/docs/meta.json` orders them into sections. People read
//! them on the Fumadocs site (`site/app`), built to static files that floord serves from
//! `server.docs_dir`; agents read the same text as Markdown:
//!
//! - `GET /docs`, `/docs/<path>`: the page, from the built site;
//! - `GET /docs/<path>.md` (and `/docs/index.md`): the same page as Markdown;
//! - `GET /docs/llms.txt`: every page, title and description, for agents;
//! - `GET /docs/llms-full.txt`: all of it in one Markdown file;
//! - [`search`] and [`page_markdown`], for floord's MCP server (`search_docs`, `read_doc`).

mod pages;

use std::path::{Path as FsPath, PathBuf};
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::{Path, Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;
use tower::{ServiceBuilder, ServiceExt};
use tower_http::compression::CompressionLayer;
use tower_http::services::ServeFile;

pub use pages::{Hit, search};

/// Where the built Fumadocs site is (`site/app/out`), if floord has one.
#[derive(Clone)]
struct Site(Option<Arc<PathBuf>>);

/// The docs' routes, merged at the root of floord's router. `site` is the built Fumadocs site;
/// without it the Markdown, llms.txt and search still answer and pages say how to build it.
pub fn router<S: Clone + Send + Sync + 'static>(site: Option<PathBuf>) -> Router<S> {
    Router::new()
        .route("/docs", get(home))
        // The home page's data for Next's client-side navigation, beside it rather than under it.
        .route("/docs.txt", get(home_data))
        .route("/docs/", get(|| async { Redirect::permanent("/docs") }))
        .route("/docs/{*path}", get(page))
        .with_state(Site(site.map(Arc::new)))
        // Pages, scripts and the search index (megabytes of JSON) shrink several times over.
        .layer(CompressionLayer::new())
}

/// The site is static and ours, but Next puts its data in inline scripts and styles. Nothing
/// else may run, load from another host, or frame a page.
const CSP: &str = "default-src 'self'; script-src 'self' 'unsafe-inline'; \
    style-src 'self' 'unsafe-inline'; font-src 'self'; img-src 'self' data:; \
    connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'";

/// Pages are checked on every visit (cheap: the files carry Last-Modified), so a deploy's new
/// pages, and the hashed assets they name, are seen at once.
const PAGE_CACHE: &str = "no-cache";
const ASSET_CACHE: &str = "public, max-age=31536000, immutable";

fn headers(res: &mut Response, cache: &'static str) {
    let html = res
        .headers()
        .get(header::CONTENT_TYPE)
        .is_some_and(|v| v.as_bytes().starts_with(b"text/html"));
    let h = res.headers_mut();
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    if html {
        h.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(CSP),
        );
        h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
        // Agents find the Markdown and the index from any page.
        h.insert(
            header::LINK,
            HeaderValue::from_static("</docs/llms.txt>; rel=\"alternate\"; type=\"text/plain\""),
        );
    }
}

fn text(content_type: &'static str, body: String) -> Response {
    let mut res = (StatusCode::OK, body).into_response();
    res.headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    headers(&mut res, PAGE_CACHE);
    res
}

async fn home(State(site): State<Site>, req: Request) -> Response {
    serve_page(&site, "", req).await
}

async fn home_data(State(site): State<Site>, req: Request) -> Response {
    let Some(root) = &site.0 else {
        return not_built();
    };
    let file = root.join("docs.txt");
    if !file.is_file() {
        return not_found(&site, req).await;
    }
    send(&file, PAGE_CACHE, StatusCode::OK, req).await
}

async fn page(State(site): State<Site>, Path(path): Path<String>, req: Request) -> Response {
    let docs = pages::docs();
    match path.as_str() {
        "llms.txt" => return text("text/plain; charset=utf-8", docs.llms_txt()),
        "llms-full.txt" => return text("text/plain; charset=utf-8", docs.llms_full()),
        _ => {}
    }
    let trimmed = path.trim_end_matches('/');
    if let Some(md) = trimmed.strip_suffix(".md") {
        return match docs.markdown(md) {
            Some(body) => text("text/markdown; charset=utf-8", body),
            None => not_found(&site, req).await,
        };
    }
    serve_page(&site, trimmed, req).await
}

/// `path` under `/docs` (`""` for `/docs` itself) as a file of the built site: Next's assets
/// (`_next/…`, asked for under `/docs` by its asset prefix), a file the export wrote under
/// `docs/` (the search index, a page's data), or a page's `.html`.
fn resolve(root: &FsPath, path: &str) -> Option<(PathBuf, &'static str)> {
    if path.is_empty() {
        return Some((root.join("docs.html"), PAGE_CACHE)).filter(|(p, _)| p.is_file());
    }
    let safe = path
        .split('/')
        .all(|s| !s.is_empty() && s != "." && s != ".." && !s.contains('\\'));
    if !safe {
        return None;
    }
    if path.starts_with("_next/") {
        let file = root.join(path);
        let cache = if path.starts_with("_next/static/") {
            ASSET_CACHE
        } else {
            PAGE_CACHE
        };
        return file.is_file().then_some((file, cache));
    }
    let file = root.join("docs").join(path);
    if file.is_file() {
        return Some((file, PAGE_CACHE));
    }
    let html = root.join("docs").join(format!("{path}.html"));
    html.is_file().then_some((html, PAGE_CACHE))
}

async fn serve_page(site: &Site, path: &str, req: Request) -> Response {
    let Some(root) = &site.0 else {
        return not_built();
    };
    match resolve(root, path) {
        Some((file, cache)) => send(&file, cache, StatusCode::OK, req).await,
        None => not_found(site, req).await,
    }
}

/// The cookie the console sets while someone is signed in to it (`console/src/lib/auth.tsx`).
/// It's a hint, not a credential: all it decides is whether `/` shows the landing page or the
/// console, which still asks for its own token.
pub const CONSOLE_HINT: &str = "floor_console";

fn signed_in(headers: &HeaderMap) -> bool {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .any(|c| c.trim().strip_prefix(CONSOLE_HINT) == Some("=1"))
}

/// What `/` shows people who aren't signed in to the console (`server.landing`).
#[derive(Clone, Debug)]
pub enum Landing {
    /// The built site's `index.html`, Floor's own landing page, as Floor's hosted service shows
    /// it; the console while the site isn't built. `server.landing = "site"`.
    Site(Option<Arc<PathBuf>>),
    /// The console, signed in or not; it sends visitors to its sign-in page. What a self-hosted
    /// Floor does: `"console"`, the default.
    Console,
    /// A redirect to a landing page on another site. `"https://…"`.
    Elsewhere(HeaderValue),
}

impl Landing {
    /// Reads `server.landing`: `site`, `console`, or the `http(s)://` URL of a landing page.
    pub fn from_setting(setting: &str, docs_dir: Option<PathBuf>) -> Result<Self, String> {
        match setting.trim() {
            "site" => Ok(Self::Site(docs_dir.map(Arc::new))),
            "console" => Ok(Self::Console),
            url if url.starts_with("https://") || url.starts_with("http://") => {
                let host = url.split("://").nth(1).unwrap_or("");
                if host.is_empty() || host.starts_with('/') || url.chars().any(char::is_whitespace)
                {
                    return Err(format!("{url:?} isn't a URL like https://example.com"));
                }
                HeaderValue::from_str(url)
                    .map(Self::Elsewhere)
                    .map_err(|_| format!("{url:?} isn't a URL like https://example.com"))
            }
            other => Err(format!(
                "{other:?} isn't one of site, console or a landing page's https:// URL"
            )),
        }
    }
}

/// Middleware for floord's whole router: `GET /` from someone not signed in to the console gets
/// the landing page ([`Landing`]). Everything else goes on, to the console.
pub async fn landing(State(landing): State<Landing>, req: Request, next: Next) -> Response {
    let home = req.uri().path() == "/" && matches!(*req.method(), Method::GET | Method::HEAD);
    if !home {
        return next.run(req).await;
    }
    let signed_out = !signed_in(req.headers());
    let mut res = match landing {
        Landing::Console => return next.run(req).await,
        Landing::Site(site) => {
            let page = site
                .map(|root| root.join("index.html"))
                .filter(|p| p.is_file());
            let Some(page) = page else {
                return next.run(req).await;
            };
            if signed_out {
                send(&page, PAGE_CACHE, StatusCode::OK, req).await
            } else {
                next.run(req).await
            }
        }
        Landing::Elsewhere(url) if signed_out => {
            (StatusCode::FOUND, [(header::LOCATION, url)]).into_response()
        }
        Landing::Elsewhere(_) => next.run(req).await,
    };
    // One URL, two answers: browsers keep each by the cookie and check it on every visit, so a
    // console page kept from before doesn't stand in for the landing page, or the other way.
    let h = res.headers_mut();
    h.insert(header::VARY, HeaderValue::from_static("Cookie"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(PAGE_CACHE));
    res
}

async fn send(file: &FsPath, cache: &'static str, status: StatusCode, req: Request) -> Response {
    let files = ServiceBuilder::new()
        .layer(CompressionLayer::new())
        .service(ServeFile::new(file));
    match files.oneshot(req).await {
        Ok(res) => {
            let mut res = res.map(Body::new);
            if res.status().is_success() && status != StatusCode::OK {
                *res.status_mut() = status;
            }
            headers(&mut res, cache);
            res
        }
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn not_found(site: &Site, req: Request) -> Response {
    if let Some(root) = &site.0 {
        let page = root.join("404.html");
        if page.is_file() {
            return send(&page, "no-store", StatusCode::NOT_FOUND, req).await;
        }
    }
    let mut res = (StatusCode::NOT_FOUND, "No such docs page.\n").into_response();
    headers(&mut res, "no-store");
    res
}

fn not_built() -> Response {
    let mut res = (
        StatusCode::NOT_FOUND,
        "Floor's docs site isn't built here: run `bun install && bun run build` in site/app and set \
         server.docs_dir to site/app/out. The Markdown answers already: /docs/llms.txt.\n",
    )
        .into_response();
    headers(&mut res, "no-store");
    res
}

/// A page as Markdown, with its title as a heading: `start/first-backend`, or `index`.
pub fn page_markdown(path: &str) -> Option<String> {
    pages::docs().markdown(path.trim_start_matches("/docs/").trim_end_matches(".md"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use http_body_util::BodyExt;

    async fn get_from(site: Option<PathBuf>, path: &str) -> (StatusCode, Response) {
        let app: Router = router(site);
        let res = app
            .oneshot(axum::http::Request::get(path).body(Body::empty()).unwrap())
            .await
            .unwrap();
        (res.status(), res)
    }

    async fn body(res: Response) -> String {
        let b = res.into_body().collect().await.unwrap().to_bytes();
        String::from_utf8_lossy(&b).into_owned()
    }

    fn ct(res: &Response) -> String {
        res.headers()
            .get(header::CONTENT_TYPE)
            .map(|v| v.to_str().unwrap().to_owned())
            .unwrap_or_default()
    }

    /// A built site in miniature: what `next build` writes to `out/`.
    fn fake_site() -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "floor-docs-site-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let files = [
            ("docs.html", "<!doctype html><title>home</title>"),
            ("index.html", "<!doctype html><title>landing</title>"),
            ("docs.txt", "home payload"),
            ("docs/start/install/__next.docs.txt", "segment"),
            (
                "docs/start/install.html",
                "<!doctype html><title>install</title>",
            ),
            ("docs/start/install.txt", "rsc payload"),
            (
                "docs/search.json",
                "[\"floor\", \"floor\", \"floor\", \"floor\", \"floor\", \"floor\", \"floor\"]",
            ),
            ("_next/static/chunks/app.js", "console.log(1)"),
            ("404.html", "<!doctype html><title>lost</title>"),
        ];
        for (p, t) in files {
            let f = root.join(p);
            std::fs::create_dir_all(f.parent().unwrap()).unwrap();
            std::fs::write(f, t).unwrap();
        }
        root
    }

    #[tokio::test]
    async fn every_page_in_the_sidebar_serves_as_markdown() {
        let docs = pages::docs();
        assert!(!docs.sections.is_empty());
        for s in &docs.sections {
            for p in &s.pages {
                let (status, res) = get_from(None, &format!("/docs/{p}.md")).await;
                assert_eq!(status, StatusCode::OK, "/docs/{p}.md");
                assert!(ct(&res).starts_with("text/markdown"));
                let title = &docs.get(p).unwrap().title;
                assert!(body(res).await.starts_with(&format!("# {title}")));
            }
        }
        let (status, res) = get_from(None, "/docs/index.md").await;
        assert_eq!(status, StatusCode::OK);
        assert!(!body(res).await.contains("<Card"), "MDX reads as Markdown");
        assert_eq!(
            get_from(None, "/docs/no-such.md").await.0,
            StatusCode::NOT_FOUND
        );
    }

    #[tokio::test]
    async fn signed_out_visitors_get_the_landing_page_at_the_root() {
        let site = Landing::Site(Some(Arc::new(fake_site())));
        let app = || {
            Router::new()
                .route("/", get(|| async { "console" }))
                .route("/projects", get(|| async { "console" }))
                .layer(axum::middleware::from_fn_with_state(site.clone(), landing))
        };
        let visit = |path: &str, cookie: Option<&str>| {
            let mut req = axum::http::Request::get(path);
            if let Some(c) = cookie {
                req = req.header(header::COOKIE, c);
            }
            app().oneshot(req.body(Body::empty()).unwrap())
        };
        let res = visit("/", None).await.unwrap();
        assert_eq!(res.headers()[header::VARY], "Cookie");
        assert!(body(res).await.contains("landing"));
        let res = visit("/", Some("theme=dark; floor_console=1"))
            .await
            .unwrap();
        assert_eq!(body(res).await, "console");
        // Only the root: the console's own pages stay the console's.
        let res = visit("/projects", None).await.unwrap();
        assert_eq!(body(res).await, "console");
        // A hint that isn't "1" doesn't count.
        let res = visit("/", Some("floor_console=0")).await.unwrap();
        assert!(body(res).await.contains("landing"));
        // Without a built site, the console answers.
        let bare = Router::new().route("/", get(|| async { "console" })).layer(
            axum::middleware::from_fn_with_state(Landing::Site(None), landing),
        );
        let res = bare
            .oneshot(axum::http::Request::get("/").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(body(res).await, "console");
    }

    #[tokio::test]
    async fn the_root_can_open_the_console_or_send_visitors_elsewhere() {
        let visit = |to: Landing, cookie: Option<&str>| {
            let app = Router::new()
                .route("/", get(|| async { "console" }))
                .layer(axum::middleware::from_fn_with_state(to, landing));
            let mut req = axum::http::Request::get("/");
            if let Some(c) = cookie {
                req = req.header(header::COOKIE, c);
            }
            app.oneshot(req.body(Body::empty()).unwrap())
        };
        let site = fake_site();
        // "console": the console even for visitors, though a built site is there.
        let console = Landing::from_setting("console", Some(site.clone())).unwrap();
        assert_eq!(body(visit(console, None).await.unwrap()).await, "console");
        // A URL: visitors go there, people signed in stay.
        let away = Landing::from_setting("https://example.com/", Some(site)).unwrap();
        let res = visit(away.clone(), None).await.unwrap();
        assert_eq!(res.status(), StatusCode::FOUND);
        assert_eq!(res.headers()[header::LOCATION], "https://example.com/");
        assert_eq!(res.headers()[header::VARY], "Cookie");
        let res = visit(away, Some("floor_console=1")).await.unwrap();
        assert_eq!(body(res).await, "console");
        // Anything else is refused when the config is read.
        for bad in [
            "",
            "off",
            "https://",
            "ftp://example.com",
            "https://exa mple.com",
        ] {
            assert!(Landing::from_setting(bad, None).is_err(), "{bad:?}");
        }
    }

    #[tokio::test]
    async fn pages_come_from_the_built_site() {
        let site = fake_site();
        let s = Some(site.clone());
        let (status, res) = get_from(s.clone(), "/docs").await;
        assert_eq!(status, StatusCode::OK);
        assert!(ct(&res).starts_with("text/html"));
        let csp = res.headers()[header::CONTENT_SECURITY_POLICY]
            .to_str()
            .unwrap()
            .to_owned();
        assert!(csp.contains("frame-ancestors 'none'") && csp.contains("connect-src 'self'"));
        assert!(body(res).await.contains("home"));

        let (status, res) = get_from(s.clone(), "/docs/start/install").await;
        assert_eq!(status, StatusCode::OK);
        assert!(body(res).await.contains("install"));
        // Next's client fetches a page's data next to it.
        let (status, res) = get_from(s.clone(), "/docs/start/install.txt").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body(res).await, "rsc payload");
        let (status, res) = get_from(s.clone(), "/docs.txt").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body(res).await, "home payload");
        // A page's directory of segment data doesn't stand in for the page.
        let (status, res) = get_from(s.clone(), "/docs/start/install/__next.docs.txt").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body(res).await, "segment");
        let (status, res) = get_from(s.clone(), "/docs/search.json").await;
        assert_eq!(status, StatusCode::OK);
        assert!(ct(&res).starts_with("application/json"));
        // Sent gzipped to browsers that take it.
        let res = router::<()>(s.clone())
            .oneshot(
                axum::http::Request::get("/docs/search.json")
                    .header(header::ACCEPT_ENCODING, "gzip")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.headers()[header::CONTENT_ENCODING], "gzip");
        // Hashed assets are kept for a year.
        let (status, res) = get_from(s.clone(), "/docs/_next/static/chunks/app.js").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(res.headers()[header::CACHE_CONTROL], ASSET_CACHE);
        // The Markdown still comes from floord itself.
        let (status, res) = get_from(s.clone(), "/docs/start/install.md").await;
        assert_eq!(status, StatusCode::OK);
        assert!(ct(&res).starts_with("text/markdown"));

        let (status, res) = get_from(s.clone(), "/docs/no/such/page").await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(body(res).await.contains("lost"));
        for bad in [
            "/docs/../Cargo.toml",
            "/docs/%2e%2e/404.html",
            "/docs/start//install",
        ] {
            assert_eq!(
                get_from(s.clone(), bad).await.0,
                StatusCode::NOT_FOUND,
                "{bad}"
            );
        }
        let _ = std::fs::remove_dir_all(site);
    }

    #[tokio::test]
    async fn without_the_site_pages_say_how_to_build_it() {
        let (status, res) = get_from(None, "/docs/start/install").await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(body(res).await.contains("bun run build"));
    }

    #[tokio::test]
    async fn agents_get_an_index_and_everything() {
        let (status, res) = get_from(None, "/docs/llms.txt").await;
        assert_eq!(status, StatusCode::OK);
        assert!(ct(&res).starts_with("text/plain"));
        let llms = body(res).await;
        assert!(llms.starts_with("# Floor"));
        let docs = pages::docs();
        for s in &docs.sections {
            assert!(llms.contains(&format!("## {}", s.title)));
            for p in &s.pages {
                assert!(llms.contains(&format!("/docs/{p}.md")), "{p} in llms.txt");
            }
        }
        let (_, res) = get_from(None, "/docs/llms-full.txt").await;
        assert!(body(res).await.len() > llms.len());
    }

    #[test]
    fn links_between_pages_reach_a_page_and_its_heading() {
        let docs = pages::docs();
        let specials = ["llms.txt", "llms-full.txt"];
        let mut broken = Vec::new();
        for p in docs.home().into_iter().chain(docs.ordered()) {
            let hrefs = pulldown_cmark::Parser::new(&p.body).filter_map(|e| match e {
                pulldown_cmark::Event::Start(pulldown_cmark::Tag::Link { dest_url, .. }) => {
                    Some(dest_url.to_string())
                }
                _ => None,
            });
            for href in hrefs {
                let href = href.as_str();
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
