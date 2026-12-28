//! Customers' own domains (`core.domains`). A team's owner adds `app.example.com` to a project
//! and Floor shows two records to make: a TXT record that proves the domain is theirs, and the
//! one that points it here. The hostname joins the project's (`core.project_hostnames`) when the
//! proof is found, and not before; routes, certificates, deploys and sign-in go by that table,
//! so an unproven name gets nothing.
//!
//! A proven domain that stops pointing here is let go after 14 days, with a warning first: it
//! may have been sold, and the next owner may want it on a project of theirs.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use floor::api::{DomainCheck, ProjectDomain, ProjectDomainState, ProjectDomains};
use floor_core::{Error, Result, projects, validate};
use sqlx::types::Json;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::domains::{clean, connected, rec};
use crate::{GatewayState, certs};

/// How many of its own a project may have, proven or not.
pub const LIMIT: i64 = 25;
/// The TXT record is at this name under the hostname…
const PROOF_NAME: &str = "_floor";
/// …and holds this and the token.
const PROOF_PREFIX: &str = "floor-domain=";
/// Look for new records every minute for an hour, then every 10 minutes, and stop after 3 days.
const SOON: time::Duration = time::Duration::minutes(1);
const LATER: time::Duration = time::Duration::minutes(10);
const GIVE_UP: time::Duration = time::Duration::days(3);
/// Look again at one that points here.
const CONNECTED_EVERY: time::Duration = time::Duration::minutes(30);
/// Let go of one that hasn't pointed here for this long.
const LET_GO: time::Duration = time::Duration::days(14);
/// Tell its owners this soon after it stopped, and always this long before it's let go.
const WARN_AFTER: time::Duration = time::Duration::hours(1);
const WARN_BEFORE: time::Duration = time::Duration::days(6);
/// Asking again sooner than this gets the last answer.
const ASK_EVERY: time::Duration = time::Duration::seconds(5);

/// Something its team should hear about a domain.
#[derive(Debug, Clone)]
pub struct DomainNews {
    pub project: String,
    pub hostname: String,
    /// Who added it.
    pub added_by: String,
    /// When Floor lets it go; none: it just did.
    pub lets_go_at: Option<OffsetDateTime>,
}

pub type Listener =
    Arc<dyn Fn(DomainNews) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

#[derive(Debug, Clone, sqlx::FromRow)]
struct Row {
    project_id: Uuid,
    slug: String,
    hostname: String,
    token: String,
    vouched: bool,
    created_by: String,
    created_at: OffsetDateTime,
    waiting_since: OffsetDateTime,
    proven_at: Option<OffsetDateTime>,
    problem: Option<String>,
    dns: Option<Json<DomainCheck>>,
    connected_at: Option<OffsetDateTime>,
    away_since: Option<OffsetDateTime>,
    warned_at: Option<OffsetDateTime>,
    let_go_at: Option<OffsetDateTime>,
    checked_at: Option<OffsetDateTime>,
    next_check_at: Option<OffsetDateTime>,
}

macro_rules! select_rows {
    ($tail:literal) => {
        concat!(
            "SELECT d.project_id, p.slug, d.hostname, d.token, d.vouched, d.created_by, d.created_at,
                    d.waiting_since, d.proven_at, d.problem, d.dns, d.connected_at, d.away_since,
                    d.warned_at, d.let_go_at, d.checked_at, d.next_check_at
               FROM core.domains d JOIN core.projects p ON p.id = d.project_id ",
            $tail
        )
    };
}

impl Row {
    fn points_here(&self) -> bool {
        self.dns.as_ref().is_some_and(|d| connected(d.state))
    }

    fn proof_name(&self) -> String {
        format!("{PROOF_NAME}.{}", self.hostname)
    }

    fn proof_value(&self) -> String {
        format!("{PROOF_PREFIX}{}", self.token)
    }

    fn lets_go_at(&self) -> Option<OffsetDateTime> {
        let since = self.away_since.filter(|_| !self.vouched)?;
        // Never without a warning, even when floord itself was away meanwhile.
        let warned = self.warned_at.map_or(since, |w| w + WARN_BEFORE);
        Some((since + LET_GO).max(warned))
    }
}

