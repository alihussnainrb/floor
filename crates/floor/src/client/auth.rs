use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use tokio::sync::Mutex;

use crate::client::error::{Error, Result, from_response};

/// Where the client's bearer token comes from.
#[derive(Clone)]
pub enum TokenSource {
    /// A fixed token: an operator's access token (`flp_…`), a session, a user's access token.
    Static(String),
    /// A product's service client, signed in with `client_credentials` and renewed as needed.
    Service(ServiceToken),
}

impl TokenSource {
    pub(crate) async fn get(&self, http: &reqwest::Client) -> Result<String> {
        match self {
            Self::Static(t) => Ok(t.clone()),
            Self::Service(s) => s.get(http).await,
        }
    }
}

/// A product backend's token: its service client's credentials, exchanged for a short-lived
/// token at `/oauth/token` and cached until a minute before it expires.
#[derive(Clone)]
pub struct ServiceToken {
    url: String,
    client_id: String,
    client_secret: String,
    cached: Arc<Mutex<Option<(String, Instant)>>>,
}

impl ServiceToken {
    pub fn new(url: &str, client_id: &str, client_secret: &str) -> Self {
        Self {
            url: url.trim_end_matches('/').to_owned(),
            client_id: client_id.to_owned(),
            client_secret: client_secret.to_owned(),
            cached: Arc::default(),
        }
    }

    async fn get(&self, http: &reqwest::Client) -> Result<String> {
        // Held across the request: concurrent callers wait for one exchange instead of each
        // making their own.
        let mut cached = self.cached.lock().await;
        if let Some((token, until)) = cached.as_ref()
            && Instant::now() < *until
        {
            return Ok(token.clone());
        }
        let url = format!("{}/oauth/token", self.url);
        let basic = STANDARD.encode(format!("{}:{}", self.client_id, self.client_secret));
        let res = http
            .post(&url)
            .header(reqwest::header::AUTHORIZATION, format!("Basic {basic}"))
            .header(
                reqwest::header::CONTENT_TYPE,
                "application/x-www-form-urlencoded",
            )
            .body("grant_type=client_credentials")
            .send()
            .await
            .map_err(|source| Error::Unreachable {
                url: url.clone(),
                source,
            })?;
        if !res.status().is_success() {
            return Err(from_response(res).await);
        }
        #[derive(serde::Deserialize)]
        struct Answer {
            access_token: String,
            expires_in: u64,
        }
        let a: Answer = res.json().await.map_err(|e| Error::Decode(e.to_string()))?;
        let until = Instant::now() + Duration::from_secs(a.expires_in.saturating_sub(60));
        *cached = Some((a.access_token.clone(), until));
        Ok(a.access_token)
    }
}
