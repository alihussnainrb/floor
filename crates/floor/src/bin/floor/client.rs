//! The CLI's connection to floord: `floor::client` underneath, with errors worded for a
//! terminal (and a hint to sign in again when the token stopped working).

use anyhow::anyhow;
use floor::api::{CreateProject, Health, Project, PutSecret, SecretInfo, UpdateProject};
use reqwest::{Method, Response};
use serde::Serialize;
use serde::de::DeserializeOwned;

pub struct Client {
    inner: floor::client::Client,
}

/// `floor::client::Error` for the terminal.
pub fn cli_error(e: floor::client::Error) -> anyhow::Error {
    match e {
        floor::client::Error::Api {
            status, message, ..
        } if status == reqwest::StatusCode::UNAUTHORIZED => {
            anyhow!("{message} (run `floor login`)")
        }
        // Not Floor's own error body (a proxy's page, an outage): the status says the most.
        floor::client::Error::Api {
            status,
            code,
            message,
        } if code == "http_error" => anyhow!("Floor answered {status}: {message}"),
        floor::client::Error::Api { code, message, .. } => anyhow!("{code}: {message}"),
        other => anyhow!(other),
    }
}

impl Client {
    pub fn new(endpoint: &str, token: Option<String>) -> anyhow::Result<Self> {
        let inner = floor::client::Client::with_user_agent(
            endpoint,
            concat!("floor-cli/", env!("CARGO_PKG_VERSION")),
        )
        .map_err(cli_error)?;
        Ok(Self {
            inner: match token {
                Some(t) => inner.with_token(t),
                None => inner,
            },
        })
    }

    /// The typed client, for the APIs it covers (KV, jobs, realtime, messages, …).
    pub fn floor(&self) -> &floor::client::Client {
        &self.inner
    }

    pub async fn get<T: DeserializeOwned>(&self, path: &str) -> anyhow::Result<T> {
        self.inner.get(path).await.map_err(cli_error)
    }

    /// Any method with a JSON body and a JSON response.
    pub async fn call<B: Serialize, T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: &B,
    ) -> anyhow::Result<T> {
        self.inner.call(method, path, body).await.map_err(cli_error)
    }

    /// POST without a body, JSON response.
    pub async fn post_empty<T: DeserializeOwned>(&self, path: &str) -> anyhow::Result<T> {
        self.inner.post_empty(path).await.map_err(cli_error)
    }

    /// A request whose response has no body (204).
    pub async fn no_content<B: Serialize>(
        &self,
        method: Method,
        path: &str,
        body: Option<&B>,
    ) -> anyhow::Result<()> {
        self.inner
            .no_content(method, path, body)
            .await
            .map_err(cli_error)
    }

    /// A long-lived GET (server-sent events): no overall timeout, read with `chunk()`.
    pub async fn stream(&self, path: &str) -> anyhow::Result<Response> {
        self.inner.stream(path).await.map_err(cli_error)
    }

    /// Raw bytes in and out (KV values), with the response's content type.
    pub async fn bytes(
        &self,
        method: Method,
        path: &str,
        body: Option<(Vec<u8>, &str)>,
    ) -> anyhow::Result<(Vec<u8>, Option<String>)> {
        let (b, ct, _) = self
            .inner
            .bytes(method, path, body)
            .await
            .map_err(cli_error)?;
        Ok((b, ct))
    }

    /// `(liveness, readiness)`. Readiness can be 503 with a body, so it is not an error here.
    pub async fn health(&self) -> anyhow::Result<(Health, Health)> {
        self.inner.health().await.map_err(cli_error)
    }

    pub async fn list_projects(&self) -> anyhow::Result<Vec<Project>> {
        self.get("/v1/projects").await
    }

    pub async fn get_project(&self, slug: &str) -> anyhow::Result<Project> {
        self.get(&format!("/v1/projects/{slug}")).await
    }

    pub async fn create_project(&self, body: &CreateProject) -> anyhow::Result<Project> {
        self.call(Method::POST, "/v1/projects", body).await
    }

    pub async fn update_project(
        &self,
        slug: &str,
        body: &UpdateProject,
    ) -> anyhow::Result<Project> {
        self.call(Method::PATCH, &format!("/v1/projects/{slug}"), body)
            .await
    }

    pub async fn delete_project(&self, slug: &str) -> anyhow::Result<()> {
        self.no_content::<()>(Method::DELETE, &format!("/v1/projects/{slug}"), None)
            .await
    }

    pub async fn list_secrets(&self, project: &str) -> anyhow::Result<Vec<SecretInfo>> {
        self.get(&format!("/v1/projects/{project}/secrets")).await
    }

    pub async fn put_secret(
        &self,
        project: &str,
        name: &str,
        value: String,
        secret: bool,
    ) -> anyhow::Result<SecretInfo> {
        self.call(
            Method::PUT,
            &format!("/v1/projects/{project}/secrets/{name}"),
            &PutSecret { value, secret },
        )
        .await
    }

    pub async fn delete_secret(&self, project: &str, name: &str) -> anyhow::Result<()> {
        self.no_content::<()>(
            Method::DELETE,
            &format!("/v1/projects/{project}/secrets/{name}"),
            None,
        )
        .await
    }
}
