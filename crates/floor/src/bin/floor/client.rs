//! The CLI's connection to floord: `floor::client` underneath, with errors worded for a
//! terminal (and a hint to sign in again when the token stopped working).

use std::time::Duration;

use anyhow::{anyhow, bail};
use floor::api::{CreateProject, Health, Project, PutSecret, SecretInfo, UpdateProject};
use reqwest::{Method, Response};
use serde::Serialize;
use serde::de::DeserializeOwned;

// Whose rows to list: `floor devices list sac`, `--project sac` for the same, or neither for
// every project the caller reaches. (Not a doc comment: clap would show it as the command's.)
#[derive(clap::Args)]
pub struct OfProject {
    /// One project's (default: all of yours).
    #[arg(value_name = "PROJECT")]
    first: Option<String>,
    #[arg(long, value_name = "PROJECT", hide = true, conflicts_with = "first")]
    project: Option<String>,
}

impl OfProject {
    pub fn slug(&self) -> Option<&str> {
        self.first.as_deref().or(self.project.as_deref())
    }
}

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

/// Floor's own API isn't for who's asking (it's super users'), or isn't at this address: a Floor
/// whose admin panel has an address of its own answers 404 for it anywhere else.
fn not_theirs(e: &floor::client::Error) -> bool {
    e.status() == Some(reqwest::StatusCode::FORBIDDEN) || e.is_not_found()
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

    /// [`call`](Self::call), for an answer that can take up to `time`.
    pub async fn call_within<B: Serialize, T: DeserializeOwned>(
        &self,
        time: Duration,
        method: Method,
        path: &str,
        body: &B,
    ) -> anyhow::Result<T> {
        let asked = async {
            let req = self.inner.request(method, path).await?;
            self.inner.json(req.json(body).timeout(time)).await
        };
        asked.await.map_err(cli_error)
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

    /// `project`'s rows, at `/v1/projects/{slug}/{of}`; without a project, every project's. Super
    /// admins read those at `wide`. Anyone else (a customer, a token for some projects) may
    /// not, so the projects they do reach are asked one by one.
    pub async fn rows<T: DeserializeOwned>(
        &self,
        project: Option<&str>,
        wide: &str,
        of: &str,
    ) -> anyhow::Result<Vec<T>> {
        if let Some(p) = project {
            return self.get(&format!("/v1/projects/{p}/{of}")).await;
        }
        match self.inner.get(wide).await {
            Err(e) if not_theirs(&e) => {}
            answer => return answer.map_err(cli_error),
        }
        let each: Vec<Vec<T>> = self.each_project(of).await?;
        Ok(each.into_iter().flatten().collect())
    }

    /// What `/v1/projects/{slug}/{of}` answers for each project this token reaches.
    pub async fn each_project<T: DeserializeOwned>(&self, of: &str) -> anyhow::Result<Vec<T>> {
        let mut all = Vec::new();
        for p in self.list_projects().await? {
            all.push(self.get(&format!("/v1/projects/{}/{of}", p.slug)).await?);
        }
        Ok(all)
    }

    /// Floor's own page at `wide`, or `None` when it's only for super admins and this token
    /// isn't one's.
    pub async fn wide<T: DeserializeOwned>(&self, wide: &str) -> anyhow::Result<Option<T>> {
        match self.inner.get(wide).await {
            Ok(v) => Ok(Some(v)),
            Err(e) if not_theirs(&e) => Ok(None),
            Err(e) => Err(cli_error(e)),
        }
    }

    /// Where one thing named only by its id lives (`messages/<id>`): Floor-wide for super
    /// admins, else under the project that has it. `(its path, the thing)`.
    pub async fn find<T: DeserializeOwned>(&self, what: &str) -> anyhow::Result<(String, T)> {
        let path = format!("/v1/admin/{what}");
        if let Some(v) = self.wide(&path).await? {
            return Ok((path, v));
        }
        for p in self.list_projects().await? {
            let path = format!("/v1/projects/{}/{what}", p.slug);
            match self.inner.get(&path).await {
                Ok(v) => return Ok((path, v)),
                Err(e) if e.is_not_found() => {}
                Err(e) => return Err(cli_error(e)),
            }
        }
        bail!("not_found: none of your projects has {what}")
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
