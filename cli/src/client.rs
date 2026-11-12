//! Thin typed client for the floord admin API.

use anyhow::{Context, bail};
use floor_api::{CreateProject, ErrorBody, Health, Project, PutSecret, SecretInfo, UpdateProject};
use reqwest::{Method, RequestBuilder, Response, StatusCode};
use serde::Serialize;
use serde::de::DeserializeOwned;

pub struct Client {
    http: reqwest::Client,
    endpoint: String,
    token: Option<String>,
}

impl Client {
    pub fn new(endpoint: &str, token: Option<String>) -> anyhow::Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("floor-cli/", env!("CARGO_PKG_VERSION")))
            .timeout(std::time::Duration::from_secs(30))
            .build()?;
        Ok(Self {
            http,
            endpoint: endpoint.trim_end_matches('/').to_owned(),
            token,
        })
    }

    fn request(&self, method: Method, path: &str) -> RequestBuilder {
        let req = self
            .http
            .request(method, format!("{}{path}", self.endpoint));
        match &self.token {
            Some(t) => req.bearer_auth(t),
            None => req,
        }
    }

    async fn send(&self, req: RequestBuilder) -> anyhow::Result<Response> {
        let res = req
            .send()
            .await
            .with_context(|| format!("cannot reach floord at {}", self.endpoint))?;
        if res.status().is_success() {
            return Ok(res);
        }
        let status = res.status();
        let text = res.text().await.unwrap_or_default();
        match serde_json::from_str::<ErrorBody>(&text) {
            Ok(body) if status == StatusCode::UNAUTHORIZED => {
                bail!("{} (run `floor login`)", body.error.message)
            }
            Ok(body) => bail!("{}: {}", body.error.code, body.error.message),
            Err(_) => bail!("floord returned {status}: {text}"),
        }
    }

    async fn json<T: DeserializeOwned>(&self, req: RequestBuilder) -> anyhow::Result<T> {
        Ok(self.send(req).await?.json().await?)
    }

    pub async fn get<T: DeserializeOwned>(&self, path: &str) -> anyhow::Result<T> {
        self.json(self.request(Method::GET, path)).await
    }

    /// Any method with a JSON body and a JSON response.
    pub async fn call<B: Serialize, T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: &B,
    ) -> anyhow::Result<T> {
        self.json_body(method, path, body).await
    }

    /// POST without a body, JSON response.
    pub async fn post_empty<T: DeserializeOwned>(&self, path: &str) -> anyhow::Result<T> {
        self.json(self.request(Method::POST, path)).await
    }

    /// A request whose response has no body (204).
    pub async fn no_content<B: Serialize>(
        &self,
        method: Method,
        path: &str,
        body: Option<&B>,
    ) -> anyhow::Result<()> {
        let req = self.request(method, path);
        let req = match body {
            Some(b) => req.json(b),
            None => req,
        };
        self.send(req).await?;
        Ok(())
    }

    async fn json_body<B: Serialize, T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: &B,
    ) -> anyhow::Result<T> {
        self.json(self.request(method, path).json(body)).await
    }

    /// A long-lived GET (server-sent events): no overall timeout, read with `chunk()`.
    pub async fn stream(&self, path: &str) -> anyhow::Result<Response> {
        let req = self
            .request(Method::GET, path)
            .header(reqwest::header::ACCEPT, "text/event-stream")
            .timeout(std::time::Duration::from_secs(365 * 24 * 3600));
        self.send(req).await
    }

    /// Raw bytes in and out (KV values), with the response's content type.
    pub async fn bytes(
        &self,
        method: Method,
        path: &str,
        body: Option<(Vec<u8>, &str)>,
    ) -> anyhow::Result<(Vec<u8>, Option<String>)> {
        let req = self.request(method, path);
        let req = match body {
            Some((b, ct)) => req.header(reqwest::header::CONTENT_TYPE, ct).body(b),
            None => req,
        };
        let res = self.send(req).await?;
        let ct = res
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        Ok((res.bytes().await?.to_vec(), ct))
    }

    /// `(liveness, readiness)`. Readiness can be 503 with a body, so it is not an error here.
    pub async fn health(&self) -> anyhow::Result<(Health, Health)> {
        let live = self.json(self.request(Method::GET, "/healthz")).await?;
        let ready = self
            .request(Method::GET, "/readyz")
            .send()
            .await
            .with_context(|| format!("cannot reach floord at {}", self.endpoint))?
            .json()
            .await?;
        Ok((live, ready))
    }

    pub async fn list_projects(&self) -> anyhow::Result<Vec<Project>> {
        self.json(self.request(Method::GET, "/v1/projects")).await
    }

    pub async fn get_project(&self, slug: &str) -> anyhow::Result<Project> {
        self.json(self.request(Method::GET, &format!("/v1/projects/{slug}")))
            .await
    }

    pub async fn create_project(&self, body: &CreateProject) -> anyhow::Result<Project> {
        self.json_body(Method::POST, "/v1/projects", body).await
    }

    pub async fn update_project(
        &self,
        slug: &str,
        body: &UpdateProject,
    ) -> anyhow::Result<Project> {
        self.json_body(Method::PATCH, &format!("/v1/projects/{slug}"), body)
            .await
    }

    pub async fn delete_project(&self, slug: &str) -> anyhow::Result<()> {
        self.send(self.request(Method::DELETE, &format!("/v1/projects/{slug}")))
            .await?;
        Ok(())
    }

    pub async fn list_secrets(&self, project: &str) -> anyhow::Result<Vec<SecretInfo>> {
        self.json(self.request(Method::GET, &format!("/v1/projects/{project}/secrets")))
            .await
    }

    pub async fn put_secret(
        &self,
        project: &str,
        name: &str,
        value: String,
    ) -> anyhow::Result<SecretInfo> {
        self.json_body(
            Method::PUT,
            &format!("/v1/projects/{project}/secrets/{name}"),
            &PutSecret { value },
        )
        .await
    }

    pub async fn delete_secret(&self, project: &str, name: &str) -> anyhow::Result<()> {
        self.send(self.request(
            Method::DELETE,
            &format!("/v1/projects/{project}/secrets/{name}"),
        ))
        .await?;
        Ok(())
    }
}
