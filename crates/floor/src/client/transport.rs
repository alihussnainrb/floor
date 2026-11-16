use std::time::Duration;

use reqwest::{Method, RequestBuilder, Response, StatusCode, header};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::client::auth::{ServiceToken, TokenSource};
use crate::client::error::{Error, Result, from_response};
use crate::client::project::Project;

/// A connection to one floord. Cheap to clone; share one per process.
#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    url: String,
    token: Option<TokenSource>,
}

impl Client {
    /// `url` is where floord answers, e.g. `https://floor.inlights.ai`.
    pub fn new(url: &str) -> Result<Self> {
        Self::with_user_agent(url, concat!("floor-client/", env!("CARGO_PKG_VERSION")))
    }

    pub fn with_user_agent(url: &str, user_agent: &str) -> Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent(user_agent)
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(60))
            .build()
            .map_err(|e| Error::Invalid(format!("building the HTTP client: {e}")))?;
        Ok(Self {
            http,
            url: url.trim_end_matches('/').to_owned(),
            token: None,
        })
    }

    /// Use a fixed bearer token.
    pub fn with_token(mut self, token: impl Into<String>) -> Self {
        self.token = Some(TokenSource::Static(token.into()));
        self
    }

    /// Sign in as a product's service client, renewing the token as needed.
    pub fn with_service_token(mut self, t: ServiceToken) -> Self {
        self.token = Some(TokenSource::Service(t));
        self
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn has_token(&self) -> bool {
        self.token.is_some()
    }

    /// One project's (product's) APIs.
    pub fn project(&self, slug: &str) -> Project {
        Project::new(self.clone(), slug)
    }

    /// A request to a path on floord (`/v1/…`), with the bearer token. Finish it with
    /// [`send`](Self::send) or one of the typed helpers.
    pub async fn request(&self, method: Method, path: &str) -> Result<RequestBuilder> {
        let req = self.http.request(method, format!("{}{path}", self.url));
        Ok(match &self.token {
            Some(t) => req.bearer_auth(t.get(&self.http).await?),
            None => req,
        })
    }

    /// Send, turning an error answer into [`Error::Api`].
    pub async fn send(&self, req: RequestBuilder) -> Result<Response> {
        let res = req.send().await.map_err(|source| Error::Unreachable {
            url: self.url.clone(),
            source,
        })?;
        if res.status().is_success() {
            Ok(res)
        } else {
            Err(from_response(res).await)
        }
    }

    pub async fn json<T: DeserializeOwned>(&self, req: RequestBuilder) -> Result<T> {
        let res = self.send(req).await?;
        let bytes = res.bytes().await.map_err(|source| Error::Unreachable {
            url: self.url.clone(),
            source,
        })?;
        serde_json::from_slice(&bytes).map_err(|e| Error::Decode(e.to_string()))
    }

    pub async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        self.json(self.request(Method::GET, path).await?).await
    }

    /// The answer, or `None` for a 404.
    pub async fn get_opt<T: DeserializeOwned>(&self, path: &str) -> Result<Option<T>> {
        match self.get(path).await {
            Ok(v) => Ok(Some(v)),
            Err(e) if e.is_not_found() => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Any method with a JSON body and a JSON answer.
    pub async fn call<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: &B,
    ) -> Result<T> {
        self.json(self.request(method, path).await?.json(body))
            .await
    }

    /// POST without a body, JSON answer.
    pub async fn post_empty<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        self.json(self.request(Method::POST, path).await?).await
    }

    /// A request whose answer has no body (204).
    pub async fn no_content<B: Serialize + ?Sized>(
        &self,
        method: Method,
        path: &str,
        body: Option<&B>,
    ) -> Result<()> {
        let req = self.request(method, path).await?;
        let req = match body {
            Some(b) => req.json(b),
            None => req,
        };
        self.send(req).await?;
        Ok(())
    }

    /// A long-lived GET (server-sent events): no overall timeout.
    pub async fn stream(&self, path: &str) -> Result<Response> {
        let req = self
            .request(Method::GET, path)
            .await?
            .header(header::ACCEPT, "text/event-stream")
            .timeout(Duration::from_secs(365 * 24 * 3600));
        self.send(req).await
    }

    /// Raw bytes in and out, with the answer's content type (and its headers).
    pub async fn bytes(
        &self,
        method: Method,
        path: &str,
        body: Option<(Vec<u8>, &str)>,
    ) -> Result<(Vec<u8>, Option<String>, header::HeaderMap)> {
        let req = self.request(method, path).await?;
        let req = match body {
            // Uploads (a site, an app's image) can take minutes: as long as floord allows.
            Some((b, ct)) => req
                .header(header::CONTENT_TYPE, ct)
                .timeout(Duration::from_secs(900))
                .body(b),
            None => req,
        };
        let res = self.send(req).await?;
        let headers = res.headers().clone();
        let ct = headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let b = res.bytes().await.map_err(|source| Error::Unreachable {
            url: self.url.clone(),
            source,
        })?;
        Ok((b.to_vec(), ct, headers))
    }

    /// `(liveness, readiness)`. Readiness can be 503 with a body, so that's not an error here.
    pub async fn health(&self) -> Result<(crate::api::Health, crate::api::Health)> {
        let live = self.get("/healthz").await?;
        let res = self
            .http
            .get(format!("{}/readyz", self.url))
            .send()
            .await
            .map_err(|source| Error::Unreachable {
                url: self.url.clone(),
                source,
            })?;
        if res.status() != StatusCode::OK && res.status() != StatusCode::SERVICE_UNAVAILABLE {
            return Err(from_response(res).await);
        }
        let ready = res.json().await.map_err(|e| Error::Decode(e.to_string()))?;
        Ok((live, ready))
    }

    /// The underlying HTTP client (presigned uploads, anything not covered here).
    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }
}