/// A hostname as someone types or pastes it: `https://App.example.com/` is `app.example.com`.
pub fn normalize(raw: &str) -> Result<String> {
    let raw = raw.trim();
    let rest = raw.split_once("://").map_or(raw, |(_, rest)| rest);
    let host = clean(rest.split('/').next().unwrap_or(rest));
    validate::hostname(&host)?;
    if host.parse::<std::net::IpAddr>().is_ok() {
        return Err(Error::invalid(format!(
            "{host} is an address of a machine; give a domain name like app.example.com"
        )));
    }
    Ok(host)
}

/// Whether `name` is Floor's own, or under one of Floor's names.
fn is_floors(state: &GatewayState, name: &str) -> bool {
    let c = &state.config;
    let wild = c.wildcards.iter().map(|w| w.trim_start_matches("*."));
    c.kept_names
        .iter()
        .map(String::as_str)
        .chain(c.server_hostname.as_deref())
        .chain(c.domains_host.as_deref())
        .chain(c.projects_domain.as_ref().map(|d| d.as_str()))
        .chain(wild)
        .any(|own| {
            name == own
                || name
                    .strip_suffix(own)
                    .is_some_and(|under| under.ends_with('.'))
        })
}

fn taken(hostname: &str) -> Error {
    Error::conflict(format!(
        "another project on Floor has {hostname}: remove it there first"
    ))
}

async fn one(state: &GatewayState, project_id: Uuid, hostname: &str) -> Result<Option<Row>> {
    Ok(
        sqlx::query_as(select_rows!("WHERE d.project_id = $1 AND d.hostname = $2"))
            .bind(project_id)
            .bind(hostname)
            .fetch_optional(&state.db)
            .await?,
    )
}

