//! The Floor GitHub App: deployments that came from a linked repo's CI report back there.
//!
//! - A **check run** on the commit per target, in progress until it's live or failed.
//! - A **GitHub deployment** with statuses, so production and previews show under the repo's
//!   Environments.
//! - One **comment per pull request** listing every target's preview, edited as they change.
//!
//! The App's webhook removes a pull request's previews when it closes, and keeps track of which
//! installation reaches each repo. Everything here is best effort: GitHub being down never
//! fails a deploy.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use floor::api::{
    FloorTomlTarget, GithubAccount, GithubBranch, GithubBranches, GithubFloorToml, GithubRepoLink,
    GithubRepositories, GithubRepository,
};
use floor_core::{Error, Result};
use futures_util::StreamExt;
use hmac::{Hmac, KeyInit, Mac};
use reqwest::Method;
use rsa::pkcs1::DecodeRsaPrivateKey;
use rsa::pkcs1v15::SigningKey;
use rsa::pkcs8::DecodePrivateKey;
use rsa::signature::{SignatureEncoding, Signer};
use serde_json::{Value, json};
use sha2::Sha256;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{DeploysState, deployments};

const COMMENT_MARK: &str = "<!-- floor-previews -->";

/// The push and branch a repository's `floor.toml` was looked for at (`pushed_at`, branch, found).
type Checked = (Option<String>, String, bool);

pub struct GithubApp {
    pub app_id: u64,
    key: SigningKey<rsa::sha2::Sha256>,
    webhook_secret: String,
    pub api_url: String,
    /// Repository → (installation token, when it expires).
    tokens: Mutex<HashMap<String, (String, Instant)>>,
    /// Installation → (a token for all its repositories, when it expires).
    installation_tokens: Mutex<HashMap<i64, (String, Instant)>>,
    /// Repository → whether it has a `floor.toml`, as of a push.
    floor_toml: Mutex<HashMap<String, Checked>>,
    /// (Repository, branch) → (its commit, whether it has a `floor.toml` there).
    branch_floor_toml: Mutex<HashMap<(String, String), (String, bool)>>,
    /// The App's page on GitHub (`https://github.com/apps/<slug>`), once asked.
    page: Mutex<Option<String>>,
    /// One report at a time, so two never both create the same check run or comment.
    reporting: tokio::sync::Mutex<()>,
}

impl GithubApp {
    /// `private_key` is the App's PEM (PKCS#1 as GitHub hands it out, or PKCS#8).
    pub fn new(
        app_id: u64,
        private_key: &str,
        webhook_secret: &str,
        api_url: &str,
    ) -> anyhow::Result<Self> {
        if webhook_secret.len() < 16 {
            anyhow::bail!(
                "the GitHub App's webhook_secret is shorter than 16 characters; anyone could sign webhooks"
            );
        }
        let key = rsa::RsaPrivateKey::from_pkcs1_pem(private_key)
            .or_else(|_| rsa::RsaPrivateKey::from_pkcs8_pem(private_key))
            .map_err(|e| anyhow::anyhow!("the GitHub App's private key isn't an RSA PEM: {e}"))?;
        Ok(Self {
            app_id,
            key: SigningKey::new(key),
            webhook_secret: webhook_secret.to_owned(),
            api_url: api_url.trim_end_matches('/').to_owned(),
            tokens: Mutex::new(HashMap::new()),
            installation_tokens: Mutex::new(HashMap::new()),
            floor_toml: Mutex::new(HashMap::new()),
            branch_floor_toml: Mutex::new(HashMap::new()),
            page: Mutex::new(None),
            reporting: tokio::sync::Mutex::new(()),
        })
    }

    /// The App's own JWT (ten minutes at most, GitHub's limit).
    fn jwt(&self) -> String {
        let now = OffsetDateTime::now_utc().unix_timestamp();
        let h = URL_SAFE_NO_PAD.encode(json!({"alg": "RS256", "typ": "JWT"}).to_string());
        let c = URL_SAFE_NO_PAD.encode(
            json!({"iat": now - 60, "exp": now + 540, "iss": self.app_id.to_string()}).to_string(),
        );
        let sig = self.key.sign(format!("{h}.{c}").as_bytes());
        format!("{h}.{c}.{}", URL_SAFE_NO_PAD.encode(sig.to_bytes()))
    }

    /// `X-Hub-Signature-256: sha256=<hex HMAC-SHA256(secret, body)>`.
    pub fn verify(&self, header: &str, body: &[u8]) -> bool {
        let Some(sig) = header.trim().strip_prefix("sha256=").and_then(hex_decode) else {
            return false;
        };
        let Ok(mut mac) = <Hmac<Sha256> as KeyInit>::new_from_slice(self.webhook_secret.as_bytes())
        else {
            return false;
        };
        mac.update(body);
        mac.verify_slice(&sig).is_ok()
    }
}

