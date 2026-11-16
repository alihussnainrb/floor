//! GitHub Actions signs in with its OIDC token: floord checks GitHub's signature, that the token
//! was minted for floord (its audience), and that the repository is linked to the project, then
//! hands back a deploy token good for an hour. A run on the production branch may deploy
//! production; any other run (a pull request) only previews.

use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use floor::api::{DeployEnvironment, DeployToken, GithubTokenExchange};
use floor_core::{Error, Result};
use rsa::pkcs1v15::{Signature, VerifyingKey};
use rsa::signature::Verifier;
use rsa::{BigUint, RsaPublicKey};
use serde_json::{Value, json};
use time::OffsetDateTime;

use crate::{DeploysState, repos};

pub const GITHUB_ISSUER: &str = "https://token.actions.githubusercontent.com";
const TOKEN_TTL: i64 = 3600;
const JWKS_TTL: Duration = Duration::from_secs(3600);
/// The soonest a token with an unknown `kid` can make floord fetch the keys again.
const MIN_REFRESH: Duration = Duration::from_secs(60);

pub struct Jwks {
    keys: Vec<Value>,
    fetched: Instant,
    /// The last fetch attempt, whether it worked or not.
    tried: Instant,
    /// Whether `keys` came from a fetch that worked (not just a failure remembered).
    ok: bool,
}

fn part(s: &str) -> Result<Value> {
    let bytes = URL_SAFE_NO_PAD.decode(s).map_err(|_| Error::Unauthorized)?;
    serde_json::from_slice(&bytes).map_err(|_| Error::Unauthorized)
}

/// GitHub's signing keys: cached for `JWKS_TTL`. A forced refresh (a token with an unknown
/// `kid`) happens at most once a minute, so junk tokens can't make floord fetch on every
/// request; and the lock isn't held during the fetch, so real exchanges don't queue behind it.
async fn keys(s: &DeploysState, refresh: bool) -> Result<Vec<Value>> {
    // One fetch at a time: requests arriving together wait for it instead of each fetching.
    let _one = s.jwks_fetch.lock().await;
    {
        let g = s.jwks.lock().await;
        if let Some(j) = g.as_ref() {
            let fresh = j.ok && j.fetched.elapsed() < JWKS_TTL;
            let recent = j.tried.elapsed() < MIN_REFRESH;
            // No keys yet and the last try failed a moment ago: don't make every request wait
            // for (and repeat) another fetch.
            if !j.ok && recent {
                return Err(Error::Upstream(
                    "GitHub's signing keys couldn't be fetched; try again in a minute".into(),
                ));
            }
            if (fresh && !refresh) || (refresh && recent && j.ok) {
                return Ok(j.keys.clone());
            }
        }
    }
    let url = s.config.github_jwks_url.clone().unwrap_or_else(|| {
        format!(
            "{}/.well-known/jwks",
            s.config.github_issuer.trim_end_matches('/')
        )
    });
    let fetched: Result<Value> = async {
        s.http
            .get(&url)
            .send()
            .await
            .map_err(|e| Error::Upstream(format!("fetching GitHub's keys: {e}")))?
            .json()
            .await
            .map_err(|e| Error::Upstream(format!("reading GitHub's keys: {e}")))
    }
    .await;
    let body = match fetched {
        Ok(b) => b,
        Err(e) => {
            let mut g = s.jwks.lock().await;
            if g.is_none() {
                *g = Some(Jwks {
                    keys: Vec::new(),
                    fetched: Instant::now(),
                    tried: Instant::now(),
                    ok: false,
                });
                tracing::warn!(error = %e, "fetching GitHub's keys failed");
                return Err(e);
            }
            if let Some(j) = g.as_mut()
                && !j.ok
            {
                j.tried = Instant::now();
                return Err(e);
            }
            if let Some(j) = g.as_mut()
                && refresh
            {
                // GitHub is down and the token names a key we don't have: count the attempt
                // (the next waits a minute) and refuse the token, rather than 502 each time.
                j.tried = Instant::now();
                tracing::warn!(error = %e, "refreshing GitHub's keys failed");
                return Err(Error::Unauthorized);
            }
            return Err(e);
        }
    };
    let keys = body["keys"].as_array().cloned().unwrap_or_default();
    *s.jwks.lock().await = Some(Jwks {
        keys: keys.clone(),
        fetched: Instant::now(),
        tried: Instant::now(),
        ok: true,
    });
    Ok(keys)
}

fn rsa_key(jwk: &Value) -> Option<RsaPublicKey> {
    let n = URL_SAFE_NO_PAD.decode(jwk["n"].as_str()?).ok()?;
    let e = URL_SAFE_NO_PAD.decode(jwk["e"].as_str()?).ok()?;
    RsaPublicKey::new(BigUint::from_bytes_be(&n), BigUint::from_bytes_be(&e)).ok()
}