/// Add a domain to a project and take a first look at its records. With `vouched` (Floor's own
/// admins) no proof is asked for.
pub async fn add(
    state: &GatewayState,
    slug: &str,
    hostname: &str,
    who: &str,
    vouched: bool,
) -> Result<ProjectDomain> {
    let hostname = normalize(hostname)?;
    if !vouched && is_floors(state, &hostname) {
        return Err(Error::invalid(format!(
            "{hostname} is Floor's own; add a domain of yours, like app.example.com"
        )));
    }
    let project_id = projects::id_for_slug(&state.db, slug).await?;
    let mut tx = state.db.begin().await?;
    // One at a time for a project, so the limit holds.
    sqlx::query("SELECT 1 FROM core.projects WHERE id = $1 FOR UPDATE")
        .bind(project_id)
        .execute(&mut *tx)
        .await?;
    let owner: Option<Uuid> =
        sqlx::query_scalar("SELECT project_id FROM core.project_hostnames WHERE hostname = $1")
            .bind(&hostname)
            .fetch_optional(&mut *tx)
            .await?;
    let (have, listed): (i64, bool) = sqlx::query_as(
        "SELECT count(*), coalesce(bool_or(hostname = $2), false)
           FROM core.domains WHERE project_id = $1",
    )
    .bind(project_id)
    .bind(&hostname)
    .fetch_one(&mut *tx)
    .await?;
    match owner {
        Some(id) if id != project_id => return Err(taken(&hostname)),
        Some(_) => {
            return Err(Error::conflict(format!("{slug} already has {hostname}")));
        }
        None if listed && !vouched => {
            return Err(Error::conflict(format!(
                "{hostname} is already on {slug}'s list; make its records, then check it"
            )));
        }
        None => {}
    }
    if !vouched && have >= LIMIT {
        return Err(Error::invalid(format!(
            "a project has up to {LIMIT} domains of its own; remove one it doesn't need first"
        )));
    }
    sqlx::query(
        "INSERT INTO core.domains (project_id, hostname, token, vouched, created_by, proven_at)
         VALUES ($1, $2, $3, $4, $5, CASE WHEN $4 THEN now() END)
         ON CONFLICT (project_id, hostname) DO UPDATE
            SET vouched = true, proven_at = now(), let_go_at = NULL, problem = NULL,
                next_check_at = now()",
    )
    .bind(project_id)
    .bind(&hostname)
    .bind(Uuid::new_v4().simple().to_string())
    .bind(vouched)
    .bind(who)
    .execute(&mut *tx)
    .await?;
    if vouched {
        sqlx::query("INSERT INTO core.project_hostnames (hostname, project_id) VALUES ($1, $2)")
            .bind(&hostname)
            .bind(project_id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    tracing::info!(%slug, %hostname, vouched, "domain added");
    if vouched {
        state.reload_or_log().await;
    }
    look(state, project_id, &hostname).await?;
    get(state, slug, &hostname).await
}

/// Look at a domain's records now, because someone asked.
pub async fn check_now(state: &GatewayState, slug: &str, hostname: &str) -> Result<ProjectDomain> {
    let hostname = clean(hostname);
    let project_id = projects::id_for_slug(&state.db, slug).await?;
    adopt(state).await?;
    let Some(row) = one(state, project_id, &hostname).await? else {
        // Floor's own address has no records to look at.
        return get(state, slug, &hostname).await;
    };
    let now = OffsetDateTime::now_utc();
    if row.checked_at.is_none_or(|t| now - t >= ASK_EVERY) {
        if row.next_check_at.is_none() {
            sqlx::query(
                "UPDATE core.domains SET waiting_since = now()
                  WHERE project_id = $1 AND hostname = $2",
            )
            .bind(project_id)
            .bind(&hostname)
            .execute(&state.db)
            .await?;
        }
        state.domains.forget_server().await;
        look(state, project_id, &hostname).await?;
        // It may point here since before, with a certificate that failed: ask again. The orders
        // are counted, so asking often gets nobody more of them.
        if let Some(r) = one(state, project_id, &hostname).await?
            && r.proven_at.is_some()
            && r.points_here()
        {
            certs::retry_now(state, std::slice::from_ref(&hostname)).await?;
        }
    }
    get(state, slug, &hostname).await
}

/// Take a domain off a project: nothing of the project's answers there any more.
pub async fn remove(state: &GatewayState, slug: &str, hostname: &str) -> Result<()> {
    let hostname = clean(hostname);
    let project = projects::get(&state.db, slug).await?;
    if floors_address(state, &project.slug, &hostname) {
        return Err(Error::invalid(format!(
            "{hostname} is the address Floor gives {slug}; it stays with the project"
        )));
    }
    let mut tx = state.db.begin().await?;
    let listed = sqlx::query("DELETE FROM core.domains WHERE project_id = $1 AND hostname = $2")
        .bind(project.id)
        .bind(&hostname)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    let had = sqlx::query(
        "DELETE FROM core.project_hostnames
          WHERE project_id = $1 AND hostname = $2 AND NOT from_floor",
    )
    .bind(project.id)
    .bind(&hostname)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if listed + had == 0 {
        return Err(Error::not_found(format!("{slug} has no domain {hostname}")));
    }
    tx.commit().await?;
    tracing::info!(%slug, %hostname, "domain removed");
    state.reload_or_log().await;
    Ok(())
}

/// Whether `hostname` is the project's address on Floor's domain.
fn floors_address(state: &GatewayState, slug: &str, hostname: &str) -> bool {
    let domain = state.config.projects_domain.as_ref();
    domain.is_some_and(|d| d.address(slug) == hostname)
}

/// Look at one domain's records: take the proof when it's there, and see where it points.
async fn look(state: &GatewayState, project_id: Uuid, hostname: &str) -> Result<()> {
    let Some(row) = one(state, project_id, hostname).await? else {
        return Ok(());
    };
    let compares = state.config.compares_dns();
    let now = OffsetDateTime::now_utc();
    if row.vouched && !compares {
        // Nothing to prove, and DNS decides nothing here.
        sqlx::query(
            "UPDATE core.domains SET checked_at = now(), next_check_at = now() + interval '1 day'
              WHERE project_id = $1 AND hostname = $2",
        )
        .bind(project_id)
        .bind(hostname)
        .execute(&state.db)
        .await?;
        return Ok(());
    }
    let (mut check, _) = state.domains.check(state, hostname).await;
    // A look that failed says nothing about where it points now: go by the last one.
    let failed = check.error.is_some();
    if failed && let Some(Json(last)) = &row.dns {
        check = DomainCheck {
            error: check.error,
            checked_at: check.checked_at,
            ..last.clone()
        };
    }
    let here = connected(check.state);

    let mut proven = row.proven_at.is_some();
    let mut problem = None;
    if !proven {
        let name = row.proof_name();
        let asked = tokio::time::timeout(
            Duration::from_secs(15),
            state.names().txt(&name, &check.nameservers),
        )
        .await
        .unwrap_or_else(|_| Err("DNS didn't answer in 15 seconds".into()));
        match asked {
            Ok(found) => {
                let value = row.proof_value();
                let ours = |t: &String| t.trim().trim_matches('"') == value;
                if found.iter().any(ours) {
                    if row.let_go_at.is_some() && compares && (failed || !here) {
                        // Its old proof is still there: what's missing is that it points here.
                    } else if prove(state, project_id, hostname).await? {
                        proven = true;
                    } else {
                        problem = Some(format!(
                            "Its proof is there, but another project on Floor has {hostname}. Remove it from that project first."
                        ));
                    }
                } else if found.iter().any(|t| t.contains(PROOF_PREFIX)) {
                    problem = Some(format!(
                        "The TXT record at {name} holds another value. Replace it with the one below."
                    ));
                }
            }
            Err(e) => {
                tracing::debug!(%hostname, error = %e, "looking for a domain's proof failed");
                problem = Some(
                    "Floor couldn't look the TXT record up just now; it tries again shortly."
                        .into(),
                );
            }
        }
    }

    let waited = now - row.waiting_since;
    let next = if proven && here {
        Some(now + CONNECTED_EVERY)
    } else if waited < time::Duration::hours(1) {
        Some(now + SOON)
    } else if proven || waited < GIVE_UP {
        Some(now + LATER)
    } else {
        None
    };
    // Where DNS isn't compared, a domain is never away.
    let away = proven && compares && !here;
    sqlx::query(
        "UPDATE core.domains
            SET dns = $3, problem = $4, checked_at = $5, next_check_at = $6,
                connected_at = CASE WHEN $7 AND proven_at IS NOT NULL
                                    THEN coalesce(connected_at, $5) ELSE connected_at END,
                away_since = CASE WHEN $9 THEN away_since
                                  WHEN $8 THEN coalesce(away_since, $5) END,
                warned_at = CASE WHEN $9 OR $8 THEN warned_at END
          WHERE project_id = $1 AND hostname = $2",
    )
    .bind(project_id)
    .bind(hostname)
    .bind(Json(&check))
    .bind(problem)
    .bind(now)
    .bind(next)
    .bind(here && !failed)
    .bind(away)
    .bind(failed)
    .execute(&state.db)
    .await?;
    // It just came to point here, or was just proven: its certificate needn't wait for the next
    // round.
    if proven && here && !(row.proven_at.is_some() && row.points_here()) {
        certs::retry_now(state, &[hostname.to_owned()]).await?;
    }
    Ok(())
}

/// Its proof is there: the hostname is the project's. False when another project has it.
async fn prove(state: &GatewayState, project_id: Uuid, hostname: &str) -> Result<bool> {
    let mut tx = state.db.begin().await?;
    // Removed while Floor looked: nothing to prove any more.
    let still: Option<bool> = sqlx::query_scalar(
        "SELECT true FROM core.domains WHERE project_id = $1 AND hostname = $2 FOR UPDATE",
    )
    .bind(project_id)
    .bind(hostname)
    .fetch_optional(&mut *tx)
    .await?;
    if still.is_none() {
        return Ok(false);
    }
    sqlx::query(
        "INSERT INTO core.project_hostnames (hostname, project_id) VALUES ($1, $2)
         ON CONFLICT (hostname) DO NOTHING",
    )
    .bind(hostname)
    .bind(project_id)
    .execute(&mut *tx)
    .await?;
    let owner: Option<Uuid> =
        sqlx::query_scalar("SELECT project_id FROM core.project_hostnames WHERE hostname = $1")
            .bind(hostname)
            .fetch_optional(&mut *tx)
            .await?;
    if owner != Some(project_id) {
        return Ok(false);
    }
    // One that had it before, and lost the hostname some other way.
    sqlx::query("DELETE FROM core.domains WHERE hostname = $1 AND project_id <> $2 AND proven_at IS NOT NULL")
        .bind(hostname)
        .bind(project_id)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE core.domains SET proven_at = now(), let_go_at = NULL, away_since = NULL,
                warned_at = NULL, waiting_since = now()
          WHERE project_id = $1 AND hostname = $2",
    )
    .bind(project_id)
    .bind(hostname)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    tracing::info!(%hostname, "domain proven");
    state.reload_or_log().await;
    Ok(true)
}

/// Keep `core.domains` in step with hostnames that come and go another way: Floor's admins
/// put them on projects directly, and did before there was a list.
async fn adopt(state: &GatewayState) -> Result<()> {
    sqlx::query(
        "DELETE FROM core.domains d
          WHERE d.proven_at IS NOT NULL
            AND NOT EXISTS (SELECT 1 FROM core.project_hostnames h
                             WHERE h.hostname = d.hostname AND h.project_id = d.project_id)",
    )
    .execute(&state.db)
    .await?;
    let without: Vec<(String, Uuid, String)> = sqlx::query_as(
        "SELECT h.hostname, h.project_id, p.slug
           FROM core.project_hostnames h JOIN core.projects p ON p.id = h.project_id
          WHERE NOT h.from_floor
            AND NOT EXISTS (SELECT 1 FROM core.domains d
                             WHERE d.hostname = h.hostname AND d.project_id = h.project_id
                               AND d.proven_at IS NOT NULL)",
    )
    .fetch_all(&state.db)
    .await?;
    for (hostname, project_id, slug) in without {
        let covered = |w: &String| crate::dns::covers(w, &hostname);
        if floors_address(state, &slug, &hostname) || state.config.wildcards.iter().any(covered) {
            continue;
        }
        sqlx::query(
            "INSERT INTO core.domains (project_id, hostname, token, vouched, proven_at)
             SELECT $1, $2, $3, true, now()
              WHERE EXISTS (SELECT 1 FROM core.project_hostnames
                             WHERE hostname = $2 AND project_id = $1)
             ON CONFLICT (project_id, hostname) DO UPDATE
                SET vouched = true, proven_at = now(), let_go_at = NULL, problem = NULL,
                    next_check_at = now()
              WHERE core.domains.proven_at IS NULL",
        )
        .bind(project_id)
        .bind(&hostname)
        .bind(Uuid::new_v4().simple().to_string())
        .execute(&state.db)
        .await?;
    }
    Ok(())
}

/// Check what's due, warn about domains that stopped pointing here, and let go of those that
/// were warned about. Floord runs it every 30 seconds.
pub async fn run_due(state: &GatewayState) -> Result<()> {
    adopt(state).await?;
    let due: Vec<(Uuid, String)> = sqlx::query_as(
        "SELECT project_id, hostname FROM core.domains WHERE next_check_at <= now()
          ORDER BY next_check_at LIMIT 200",
    )
    .fetch_all(&state.db)
    .await?;
    for chunk in due.chunks(8) {
        let mut set = tokio::task::JoinSet::new();
        for (project, hostname) in chunk {
            let (s, project, hostname) = (state.clone(), *project, hostname.clone());
            set.spawn(async move {
                if let Err(e) = look(&s, project, &hostname).await {
                    tracing::warn!(%hostname, error = %e, "checking a domain failed");
                }
            });
        }
        while set.join_next().await.is_some() {}
    }
    warn_and_let_go(state).await
}

async fn warn_and_let_go(state: &GatewayState) -> Result<()> {
    let away: Vec<Row> = sqlx::query_as(select_rows!(
        "WHERE d.away_since IS NOT NULL AND d.proven_at IS NOT NULL AND NOT d.vouched"
    ))
    .fetch_all(&state.db)
    .await?;
    let now = OffsetDateTime::now_utc();
    for mut r in away {
        let Some(since) = r.away_since else { continue };
        // Someone still setting it up hears only shortly before the end.
        let patience = match r.connected_at {
            Some(_) => WARN_AFTER,
            None => LET_GO - WARN_BEFORE,
        };
        let news = |lets_go_at| DomainNews {
            project: r.slug.clone(),
            hostname: r.hostname.clone(),
            added_by: r.created_by.clone(),
            lets_go_at,
        };
        let news = if r.warned_at.is_none() {
            if now - since < patience {
                continue;
            }
            sqlx::query(
                "UPDATE core.domains SET warned_at = $3 WHERE project_id = $1 AND hostname = $2",
            )
            .bind(r.project_id)
            .bind(&r.hostname)
            .bind(now)
            .execute(&state.db)
            .await?;
            r.warned_at = Some(now);
            DomainNews {
                lets_go_at: r.lets_go_at(),
                ..news(None)
            }
        } else if r.lets_go_at().is_some_and(|t| t <= now) {
            if !let_go(state, &r).await? {
                continue;
            }
            news(None)
        } else {
            continue;
        };
        tracing::info!(project = %r.slug, hostname = %r.hostname, let_go = news.lets_go_at.is_none(), "a domain doesn't point here");
        if let Some(tell) = state.domain_news() {
            tell(news).await;
        }
    }
    Ok(())
}

/// The hostname isn't the project's any more. It stays on the project's list, and comes back once
/// it points here again. False when it did meanwhile.
async fn let_go(state: &GatewayState, r: &Row) -> Result<bool> {
    let mut tx = state.db.begin().await?;
    let gone = sqlx::query(
        "UPDATE core.domains
            SET proven_at = NULL, let_go_at = now(), away_since = NULL, warned_at = NULL,
                waiting_since = now(), next_check_at = now()
          WHERE project_id = $1 AND hostname = $2 AND away_since IS NOT NULL",
    )
    .bind(r.project_id)
    .bind(&r.hostname)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if gone == 0 {
        return Ok(false);
    }
    sqlx::query("DELETE FROM core.project_hostnames WHERE project_id = $1 AND hostname = $2")
        .bind(r.project_id)
        .bind(&r.hostname)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    state.reload_or_log().await;
    Ok(true)
}

pub(crate) fn spawn(state: GatewayState) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(30));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            if let Err(e) = run_due(&state).await {
                tracing::warn!(error = %e, "checking customers' domains failed");
            }
        }
    });
}