fn hex_decode(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

async fn send(
    s: &DeploysState,
    method: Method,
    url: &str,
    bearer: &str,
    body: Option<Value>,
) -> Result<Value> {
    let mut req = s
        .http
        .request(method, url)
        .bearer_auth(bearer)
        .header("accept", "application/vnd.github+json")
        .header("x-github-api-version", "2022-11-28")
        .header("user-agent", "Floor");
    if let Some(b) = body {
        req = req.json(&b);
    }
    let res = req
        .send()
        .await
        .map_err(|e| Error::Upstream(format!("GitHub: {e}")))?;
    let status = res.status();
    let v: Value = res.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        return Err(Error::Upstream(format!(
            "GitHub answered {status}: {}",
            v["message"].as_str().unwrap_or("no message")
        )));
    }
    Ok(v)
}

/// A token for the App's installation on `repo`, cached until shortly before it expires.
async fn token(s: &DeploysState, app: &GithubApp, repo: &str) -> Result<String> {
    if let Some((t, until)) = app.tokens.lock().ok().and_then(|g| g.get(repo).cloned())
        && until > Instant::now()
    {
        return Ok(t);
    }
    let stored: Option<Option<i64>> =
        sqlx::query_scalar("SELECT installation_id FROM deploys.repos WHERE repository = $1")
            .bind(repo)
            .fetch_optional(&s.db)
            .await?;
    let installation = match stored.flatten() {
        Some(id) => id,
        None => {
            let v = send(
                s,
                Method::GET,
                &format!("{}/repos/{repo}/installation", app.api_url),
                &app.jwt(),
                None,
            )
            .await?;
            let id = v["id"]
                .as_i64()
                .ok_or_else(|| Error::Upstream("GitHub gave no installation".into()))?;
            sqlx::query("UPDATE deploys.repos SET installation_id = $2 WHERE repository = $1")
                .bind(repo)
                .bind(id)
                .execute(&s.db)
                .await?;
            id
        }
    };
    let v = send(
        s,
        Method::POST,
        &format!(
            "{}/app/installations/{installation}/access_tokens",
            app.api_url
        ),
        &app.jwt(),
        Some(json!({ "repositories": [repo.split('/').nth(1).unwrap_or_default()] })),
    )
    .await?;
    let t = v["token"]
        .as_str()
        .ok_or_else(|| Error::Upstream("GitHub gave no token".into()))?
        .to_owned();
    // Installation tokens last an hour; renew after 50 minutes.
    if let Ok(mut g) = app.tokens.lock() {
        g.insert(
            repo.to_owned(),
            (t.clone(), Instant::now() + Duration::from_secs(50 * 60)),
        );
    }
    Ok(t)
}

/// A token for everything installation `id` can read, cached until shortly before it expires.
async fn installation_token(s: &DeploysState, app: &GithubApp, id: i64) -> Result<String> {
    if let Some((t, until)) = app
        .installation_tokens
        .lock()
        .ok()
        .and_then(|g| g.get(&id).cloned())
        && until > Instant::now()
    {
        return Ok(t);
    }
    let v = send(
        s,
        Method::POST,
        &format!("{}/app/installations/{id}/access_tokens", app.api_url),
        &app.jwt(),
        None,
    )
    .await?;
    let t = v["token"]
        .as_str()
        .ok_or_else(|| Error::Upstream("GitHub gave no token".into()))?
        .to_owned();
    if let Ok(mut g) = app.installation_tokens.lock() {
        g.insert(
            id,
            (t.clone(), Instant::now() + Duration::from_secs(50 * 60)),
        );
    }
    Ok(t)
}

/// Every page of a GitHub list, 100 at a time and 1,000 at most. `key` is the list's field when
/// GitHub answers with an object.
async fn all_pages(
    s: &DeploysState,
    url: &str,
    bearer: &str,
    key: Option<&str>,
) -> Result<Vec<Value>> {
    let mut out = Vec::new();
    for page in 1..=10 {
        let v = send(
            s,
            Method::GET,
            &format!("{url}?per_page=100&page={page}"),
            bearer,
            None,
        )
        .await?;
        let items = match key {
            Some(k) => v[k].as_array().cloned(),
            None => v.as_array().cloned(),
        }
        .unwrap_or_default();
        let n = items.len();
        out.extend(items);
        if n < 100 {
            break;
        }
    }
    Ok(out)
}

