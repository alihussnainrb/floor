//! MediaMTX's control API (v3): which paths are publishing, and per-path recording settings.
//! floord authenticates with a short-lived token of its own (`action: api`), checked against
//! Floor's JWKS like every other MediaMTX client.

use std::collections::HashMap;

use serde::Deserialize;
use serde_json::{Value, json};

use crate::MediaState;

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct PathItem {
    pub name: String,
    #[serde(default)]
    pub ready: bool,
    #[serde(default, rename = "bytesReceived")]
    pub bytes_received: u64,
    #[serde(default)]
    pub tracks: Vec<String>,
    #[serde(default)]
    pub readers: Vec<Value>,
}

#[derive(Debug, Deserialize)]
struct PathList {
    #[serde(default)]
    items: Vec<PathItem>,
}

impl MediaState {
    async fn api_token(&self) -> anyhow::Result<String> {
        let key = floor_identity::keys::active(&self.db, &self.secrets).await?;
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        Ok(floor_identity::keys::sign(
            &key,
            &json!({
                "iss": self.issuer, "sub": "floord", "aud": "floor-media", "iat": now,
                "exp": now + 300, "token_use": "mediamtx-api",
                "mediamtx_permissions": [{ "action": "api" }],
            }),
        )?)
    }

    async fn api(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<Value>,
    ) -> anyhow::Result<reqwest::Response> {
        let url = format!("{}{path}", self.config.api_url.trim_end_matches('/'));
        let mut req = self
            .http
            .request(method, url)
            .bearer_auth(self.api_token().await?);
        if let Some(b) = body {
            req = req.json(&b);
        }
        Ok(req.send().await?)
    }

    /// Every path MediaMTX knows right now (publishing or with readers).
    pub(crate) async fn paths(&self) -> anyhow::Result<HashMap<String, PathItem>> {
        let res = self
            .api(
                reqwest::Method::GET,
                "/v3/paths/list?itemsPerPage=1000",
                None,
            )
            .await?
            .error_for_status()?;
        let list: PathList = res.json().await?;
        Ok(list
            .items
            .into_iter()
            .map(|p| (p.name.clone(), p))
            .collect())
    }

    /// Paths with their own configuration (Floor adds one per recorded camera).
    pub(crate) async fn configured_paths(&self) -> anyhow::Result<Vec<String>> {
        let res = self
            .api(
                reqwest::Method::GET,
                "/v3/config/paths/list?itemsPerPage=1000",
                None,
            )
            .await?
            .error_for_status()?;
        let v: Value = res.json().await?;
        Ok(v["items"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|i| i["name"].as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default())
    }

    /// Record `path` in segments, deleted by MediaMTX after `days` (Floor uploads them sooner
    /// when blob storage is configured).
    pub(crate) async fn record_path(&self, path: &str, days: i32) -> anyhow::Result<()> {
        let conf = json!({
            "record": true,
            "recordPath": format!("{}/%path/%Y-%m-%d_%H-%M-%S-%f", self.config.mtx_recordings_path.trim_end_matches('/')),
            "recordFormat": "fmp4",
            "recordSegmentDuration": self.config.segment,
            "recordDeleteAfter": format!("{}h", days.max(1) * 24),
        });
        let res = self
            .api(
                reqwest::Method::POST,
                &format!("/v3/config/paths/add/{path}"),
                Some(conf.clone()),
            )
            .await?;
        if res.status().is_success() {
            return Ok(());
        }
        // Already configured: change it instead.
        self.api(
            reqwest::Method::PATCH,
            &format!("/v3/config/paths/patch/{path}"),
            Some(conf),
        )
        .await?
        .error_for_status()?;
        Ok(())
    }

    pub(crate) async fn unconfigure_path(&self, path: &str) -> anyhow::Result<()> {
        let res = self
            .api(
                reqwest::Method::DELETE,
                &format!("/v3/config/paths/delete/{path}"),
                None,
            )
            .await?;
        if res.status().is_success() || res.status() == reqwest::StatusCode::NOT_FOUND {
            Ok(())
        } else {
            anyhow::bail!("MediaMTX answered {}", res.status())
        }
    }
}