#[derive(Debug, Clone, Default, sqlx::FromRow)]
struct Cert {
    hostname: String,
    not_after: Option<OffsetDateTime>,
    last_error: Option<String>,
}

/// A project's hostnames and how far each is: Floor's address first, then in the order they
/// were added.
pub async fn list(state: &GatewayState, slug: &str) -> Result<ProjectDomains> {
    adopt(state).await?;
    let project = projects::get(&state.db, slug).await?;
    let rows: Vec<Row> = sqlx::query_as(select_rows!(
        "WHERE d.project_id = $1 ORDER BY d.created_at, d.hostname"
    ))
    .bind(project.id)
    .fetch_all(&state.db)
    .await?;
    let names: Vec<&str> = rows
        .iter()
        .map(|r| r.hostname.as_str())
        .chain(project.hostnames.iter().map(String::as_str))
        .collect();
    let certs: Vec<Cert> = sqlx::query_as(
        "SELECT hostname, not_after, last_error FROM gateway.certificates WHERE hostname = ANY($1)",
    )
    .bind(&names)
    .fetch_all(&state.db)
    .await?;
    let certs: HashMap<String, Cert> = certs.into_iter().map(|c| (c.hostname.clone(), c)).collect();
    let answers = state.table().hostnames();
    let see = |hostname: &str| Seen {
        cert: certs.get(hostname).cloned().unwrap_or_default(),
        served: answers.iter().any(|h| h == hostname),
        has_certificate: state.certs.has(hostname),
    };
    let floors = project
        .hostnames
        .iter()
        .filter(|h| !rows.iter().any(|r| r.hostname == **h))
        .map(|h| floors(h, &see(h)));
    let own = rows
        .iter()
        .map(|r| view(r, &see(&r.hostname), state.config.compares_dns()));
    Ok(ProjectDomains {
        domains: floors.chain(own).collect(),
        limit: LIMIT,
        may_change: false,
    })
}