/// The App's page on GitHub, asked once (`None` when GitHub doesn't answer).
async fn app_page(s: &DeploysState, app: &GithubApp) -> Option<String> {
    if let Some(p) = app.page.lock().ok().and_then(|g| g.clone()) {
        return Some(p);
    }
    match send(
        s,
        Method::GET,
        &format!("{}/app", app.api_url),
        &app.jwt(),
        None,
    )
    .await
    {
        Ok(v) => {
            let p = v["html_url"].as_str()?.trim_end_matches('/').to_owned();
            if let Ok(mut g) = app.page.lock() {
                *g = Some(p.clone());
            }
            Some(p)
        }
        Err(e) => {
            tracing::warn!(error = %e, "asking GitHub for the App's page failed");
            None
        }
    }
}

/// A branch name in a query string.
fn query_value(v: &str) -> String {
    v.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'/' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// Whether `repo` has a `floor.toml` on `branch`, asked again only after a new push. `None` when
/// GitHub doesn't say.
async fn has_floor_toml(
    s: &DeploysState,
    app: &GithubApp,
    tok: &str,
    repo: &str,
    branch: &str,
    pushed_at: Option<&str>,
) -> Option<bool> {
    let key = repo.to_ascii_lowercase();
    if let Some((p, b, has)) = app
        .floor_toml
        .lock()
        .ok()
        .and_then(|g| g.get(&key).cloned())
        && p.as_deref() == pushed_at
        && b == branch
    {
        return Some(has);
    }
    let has = fetch_floor_toml(s, app, tok, repo, branch).await?;
    if let Ok(mut g) = app.floor_toml.lock() {
        g.insert(key, (pushed_at.map(str::to_owned), branch.to_owned(), has));
    }
    Some(has)
}

/// Asks GitHub, now, whether `repo` has a `floor.toml` anywhere on `branch`: at its root, or in a
/// folder (`backend/floor.toml`, which CI deploys with `config: backend/floor.toml`). `None`
/// when GitHub doesn't say (an error, or no access to its contents).
async fn fetch_floor_toml(
    s: &DeploysState,
    app: &GithubApp,
    tok: &str,
    repo: &str,
    branch: &str,
) -> Option<bool> {
    let get = |url: String| {
        s.http
            .get(url)
            .bearer_auth(tok)
            .header("accept", "application/vnd.github+json")
            .header("x-github-api-version", "2022-11-28")
            .header("user-agent", "Floor")
            .send()
    };
    let branch = query_value(branch);
    let res = get(format!(
        "{}/repos/{repo}/git/trees/{branch}?recursive=1",
        app.api_url
    ))
    .await
    .ok()?;
    match res.status().as_u16() {
        200 => {}
        // No such branch, or a repository with nothing in it.
        404 | 409 => return Some(false),
        _ => return None,
    }
    let tree: Value = res.json().await.ok()?;
    let found = tree["tree"].as_array().is_some_and(|entries| {
        entries.iter().any(|e| {
            e["type"] == "blob"
                && e["path"]
                    .as_str()
                    .is_some_and(|p| p == "floor.toml" || p.ends_with("/floor.toml"))
        })
    });
    if found || tree["truncated"] != true {
        return Some(found);
    }
    // A tree too big for GitHub to list whole: look at its root at least.
    let res = get(format!(
        "{}/repos/{repo}/contents/floor.toml?ref={branch}",
        app.api_url
    ))
    .await
    .ok()?;
    match res.status().as_u16() {
        200 => Some(true),
        404 => Some(false),
        _ => None,
    }
}

/// A repository's branches, the default first, and whether each has a `floor.toml`: what New
/// project offers to link. A branch is asked again only after a new commit on it.
pub async fn branches(s: &DeploysState, repo: &str) -> Result<GithubBranches> {
    let Some(app) = s.github.as_deref() else {
        return Err(Error::not_found(
            "the GitHub App isn't set up on this Floor",
        ));
    };
    let repo = repo.to_ascii_lowercase();
    let tok = token(s, app, &repo).await.map_err(|_| {
        Error::invalid(format!(
            "Floor's GitHub App can't read {repo}: install it on that repository first"
        ))
    })?;
    let info = send(
        s,
        Method::GET,
        &format!("{}/repos/{repo}", app.api_url),
        &tok,
        None,
    )
    .await?;
    let full_name = info["full_name"].as_str().unwrap_or(&repo).to_owned();
    let default_branch = info["default_branch"].as_str().unwrap_or("main").to_owned();
    let listed = all_pages(
        s,
        &format!("{}/repos/{repo}/branches", app.api_url),
        &tok,
        None,
    )
    .await?;
    let mut named: Vec<(String, String)> = listed
        .iter()
        .filter_map(|b| {
            Some((
                b["name"].as_str()?.to_owned(),
                b["commit"]["sha"].as_str().unwrap_or_default().to_owned(),
            ))
        })
        .collect();
    named.sort_by(|a, b| {
        (a.0 != default_branch, a.0.to_ascii_lowercase())
            .cmp(&(b.0 != default_branch, b.0.to_ascii_lowercase()))
    });
    let more = named.len() > 100;
    named.truncate(100);
    let checks = named.iter().map(|(name, sha)| {
        let (tok, repo) = (&tok, &repo);
        async move {
            let key = (repo.clone(), name.clone());
            let cached = app
                .branch_floor_toml
                .lock()
                .ok()
                .and_then(|g| g.get(&key).cloned())
                .filter(|(at, _)| !sha.is_empty() && at == sha)
                .map(|(_, has)| has);
            let floor_toml = match cached {
                Some(has) => Some(has),
                None => {
                    let has = fetch_floor_toml(s, app, tok, repo, name).await;
                    if let (Some(has), Ok(mut g)) = (has, app.branch_floor_toml.lock()) {
                        g.insert(key, (sha.clone(), has));
                    }
                    has
                }
            };
            GithubBranch {
                name: name.clone(),
                floor_toml,
            }
        }
    });
    Ok(GithubBranches {
        repository: full_name,
        default_branch,
        branches: futures_util::future::join_all(checks).await,
        more,
    })
}

/// The largest `floor.toml` New project reads; a real one is well under 2 KB.
const FLOOR_TOML_MAX: usize = 64 * 1024;

/// A branch's `floor.toml` and what it deploys, read from GitHub now: what New project fills
/// itself in from. The one at the root, else the one nearest it (`backend/floor.toml`).
pub async fn floor_toml(s: &DeploysState, repo: &str, branch: &str) -> Result<GithubFloorToml> {
    let Some(app) = s.github.as_deref() else {
        return Err(Error::not_found(
            "the GitHub App isn't set up on this Floor",
        ));
    };
    let repo = repo.to_ascii_lowercase();
    let tok = token(s, app, &repo).await.map_err(|_| {
        Error::invalid(format!(
            "Floor's GitHub App can't read {repo}: install it on that repository first"
        ))
    })?;
    let none = || Error::not_found(format!("{repo} has no floor.toml on {branch}"));
    let at = query_value(branch);
    let tree = send(
        s,
        Method::GET,
        &format!("{}/repos/{repo}/git/trees/{at}?recursive=1", app.api_url),
        &tok,
        None,
    )
    .await?;
    let path = tree["tree"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|e| e["type"] == "blob")
        .filter_map(|e| e["path"].as_str())
        .filter(|p| *p == "floor.toml" || p.ends_with("/floor.toml"))
        .min_by_key(|p| (p.matches('/').count(), *p))
        .ok_or_else(none)?
        .to_owned();
    let file = send(
        s,
        Method::GET,
        &format!(
            "{}/repos/{repo}/contents/{}?ref={at}",
            app.api_url,
            query_value(&path)
        ),
        &tok,
        None,
    )
    .await?;
    // GitHub wraps the base64 every 60 characters.
    let b64: String = file["content"]
        .as_str()
        .unwrap_or_default()
        .split_whitespace()
        .collect();
    let text = base64::engine::general_purpose::STANDARD
        .decode(b64)
        .ok()
        .filter(|b| b.len() <= FLOOR_TOML_MAX)
        .and_then(|b| String::from_utf8(b).ok())
        .ok_or_else(|| Error::Upstream(format!("GitHub didn't hand over {repo}'s {path}")))?;
    let mut out = GithubFloorToml {
        repository: repo,
        branch: branch.to_owned(),
        path,
        ..read_floor_toml(&text)
    };
    out.text = text;
    Ok(out)
}

/// What a `floor.toml` deploys. It's read loosely: `floor deploy` is what checks every key, and
/// a file a newer CLI understands still tells its project and its targets here.
fn read_floor_toml(text: &str) -> GithubFloorToml {
    let table = match text.parse::<toml::Table>() {
        Ok(t) => t,
        Err(e) => {
            return GithubFloorToml {
                problem: Some(e.message().to_owned()),
                ..Default::default()
            };
        }
    };
    let text_of = |t: &toml::Table, k: &str| {
        t.get(k)
            .and_then(toml::Value::as_str)
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
    };
    let target = |t: &toml::Table, kind: &str, name: Option<&str>| {
        Some(FloorTomlTarget {
            name: text_of(t, "name").or_else(|| name.map(str::to_owned))?,
            kind: kind.to_owned(),
            hostname: text_of(t, "mount").or_else(|| text_of(t, "hostname")),
            dir: text_of(t, "dir"),
            memory_mb: t.get("memory_mb").and_then(toml::Value::as_integer),
        })
    };
    let mut targets = Vec::new();
    if let Some(b) = table.get("backend").and_then(toml::Value::as_table) {
        targets.extend(target(b, "backend", Some("api")));
    }
    for (list, kind) in [("sites", "site"), ("apps", "app")] {
        for t in table
            .get(list)
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(toml::Value::as_table)
        {
            targets.extend(target(t, kind, None));
        }
    }
    let project = text_of(&table, "project");
    GithubFloorToml {
        problem: project
            .is_none()
            .then(|| "it doesn't say which project it deploys to (`project = \"…\"`)".to_owned()),
        project,
        targets,
        ..Default::default()
    }
}

/// Whether Floor may deploy `repo` from `branch`: only a repository built for Floor, with a
/// `floor.toml` on that branch, may be linked. Without the GitHub App there's no way to look,
/// so it's left to the deploy, which needs the file anyway.
pub async fn check_floor_repo(s: &DeploysState, repo: &str, branch: &str) -> Result<()> {
    let Some(app) = s.github.as_deref() else {
        return Ok(());
    };
    let tok = token(s, app, repo).await.map_err(|_| {
        Error::invalid(format!(
            "Floor's GitHub App can't read {repo}: install it on that repository first"
        ))
    })?;
    match fetch_floor_toml(s, app, &tok, repo, branch).await {
        Some(true) => Ok(()),
        Some(false) => Err(Error::invalid(format!(
            "{repo} has no floor.toml on {branch} (at its root or in a folder), so it isn't \
             built for Floor. Add one (Floor's docs: Ship › Deploy), push it, and link the \
             repository again"
        ))),
        None => Err(Error::Upstream(format!(
            "GitHub didn't say whether {repo} has a floor.toml on {branch}; try again"
        ))),
    }
}

/// One installation's account and the repositories it may read, newest push first.
async fn account(
    s: &DeploysState,
    app: &GithubApp,
    inst: &Value,
    linked: &HashMap<String, Vec<GithubRepoLink>>,
) -> GithubAccount {
    let id = inst["id"].as_i64().unwrap_or_default();
    let mut a = GithubAccount {
        installation_id: id,
        login: inst["account"]["login"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
        kind: inst["account"]["type"]
            .as_str()
            .unwrap_or("Organization")
            .to_owned(),
        settings_url: inst["html_url"].as_str().map(str::to_owned),
        repositories: Vec::new(),
        error: None,
    };
    if inst["suspended_at"].is_string() {
        a.error = Some("the App is suspended on this account".into());
        return a;
    }
    let listed = async {
        let tok = installation_token(s, app, id).await?;
        let repos = all_pages(
            s,
            &format!("{}/installation/repositories", app.api_url),
            &tok,
            Some("repositories"),
        )
        .await?;
        Ok::<_, Error>((tok, repos))
    }
    .await;
    let (tok, repos) = match listed {
        Ok(l) => l,
        Err(e) => {
            a.error = Some(e.to_string());
            return a;
        }
    };
    let tok = tok.as_str();
    a.repositories = futures_util::stream::iter(repos)
        .map(|r| async move {
            let full_name = r["full_name"].as_str().unwrap_or_default().to_owned();
            let pushed = r["pushed_at"].as_str();
            let default_branch = r["default_branch"].as_str().unwrap_or("main").to_owned();
            let floor_toml = has_floor_toml(s, app, tok, &full_name, &default_branch, pushed).await;
            GithubRepository {
                links: linked
                    .get(&full_name.to_ascii_lowercase())
                    .cloned()
                    .unwrap_or_default(),
                private: r["private"].as_bool().unwrap_or(true),
                pushed_at: pushed.and_then(|p| {
                    OffsetDateTime::parse(p, &time::format_description::well_known::Rfc3339).ok()
                }),
                full_name,
                default_branch,
                floor_toml,
            }
        })
        .buffer_unordered(8)
        .collect()
        .await;
    a.repositories.sort_by(|x, y| {
        y.pushed_at
            .cmp(&x.pushed_at)
            .then_with(|| x.full_name.cmp(&y.full_name))
    });
    a
}

/// What the App can read: each installation's repositories, which of their branches already
/// deploy to which environments, and whether each has a `floor.toml`. Without the App, an empty "not set up" answer.
pub async fn repositories(s: &DeploysState) -> Result<GithubRepositories> {
    let Some(app) = s.github.as_deref() else {
        return Ok(GithubRepositories {
            configured: false,
            install_url: None,
            accounts: Vec::new(),
        });
    };
    let installations = all_pages(
        s,
        &format!("{}/app/installations", app.api_url),
        &app.jwt(),
        None,
    )
    .await?;
    // Which branches of each repository deploy to which environments, production first.
    let rows: Vec<(String, String, String, String, String)> = sqlx::query_as(
        "SELECT r.repository, r.production_branch, p.slug, p.environment, coalesce(pp.slug, p.slug)
           FROM deploys.repos r
           JOIN core.projects p ON p.id = r.project_id
           LEFT JOIN core.projects pp ON pp.id = p.parent_id
          ORDER BY r.repository, p.environment <> 'production', p.environment, r.production_branch",
    )
    .fetch_all(&s.db)
    .await?;
    let mut linked: HashMap<String, Vec<GithubRepoLink>> = HashMap::new();
    for (repository, branch, project, environment, root) in rows {
        linked.entry(repository).or_default().push(GithubRepoLink {
            branch,
            project,
            environment,
            root,
        });
    }
    let mut accounts =
        futures_util::future::join_all(installations.iter().map(|i| account(s, app, i, &linked)))
            .await;
    accounts.sort_by_key(|a| a.login.to_ascii_lowercase());
    Ok(GithubRepositories {
        configured: true,
        install_url: app_page(s, app)
            .await
            .map(|p| format!("{p}/installations/new")),
        accounts,
    })
}

#[derive(sqlx::FromRow)]
struct Row {
    repository: Option<String>,
    commit_sha: String,
    pr: Option<i32>,
    status: String,
    url: Option<String>,
    ci_url: Option<String>,
    error: Option<String>,
    check_run_id: Option<i64>,
    github_deployment_id: Option<i64>,
    target: String,
    project: String,
    environment: String,
}

/// Tell GitHub where a deployment stands. Spawned after each change; failures are logged.
pub fn report(s: &DeploysState, id: Uuid) {
    if s.github.is_none() {
        return;
    }
    let s = s.clone();
    tokio::spawn(async move {
        if let Err(e) = sync(&s, id).await {
            tracing::warn!(deployment = %id, error = %e, "reporting to GitHub failed");
        }
    });
}

pub async fn sync(s: &DeploysState, id: Uuid) -> Result<()> {
    let Some(app) = s.github.as_deref() else {
        return Ok(());
    };
    let _one = app.reporting.lock().await;
    let r: Row = sqlx::query_as(
        "SELECT d.repository, d.commit_sha, d.pr, d.status, d.url, d.ci_url, d.error,
                d.check_run_id, d.github_deployment_id, t.name AS target, p.slug AS project,
                p.environment
           FROM deploys.deployments d
           JOIN deploys.targets t ON t.id = d.target_id
           JOIN core.projects p ON p.id = t.project_id
          WHERE d.id = $1",
    )
    .bind(id)
    .fetch_one(&s.db)
    .await?;
    let (Some(repo), false) = (r.repository.clone(), r.commit_sha.is_empty()) else {
        return Ok(());
    };
    let tok = token(s, app, &repo).await?;
    let api = format!("{}/repos/{repo}", app.api_url);
    let env_label = match r.pr {
        Some(n) => format!("Preview #{n} ({})", r.target),
        None => {
            let mut env = r.environment.clone();
            if let Some(first) = env.get_mut(0..1) {
                first.make_ascii_uppercase();
            }
            format!("{env} ({})", r.target)
        }
    };

    // The check run.
    let (status, conclusion, title) = match r.status.as_str() {
        "ready" => (
            "completed",
            Some("success"),
            format!("Live at {}", r.url.as_deref().unwrap_or("Floor")),
        ),
        "failed" => ("completed", Some("failure"), "Deploy failed".to_owned()),
        "removed" => ("completed", Some("neutral"), "Preview removed".to_owned()),
        _ => ("in_progress", None, "Deploying".to_owned()),
    };
    let events: Vec<String> = sqlx::query_scalar(
        "SELECT message FROM deploys.events WHERE deployment_id = $1 ORDER BY id DESC LIMIT 12",
    )
    .bind(id)
    .fetch_all(&s.db)
    .await?;
    // An app's log lines stay in Floor: on a public repository, a check run is public.
    let summary = events
        .iter()
        .rev()
        .filter(|e| !e.starts_with("Last lines:"))
        .map(|e| format!("- {e}"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut check = json!({
        "name": format!("Floor · {}", r.target),
        "head_sha": r.commit_sha,
        "status": status,
        "external_id": id.to_string(),
        "output": { "title": title, "summary": if summary.is_empty() { "Waiting".into() } else { summary } },
    });
    if let Some(c) = conclusion {
        check["conclusion"] = json!(c);
        check["completed_at"] = json!(
            OffsetDateTime::now_utc()
                .format(&time::format_description::well_known::Rfc3339)
                .unwrap_or_default()
        );
    }
    if let Some(u) = r.url.as_deref().filter(|_| r.status == "ready") {
        check["details_url"] = json!(u);
    }
    match r.check_run_id {
        Some(cid) => {
            send(
                s,
                Method::PATCH,
                &format!("{api}/check-runs/{cid}"),
                &tok,
                Some(check),
            )
            .await?;
        }
        None => {
            let v = send(
                s,
                Method::POST,
                &format!("{api}/check-runs"),
                &tok,
                Some(check),
            )
            .await?;
            if let Some(cid) = v["id"].as_i64() {
                sqlx::query("UPDATE deploys.deployments SET check_run_id = $2 WHERE id = $1")
                    .bind(id)
                    .bind(cid)
                    .execute(&s.db)
                    .await?;
            }
        }
    }

    // The GitHub deployment and its status.
    let gid = match r.github_deployment_id {
        Some(g) => g,
        None => {
            let v = send(
                s,
                Method::POST,
                &format!("{api}/deployments"),
                &tok,
                Some(json!({
                    "ref": r.commit_sha,
                    "environment": env_label,
                    "auto_merge": false,
                    "required_contexts": [],
                    "transient_environment": r.pr.is_some(),
                    "production_environment": r.pr.is_none() && r.environment == "production",
                    "description": format!("Floor: {} in {}", r.target, r.project),
                })),
            )
            .await?;
            let g = v["id"]
                .as_i64()
                .ok_or_else(|| Error::Upstream("GitHub made no deployment".into()))?;
            sqlx::query("UPDATE deploys.deployments SET github_deployment_id = $2 WHERE id = $1")
                .bind(id)
                .bind(g)
                .execute(&s.db)
                .await?;
            g
        }
    };
    let state = match r.status.as_str() {
        "ready" => "success",
        "failed" => "failure",
        "removed" => "inactive",
        _ => "in_progress",
    };
    let mut st = json!({ "state": state, "auto_inactive": true, "description": r.error.as_deref().unwrap_or("").chars().take(140).collect::<String>() });
    if let Some(u) = r.url.as_deref().filter(|_| state == "success") {
        st["environment_url"] = json!(u);
    }
    if let Some(u) = &r.ci_url {
        st["log_url"] = json!(u);
    }
    send(
        s,
        Method::POST,
        &format!("{api}/deployments/{gid}/statuses"),
        &tok,
        Some(st),
    )
    .await?;

    if let Some(pr) = r.pr {
        comment(s, app, &tok, &repo, pr).await?;
    }
    Ok(())
}

/// One comment per pull request: every target's latest preview.
async fn comment(s: &DeploysState, app: &GithubApp, tok: &str, repo: &str, pr: i32) -> Result<()> {
    type Preview = (String, String, Option<String>, String, Option<String>);
    let rows: Vec<Preview> = sqlx::query_as(
        "SELECT DISTINCT ON (t.name) t.name, d.status, d.url, d.commit_sha, d.error
           FROM deploys.deployments d JOIN deploys.targets t ON t.id = d.target_id
          WHERE d.repository = $1 AND d.pr = $2
          ORDER BY t.name, d.created_at DESC",
    )
    .bind(repo)
    .bind(pr)
    .fetch_all(&s.db)
    .await?;
    let mut body = format!(
        "{COMMENT_MARK}\n**Floor previews** for #{pr}\n\n| Target | Status | Preview | Commit |\n|---|---|---|---|\n"
    );
    for (name, status, url, sha, error) in &rows {
        let shown = match status.as_str() {
            "ready" => "Ready".to_owned(),
            "failed" => format!(
                "Failed: {}",
                error
                    .as_deref()
                    .unwrap_or("see the check run")
                    .replace('|', "/")
            ),
            "removed" => "Removed".to_owned(),
            _ => "Deploying".to_owned(),
        };
        let link = match (status.as_str(), url) {
            ("ready", Some(u)) => format!(
                "[{}]({u})",
                u.trim_start_matches("https://")
                    .trim_start_matches("http://")
            ),
            _ => "".to_owned(),
        };
        body.push_str(&format!(
            "| {name} | {shown} | {link} | `{}` |\n",
            sha.chars().take(7).collect::<String>()
        ));
    }
    let existing: Option<i64> = sqlx::query_scalar(
        "SELECT comment_id FROM deploys.pr_comments WHERE repository = $1 AND pr = $2",
    )
    .bind(repo)
    .bind(pr)
    .fetch_optional(&s.db)
    .await?;
    let api = format!("{}/repos/{repo}", app.api_url);
    match existing {
        Some(cid) => {
            send(
                s,
                Method::PATCH,
                &format!("{api}/issues/comments/{cid}"),
                tok,
                Some(json!({"body": body})),
            )
            .await?;
        }
        None => {
            let v = send(
                s,
                Method::POST,
                &format!("{api}/issues/{pr}/comments"),
                tok,
                Some(json!({"body": body})),
            )
            .await?;
            if let Some(cid) = v["id"].as_i64() {
                sqlx::query(
                    "INSERT INTO deploys.pr_comments (repository, pr, comment_id) VALUES ($1, $2, $3)
                     ON CONFLICT (repository, pr) DO UPDATE SET comment_id = $3, updated_at = now()",
                )
                .bind(repo)
                .bind(pr)
                .bind(cid)
                .execute(&s.db)
                .await?;
            }
        }
    }
    Ok(())
}

/// The App's webhook: pull requests closing, and installations coming and going.
pub async fn webhook(s: &DeploysState, event: &str, signature: &str, body: &[u8]) -> Result<Value> {
    let app = s
        .github
        .as_deref()
        .ok_or_else(|| Error::not_found("the GitHub App isn't set up on this Floor"))?;
    if !app.verify(signature, body) {
        return Err(Error::Unauthorized);
    }
    let v: Value =
        serde_json::from_slice(body).map_err(|_| Error::invalid("the payload isn't JSON"))?;
    match event {
        "ping" => Ok(json!({"ok": true})),
        "pull_request" if v["action"] == "closed" => {
            let repo = v["repository"]["full_name"]
                .as_str()
                .unwrap_or_default()
                .to_ascii_lowercase();
            let pr = v["number"].as_i64().unwrap_or(0) as i32;
            // Previews are gone; this clears any a pull request still has from before.
            let project: Option<String> = sqlx::query_scalar(
                "SELECT p.slug FROM deploys.deployments d
                   JOIN deploys.targets t ON t.id = d.target_id
                   JOIN core.projects p ON p.id = t.project_id
                  WHERE d.repository = $1 AND d.pr = $2 AND d.status <> 'removed' LIMIT 1",
            )
            .bind(&repo)
            .bind(pr)
            .fetch_optional(&s.db)
            .await?;
            let Some(project) = project else {
                return Ok(json!({"ignored": "no previews to remove"}));
            };
            let ids: Vec<Uuid> = sqlx::query_scalar(
                "SELECT id FROM deploys.deployments WHERE repository = $1 AND pr = $2 AND status <> 'removed'",
            )
            .bind(&repo)
            .bind(pr)
            .fetch_all(&s.db)
            .await?;
            // GitHub gives a webhook 10 s; removal waits for any preview going live.
            let (s2, project2, repo2) = (s.clone(), project.clone(), repo.clone());
            tokio::spawn(async move {
                match deployments::remove_previews(&s2, &project2, pr, Some(&repo2)).await {
                    Ok(_) => {
                        for id in ids {
                            report(&s2, id);
                        }
                    }
                    Err(e) => {
                        tracing::warn!(project = %project2, pr, error = %e, "removing a closed PR's previews failed")
                    }
                }
            });
            Ok(json!({"removing": true}))
        }
        "installation" | "installation_repositories" => {
            let installation = v["installation"]["id"].as_i64();
            if let (Some(id), Ok(mut g)) = (installation, app.installation_tokens.lock()) {
                g.remove(&id);
            }
            let gone = v["action"] == "deleted" || v["action"] == "suspend";
            let mut repos: Vec<(&Value, bool)> = Vec::new();
            for key in ["repositories", "repositories_added"] {
                for r in v[key].as_array().into_iter().flatten() {
                    repos.push((r, !gone));
                }
            }
            for r in v["repositories_removed"].as_array().into_iter().flatten() {
                repos.push((r, false));
            }
            for (r, present) in repos {
                let name = r["full_name"]
                    .as_str()
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                sqlx::query("UPDATE deploys.repos SET installation_id = $2 WHERE repository = $1")
                    .bind(&name)
                    .bind(if present { installation } else { None })
                    .execute(&s.db)
                    .await?;
                if let Ok(mut g) = app.tokens.lock() {
                    g.remove(&name);
                }
            }
            Ok(json!({"ok": true}))
        }
        _ => Ok(json!({"ignored": event})),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn webhook_signatures() {
        let key = rsa::RsaPrivateKey::new(&mut rand_core::OsRng, 1024).unwrap();
        let pem = rsa::pkcs1::EncodeRsaPrivateKey::to_pkcs1_pem(&key, rsa::pkcs8::LineEnding::LF)
            .unwrap();
        let app = GithubApp::new(1, &pem, "s3cret-webhook-key", "https://api.github.test").unwrap();
        let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(b"s3cret-webhook-key").unwrap();
        mac.update(b"{}");
        let hex: String = mac
            .finalize()
            .into_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert!(app.verify(&format!("sha256={hex}"), b"{}"));
        assert!(!app.verify(&format!("sha256={hex}"), b"{ }"));
        assert!(!app.verify("sha256=zz", b"{}"));
        assert!(GithubApp::new(1, &pem, "short", "https://api.github.test").is_err());
    }
}