/// Encode one path segment. `.` and `..` (also as `%2e`) can't be names: URL handling resolves
/// them, so they become a name Floor refuses instead of reaching another route.
pub(crate) fn seg(s: &str) -> String {
    if is_dot_segment(s) {
        return "%00invalid".to_owned();
    }
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// A KV or blob key: each `/`-separated part encoded, the slashes kept. `.` and `..` parts are
/// refused: URL handling would resolve them, so `x/../../messages` would reach another route.
fn is_dot_segment(p: &str) -> bool {
    let d = p.to_ascii_lowercase().replace("%2e", ".");
    d == "." || d == ".."
}

pub(crate) fn key_path(key: &str) -> Result<String> {
    if key.split('/').any(is_dot_segment) {
        return Err(Error::Invalid(format!(
            "{key:?}: keys can't have . or .. segments"
        )));
    }
    Ok(key.split('/').map(seg).collect::<Vec<_>>().join("/"))
}

/// `?a=1&b=2` from the pairs that are set.
pub(crate) fn query(pairs: &[(&str, Option<String>)]) -> String {
    let parts: Vec<String> = pairs
        .iter()
        .filter_map(|(k, v)| v.as_ref().map(|v| format!("{k}={}", seg(v))))
        .collect();
    if parts.is_empty() {
        String::new()
    } else {
        format!("?{}", parts.join("&"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dot_segments_never_reach_another_route() {
        assert_eq!(seg("a b/c"), "a%20b%2Fc");
        assert_eq!(seg("v1.2"), "v1.2");
        for s in [".", "..", "%2e", "%2E%2e"] {
            assert!(!matches!(seg(s).as_str(), "." | ".."), "{s}");
            assert!(seg(s).starts_with('%'), "{s}");
        }
        assert_eq!(key_path("logs/2026/a.txt").unwrap(), "logs/2026/a.txt");
        assert!(key_path("x/../../messages").is_err());
        assert!(key_path("x/%2e%2e/y").is_err());
    }
}