async fn get(state: &GatewayState, slug: &str, hostname: &str) -> Result<ProjectDomain> {
    list(state, slug)
        .await?
        .domains
        .into_iter()
        .find(|d| d.hostname == hostname)
        .ok_or_else(|| Error::not_found(format!("{slug} has no domain {hostname}")))
}

/// What the gateway knows of a hostname.
struct Seen {
    cert: Cert,
    /// Something of the project's (or Floor for it) answers there.
    served: bool,
    has_certificate: bool,
}

impl Seen {
    /// For one that's the project's and points here.
    fn state(&self) -> ProjectDomainState {
        if !self.served {
            ProjectDomainState::Ready
        } else if self.has_certificate
            && self
                .cert
                .not_after
                .is_none_or(|t| t > OffsetDateTime::now_utc())
        {
            ProjectDomainState::Live
        } else if self.cert.last_error.is_some() {
            ProjectDomainState::CertificateFailed
        } else {
            ProjectDomainState::GettingCertificate
        }
    }

    fn certificate_error(&self) -> Option<String> {
        self.cert
            .last_error
            .as_deref()
            .filter(|_| self.served)
            .map(certs::explain)
    }
}

/// What to say of one that's the project's and points here.
fn says(state: ProjectDomainState, hostname: &str) -> String {
    match state {
        ProjectDomainState::Live => format!("Visitors reach the project at https://{hostname}."),
        ProjectDomainState::Ready => format!(
            "It's connected. Nothing answers there yet: name {hostname} in floor.toml and deploy."
        ),
        ProjectDomainState::CertificateFailed => {
            "It points here, but its certificate couldn't be made. Floor keeps trying.".into()
        }
        _ => {
            "It points here. Floor is getting its certificate, which takes a minute or two.".into()
        }
    }
}