/// Check a GitHub OIDC token and return its claims.
pub async fn verify(s: &DeploysState, token: &str) -> Result<Value> {
    let mut it = token.split('.');
    let (Some(h), Some(c), Some(sig), None) = (it.next(), it.next(), it.next(), it.next()) else {
        return Err(Error::Unauthorized);
    };
    let header = part(h)?;
    if header["alg"] != "RS256" {
        return Err(Error::Unauthorized);
    }
    let kid = header["kid"].as_str().unwrap_or_default().to_owned();
    let sig = URL_SAFE_NO_PAD
        .decode(sig)
        .map_err(|_| Error::Unauthorized)?;
    let signature = Signature::try_from(sig.as_slice()).map_err(|_| Error::Unauthorized)?;
    let message = format!("{h}.{c}");
    let mut found = false;
    for refresh in [false, true] {
        let keys = keys(s, refresh).await?;
        if let Some(k) = keys
            .iter()
            .find(|k| k["kid"] == kid.as_str())
            .and_then(rsa_key)
        {
            VerifyingKey::<rsa::sha2::Sha256>::new(k)
                .verify(message.as_bytes(), &signature)
                .map_err(|_| Error::Unauthorized)?;
            found = true;
            break;
        }
    }
    if !found {
        return Err(Error::Unauthorized);
    }
    let claims = part(c)?;
    let now = OffsetDateTime::now_utc().unix_timestamp();
    if claims["iss"] != s.config.github_issuer.as_str()
        || claims["exp"].as_i64().is_none_or(|e| e < now)
        || claims["nbf"].as_i64().is_some_and(|n| n > now + 60)
    {
        return Err(Error::Unauthorized);
    }
    let aud_ok = match &claims["aud"] {
        Value::String(a) => a == &s.config.github_audience,
        Value::Array(a) => a.iter().any(|x| x == s.config.github_audience.as_str()),
        _ => false,
    };
    if !aud_ok {
        return Err(Error::forbidden(format!(
            "the token's audience isn't {}; ask for it with that audience",
            s.config.github_audience
        )));
    }
    Ok(claims)
}

pub async fn exchange(s: &DeploysState, input: GithubTokenExchange) -> Result<DeployToken> {
    let claims = verify(s, &input.token).await?;
    let repository = claims["repository"]
        .as_str()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let links = repos::lookup(s, &repository).await?;
    if links.is_empty() {
        return Err(Error::forbidden(format!(
            "{repository} isn't linked to a Floor project"
        )));
    }
    // The run's branch picks the environment: main → sac, staging → sac-staging. The run names
    // the project from its floor.toml (`sac`); any of that project's environments will do.
    let event = claims["event_name"].as_str().unwrap_or_default();
    let git_ref = claims["ref"].as_str().unwrap_or_default();
    let Some(branch) = git_ref.strip_prefix("refs/heads/") else {
        return Err(Error::forbidden(format!(
            "only pushes to a branch deploy; {git_ref} doesn't (pull requests don't deploy)"
        )));
    };
    if !matches!(event, "push" | "workflow_dispatch") {
        return Err(Error::forbidden(format!(
            "a {event} run doesn't deploy; push to the branch, or run the workflow by hand"
        )));
    }
    let Some((project, _, _)) = links
        .iter()
        .find(|(p, b, root)| b == branch && (*p == input.project || *root == input.project))
    else {
        let linked: Vec<String> = links.iter().map(|(p, b, _)| format!("{b} → {p}")).collect();
        return Err(Error::forbidden(format!(
            "{repository}'s {branch} branch doesn't deploy to {}; linked: {}",
            input.project,
            linked.join(", ")
        )));
    };
    let project = project.clone();
    let environment = DeployEnvironment::Production;
    let pr: Option<i32> = None;
    let env_str = "production";
    let now = OffsetDateTime::now_utc();
    let exp = now + time::Duration::seconds(TOKEN_TTL);
    let key = floor_identity::keys::active(&s.db, &s.secrets).await?;
    let token = floor_identity::keys::sign(
        &key,
        &json!({
            "iss": s.identity.issuer,
            "sub": format!("github:{repository}"),
            "token_use": "deploy",
            "project": project,
            "repository": repository,
            "environment": env_str,
            "pr": pr,
            "run": claims["run_id"],
            "iat": now.unix_timestamp(),
            "exp": exp.unix_timestamp(),
        }),
    )?;
    tracing::info!(%repository, %project, environment = env_str, "deploy token issued");
    Ok(DeployToken {
        token,
        expires_at: exp,
        repository,
        environment,
        project,
    })
}