fn floors(hostname: &str, seen: &Seen) -> ProjectDomain {
    let state = seen.state();
    ProjectDomain {
        hostname: hostname.to_owned(),
        state,
        message: match state {
            ProjectDomainState::Ready => {
                "The project's address on Floor. Its first deploy answers here.".into()
            }
            s => says(s, hostname),
        },
        from_floor: true,
        proof: None,
        proof_name: None,
        dns: None,
        certificate_error: seen.certificate_error(),
        certificate_expires_at: seen.cert.not_after,
        lets_go_at: None,
        checking: false,
        checked_at: None,
        added_by: None,
        added_at: None,
    }
}

fn view(r: &Row, seen: &Seen, compares: bool) -> ProjectDomain {
    let dns = r.dns.as_ref().map(|d| d.0.clone());
    let here = !compares || r.points_here();
    let state = if r.proven_at.is_none() {
        if r.let_go_at.is_some() {
            ProjectDomainState::LetGo
        } else {
            ProjectDomainState::NeedsProof
        }
    } else if here {
        seen.state()
    } else if r.connected_at.is_some() {
        ProjectDomainState::Away
    } else {
        ProjectDomainState::NeedsDns
    };
    let (host, proof_name) = (&r.hostname, r.proof_name());
    let stopped = r.next_check_at.is_none();
    let message = match state {
        _ if r.problem.is_some() => r.problem.clone().unwrap_or_default(),
        ProjectDomainState::NeedsProof if stopped => format!(
            "Floor found no proof at {proof_name} in 3 days and stopped looking. Add the records below, then check again."
        ),
        ProjectDomainState::NeedsProof => {
            "Add the records below where the domain's DNS is managed. Floor looks for them every few minutes."
                .into()
        }
        ProjectDomainState::LetGo => format!(
            "Floor let {host} go because it stopped pointing here. Point it here again and it comes back."
        ),
        ProjectDomainState::Away if r.vouched => {
            dns.as_ref().map(|d| d.message.clone()).unwrap_or_default()
        }
        ProjectDomainState::Away => format!(
            "{host} doesn't point at Floor any more, so visitors don't reach the project there. Put its record back, or Floor lets it go."
        ),
        ProjectDomainState::NeedsDns => dns.as_ref().map_or_else(
            || "Floor hasn't looked at its records yet.".into(),
            |d| d.message.clone(),
        ),
        s => says(s, host),
    };
    let unproven = r.proven_at.is_none();
    let zone = dns.as_ref().and_then(|d| d.zone.clone());
    let relative = zone
        .and_then(|z| proof_name.strip_suffix(&format!(".{z}")).map(str::to_owned))
        .unwrap_or_else(|| proof_name.clone());
    ProjectDomain {
        hostname: host.clone(),
        state,
        message,
        from_floor: false,
        proof: unproven.then(|| rec("TXT", &relative, r.proof_value())),
        proof_name: unproven.then_some(proof_name),
        dns: dns.filter(|_| compares),
        certificate_error: seen.certificate_error().filter(|_| !unproven),
        certificate_expires_at: seen.cert.not_after.filter(|_| !unproven),
        lets_go_at: r.lets_go_at().filter(|_| state == ProjectDomainState::Away),
        checking: !stopped,
        checked_at: r.checked_at,
        added_by: Some(r.created_by.clone()).filter(|w| !w.is_empty()),
        added_at: Some(r.created_at),
    }
}

/// The TXT record a hostname on the project's list still waits for, as a deploy says it: its name
/// and value.
pub async fn missing_proof(
    db: &sqlx::PgPool,
    project_id: Uuid,
    hostname: &str,
) -> Result<Option<(String, String)>> {
    let token: Option<String> = sqlx::query_scalar(
        "SELECT token FROM core.domains
          WHERE project_id = $1 AND hostname = $2 AND proven_at IS NULL",
    )
    .bind(project_id)
    .bind(hostname)
    .fetch_optional(db)
    .await?;
    Ok(token.map(|t| {
        (
            format!("{PROOF_NAME}.{hostname}"),
            format!("{PROOF_PREFIX}{t}"),
        )
    }))
}

/// For the metrics alerts go by: (project, hostname) of each project's domain whose certificate
/// can't be had or renewed, and of each that stopped pointing here.
pub async fn troubled(db: &sqlx::PgPool) -> Result<(Vec<(String, String)>, Vec<(String, String)>)> {
    // Renewal starts 30 days before the end: one that failed for 9 of them needs someone.
    let failing = sqlx::query_as(
        "SELECT p.slug, c.hostname
           FROM gateway.certificates c
           JOIN core.project_hostnames h ON h.hostname = c.hostname
           JOIN core.projects p ON p.id = h.project_id
          WHERE c.last_error IS NOT NULL
            AND CASE WHEN c.chain_pem IS NULL THEN c.attempts >= 3
                     ELSE c.not_after < now() + interval '21 days' END",
    )
    .fetch_all(db)
    .await?;
    let away = sqlx::query_as(
        "SELECT p.slug, d.hostname FROM core.domains d JOIN core.projects p ON p.id = d.project_id
          WHERE d.away_since IS NOT NULL AND d.connected_at IS NOT NULL
            AND d.proven_at IS NOT NULL AND NOT d.vouched",
    )
    .fetch_all(db)
    .await?;
    Ok((failing, away))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostnames_as_people_paste_them() {
        for raw in [
            "app.example.com",
            " https://App.Example.com/login ",
            "app.example.com.",
        ] {
            assert_eq!(normalize(raw).unwrap(), "app.example.com", "{raw}");
        }
        for bad in [
            "example",
            "203.0.113.4",
            "*.example.com",
            "a b.example.com",
            "",
        ] {
            assert!(normalize(bad).is_err(), "{bad}");
        }
    }
}
