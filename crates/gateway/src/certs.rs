//! TLS certificates: one per routed hostname, issued by an ACME certificate authority (Let's
//! Encrypt) over HTTP-01, or self-signed in development. Stored in `gateway.certificates` with
//! the private key sealed; renewed 30 days before expiry; failures retried with backoff.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use floor::api::{Certificate, CertificateStatus};
use floor_core::crypto::Sealed;
use floor_core::{Error, Result};
use instant_acme::{
    Account, AccountCredentials, AuthorizationStatus, ChallengeType, Identifier, NewAccount,
    NewOrder, OrderStatus, RetryPolicy,
};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use rustls::server::{ClientHello, ResolvesServerCert};
use rustls::sign::CertifiedKey;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::GatewayState;

/// Renew this long before expiry.
const RENEW_BEFORE: time::Duration = time::Duration::days(30);
/// Waits after the 1st, 2nd, … failure: 5 min, 30 min, 2 h, 6 h, then daily. Let's Encrypt
/// allows 5 failed validations per hostname per hour.
const BACKOFF_MINUTES: [i64; 5] = [5, 30, 120, 360, 1440];
pub(crate) const SELF_SIGNED: &str = "self-signed (development)";

/// The certificates served, by hostname; rustls asks it during each handshake.
pub(crate) struct CertStore {
    map: RwLock<HashMap<String, Arc<CertifiedKey>>>,
    provider: Arc<CryptoProvider>,
}

impl std::fmt::Debug for CertStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CertStore(..)")
    }
}

impl CertStore {
    pub fn new(provider: Arc<CryptoProvider>) -> Self {
        Self {
            map: RwLock::default(),
            provider,
        }
    }

    /// The hostname's own certificate, else a wildcard one level up (`*.preview.example.com`).
    pub fn get(&self, host: &str) -> Option<Arc<CertifiedKey>> {
        let map = self.map.read().expect("certs lock");
        map.get(host).cloned().or_else(|| {
            let (_, parent) = host.split_once('.')?;
            map.get(&format!("*.{parent}")).cloned()
        })
    }

    pub fn has(&self, host: &str) -> bool {
        self.get(host).is_some()
    }

    fn insert(&self, host: &str, chain_pem: &str, key_pem: &str) -> anyhow::Result<()> {
        let key = certified_key(&self.provider, chain_pem, key_pem)?;
        self.map
            .write()
            .expect("certs lock")
            .insert(host.to_owned(), Arc::new(key));
        Ok(())
    }
}

impl ResolvesServerCert for CertStore {
    fn resolve(&self, hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        let name = hello
            .server_name()?
            .trim_end_matches('.')
            .to_ascii_lowercase();
        self.get(&name)
    }
}

fn certified_key(
    provider: &CryptoProvider,
    chain_pem: &str,
    key_pem: &str,
) -> anyhow::Result<CertifiedKey> {
    let chain = CertificateDer::pem_slice_iter(chain_pem.as_bytes())
        .collect::<std::result::Result<Vec<_>, _>>()?;
    anyhow::ensure!(!chain.is_empty(), "no certificate in the chain");
    let key = PrivateKeyDer::from_pem_slice(key_pem.as_bytes())?;
    let signing = provider.key_provider.load_private_key(key)?;
    Ok(CertifiedKey::new(chain, signing))
}

fn seal_name(hostname: &str) -> String {
    format!("certificate:{hostname}")
}

/// Facts read from the leaf certificate.
struct Leaf {
    not_before: OffsetDateTime,
    not_after: OffsetDateTime,
    issuer: String,
}

fn leaf_facts(chain_pem: &str) -> anyhow::Result<Leaf> {
    let der = CertificateDer::pem_slice_iter(chain_pem.as_bytes())
        .next()
        .ok_or_else(|| anyhow::anyhow!("no certificate in the chain"))??;
    let (_, cert) = x509_parser::parse_x509_certificate(&der)
        .map_err(|e| anyhow::anyhow!("parsing the certificate: {e}"))?;
    let issuer = cert
        .issuer()
        .iter_organization()
        .next()
        .or_else(|| cert.issuer().iter_common_name().next())
        .and_then(|a| a.as_str().ok())
        .unwrap_or("unknown")
        .to_owned();
    Ok(Leaf {
        not_before: OffsetDateTime::from_unix_timestamp(cert.validity().not_before.timestamp())?,
        not_after: OffsetDateTime::from_unix_timestamp(cert.validity().not_after.timestamp())?,
        issuer,
    })
}

#[derive(sqlx::FromRow)]
struct StoredRow {
    hostname: String,
    chain_pem: String,
    key_id: i16,
    key_sealed: Vec<u8>,
}

/// Load every issued certificate into the store.
pub(crate) async fn load_all(state: &GatewayState) -> anyhow::Result<()> {
    let rows: Vec<StoredRow> = sqlx::query_as(
        "SELECT hostname, chain_pem, key_id, key_sealed FROM gateway.certificates
          WHERE chain_pem IS NOT NULL AND key_sealed IS NOT NULL",
    )
    .fetch_all(&state.db)
    .await?;
    for r in rows {
        let key = state.secrets.open(
            Uuid::nil(),
            &seal_name(&r.hostname),
            &Sealed {
                key_id: r.key_id,
                bytes: r.key_sealed,
            },
        );
        let loaded = key.and_then(|k| {
            state
                .certs
                .insert(&r.hostname, &r.chain_pem, std::str::from_utf8(&k)?)
        });
        if let Err(e) = loaded {
            tracing::warn!(hostname = %r.hostname, error = %e, "can't load stored certificate");
        }
    }
    Ok(())
}

/// Make sure every routed hostname has a certificate row (new ones start pending).
pub(crate) async fn ensure_rows(state: &GatewayState, hostnames: &[String]) -> anyhow::Result<()> {
    if hostnames.is_empty() {
        return Ok(());
    }
    sqlx::query(
        "INSERT INTO gateway.certificates (hostname) SELECT unnest($1::text[])
         ON CONFLICT (hostname) DO NOTHING",
    )
    .bind(hostnames)
    .execute(&state.db)
    .await?;
    Ok(())
}

pub(crate) fn spawn(state: GatewayState) {
    tokio::spawn(async move {
        loop {
            // In its own task, so a panic is logged and the worker keeps going.
            let s = state.clone();
            match tokio::spawn(async move { run_due(&s).await }).await {
                Ok(Ok(())) => {}
                Ok(Err(e)) => tracing::warn!(error = %e, "certificate check failed"),
                Err(e) => tracing::error!(error = %e, "certificate check panicked"),
            }
            tokio::select! {
                () = state.wake.notified() => {}
                () = tokio::time::sleep(Duration::from_secs(60)) => {}
            }
        }
    });
}

/// The certificates to hold: the wildcards that can be issued, and every routed hostname that
/// none of them covers.
pub(crate) fn wanted(state: &GatewayState) -> Vec<String> {
    let issuable = state.config.acme.as_ref().is_none_or(|a| a.dns.is_some());
    let wilds: &[String] = if issuable {
        &state.config.wildcards
    } else {
        &[]
    };
    let mut out: Vec<String> = state
        .table()
        .hostnames()
        .into_iter()
        .filter(|h| !wilds.iter().any(|w| crate::dns::covers(w, h)))
        .collect();
    out.extend(wilds.iter().cloned());
    out
}

/// Issue or renew the certificates that are due, a few at a time.
pub async fn run_due(state: &GatewayState) -> anyhow::Result<()> {
    let hostnames = wanted(state);
    ensure_rows(state, &hostnames).await?;
    let due: Vec<String> = sqlx::query_scalar(
        "SELECT hostname FROM gateway.certificates
          WHERE hostname = ANY($1) AND next_attempt_at <= now()
          ORDER BY next_attempt_at LIMIT 5",
    )
    .bind(&hostnames)
    .fetch_all(&state.db)
    .await?;
    for hostname in due {
        if state.config.acme.is_some() && over_limit(state, &hostname).await? {
            tracing::info!(%hostname, "its team asked for many certificates lately; this one waits");
            put_off(state, &hostname).await?;
        } else if crate::domains::ready_for_certificate(state, &hostname).await {
            issue(state, &hostname).await?;
        } else {
            wait_for_dns(state, &hostname).await?;
        }
    }
    Ok(())
}

/// Certificates one team may ask for in 3 hours. Let's Encrypt gives all of Floor 300.
const TEAM_ORDERS: i64 = 30;
/// And for one hostname in an hour. Let's Encrypt allows 5 failed ones.
const HOSTNAME_ORDERS: i64 = 4;

/// Whether the project's team, or this hostname of its, has asked for as many certificates as it
/// may for now. Floor's own hostnames, and its own team's, aren't counted.
async fn over_limit(state: &GatewayState, hostname: &str) -> anyhow::Result<bool> {
    let over: Option<bool> = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM gateway.certificate_orders o
                  WHERE o.org_id = p.org_id AND o.at > now() - interval '3 hours') >= $2
             OR (SELECT count(*) FROM gateway.certificate_orders o
                  WHERE o.hostname = $1 AND o.at > now() - interval '1 hour') >= $3
           FROM core.project_hostnames h
           JOIN core.projects p ON p.id = h.project_id
           JOIN identity.orgs t ON t.id = p.org_id AND t.slug <> 'floor'
          WHERE h.hostname = $1",
    )
    .bind(hostname)
    .bind(TEAM_ORDERS)
    .bind(HOSTNAME_ORDERS)
    .fetch_optional(&state.db)
    .await?;
    Ok(over.unwrap_or(false))
}

async fn put_off(state: &GatewayState, hostname: &str) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE gateway.certificates
            SET next_attempt_at = now() + interval '15 minutes', updated_at = now()
          WHERE hostname = $1",
    )
    .bind(hostname)
    .execute(&state.db)
    .await?;
    Ok(())
}

/// Note an order, for [`over_limit`].
async fn count_order(state: &GatewayState, hostname: &str) -> anyhow::Result<()> {
    sqlx::query("DELETE FROM gateway.certificate_orders WHERE at < now() - interval '1 day'")
        .execute(&state.db)
        .await?;
    sqlx::query(
        "INSERT INTO gateway.certificate_orders (org_id, hostname)
         SELECT p.org_id, $1 FROM core.project_hostnames h
           JOIN core.projects p ON p.id = h.project_id WHERE h.hostname = $1",
    )
    .bind(hostname)
    .execute(&state.db)
    .await?;
    Ok(())
}

/// The address doesn't point here yet: don't ask the certificate authority (it would fail and
/// count against its limits). The DNS checker asks again as soon as it does; until then look
/// every few minutes. A certificate never issued isn't failing, it's waiting.
async fn wait_for_dns(state: &GatewayState, hostname: &str) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE gateway.certificates
            SET next_attempt_at = now() + interval '5 minutes',
                status = CASE WHEN chain_pem IS NULL THEN 'pending' ELSE status END,
                attempts = CASE WHEN chain_pem IS NULL THEN 0 ELSE attempts END,
                last_error = CASE WHEN chain_pem IS NULL THEN NULL ELSE last_error END,
                updated_at = now()
          WHERE hostname = $1",
    )
    .bind(hostname)
    .execute(&state.db)
    .await?;
    Ok(())
}

/// These addresses now point here: request their certificates at once, with a fresh backoff,
/// unless they hold a working one.
pub(crate) async fn retry_now(state: &GatewayState, hostnames: &[String]) -> anyhow::Result<()> {
    let done = sqlx::query(
        "UPDATE gateway.certificates
            SET next_attempt_at = now(), attempts = 0, updated_at = now()
          WHERE hostname = ANY($1) AND (status <> 'active' OR last_error IS NOT NULL)
            AND next_attempt_at > now()",
    )
    .bind(hostnames)
    .execute(&state.db)
    .await?;
    if done.rows_affected() > 0 {
        state.wake.notify_one();
    }
    Ok(())
}

/// The certificate authority's error in plain words, with what to do. The raw message stays in
/// `last_error` for the details.
pub fn explain(raw: &str) -> String {
    let r = raw.to_ascii_lowercase();
    let has = |needles: &[&str]| needles.iter().any(|n| r.contains(n));
    if has(&["caa record", ":caa", "caa "]) {
        "The domain's CAA records don't allow Let's Encrypt. Add a CAA record 0 issue \"letsencrypt.org\", or remove the CAA records."
            .into()
    } else if has(&["ratelimited", "rate limit", "too many"]) {
        "Let's Encrypt's rate limit for this domain was reached. Floor tries again later on its own."
            .into()
    } else if has(&["timeout during connect", "firewall"]) {
        "Let's Encrypt couldn't reach this server on port 80. Check that the address points here and that port 80 is open to the internet (a firewall or cloud security group may block it)."
            .into()
    } else if has(&["connection refused"]) {
        "Nothing answered on port 80 at the address the domain points to. Check that it points at this server."
            .into()
    } else if has(&[
        "nxdomain",
        "no valid a records",
        "no valid ip addresses",
        "dns problem",
    ]) {
        if has(&["servfail", "timeout"]) {
            "The domain's DNS servers didn't answer Let's Encrypt. Check the domain's nameservers at its registrar."
                .into()
        } else {
            "Let's Encrypt found no DNS records for this address. Add the record shown and try again."
                .into()
        }
    } else if has(&["invalid response", "404", "unauthorized", "incorrect"]) {
        "Let's Encrypt reached a server for this address, but not this one. Check the records point here and that no proxy or other server answers for it."
            .into()
    } else if has(&["tls", "certificate"]) && has(&["redirect"]) {
        "Port 80 redirects somewhere Let's Encrypt can't follow. Make sure plain HTTP for this address reaches this server."
            .into()
    } else if has(&["wildcard certificate needs"]) {
        "A wildcard certificate needs DNS access: set gateway.acme.dns in floord's config.".into()
    } else if has(&["calling", "connect", "error sending request", "dns error"]) {
        "Floor couldn't reach Let's Encrypt. Check this server's outbound internet access.".into()
    } else {
        "Let's Encrypt didn't issue a certificate. Floor tries again on its own; the details say why."
            .into()
    }
}

/// Request a certificate for `hostname` now and store the outcome.
pub(crate) async fn issue(state: &GatewayState, hostname: &str) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE gateway.certificates SET status = 'issuing', updated_at = now()
          WHERE hostname = $1 AND status <> 'active'",
    )
    .bind(hostname)
    .execute(&state.db)
    .await?;
    if state.config.acme.is_some() {
        count_order(state, hostname).await?;
    }
    let made = match &state.config.acme {
        Some(_) => match acme_issue(state, hostname).await {
            // The CA no longer knows the stored account (reset, or Pebble restarted): make a
            // new one and try once more.
            Err(e) if format!("{e:#}").contains("accountDoesNotExist") => {
                forget_account(state).await?;
                acme_issue(state, hostname).await
            }
            other => other,
        },
        None => self_signed(hostname),
    };
    let stored = match made {
        Ok((chain, key)) => store(state, hostname, &chain, &key).await,
        Err(e) => Err(e),
    };
    if let Err(e) = stored {
        let message = format!("{e:#}");
        tracing::warn!(%hostname, error = %message, "certificate not issued");
        sqlx::query(
            "UPDATE gateway.certificates
                SET status = CASE WHEN status = 'active' OR chain_pem IS NOT NULL
                                  THEN 'active' ELSE 'failed' END,
                    attempts = attempts + 1, last_error = $2,
                    next_attempt_at = now() + make_interval(mins => ($3::bigint[])[least(attempts + 1, 5)]::int),
                    updated_at = now()
              WHERE hostname = $1",
        )
        .bind(hostname)
        .bind(message)
        .bind(BACKOFF_MINUTES.as_slice())
        .execute(&state.db)
        .await?;
    }
    Ok(())
}

async fn store(state: &GatewayState, hostname: &str, chain: &str, key: &str) -> anyhow::Result<()> {
    let leaf = leaf_facts(chain)?;
    // Load first: a certificate rustls can't use must not replace a working one.
    state.certs.insert(hostname, chain, key)?;
    let sealed = state
        .secrets
        .seal(Uuid::nil(), &seal_name(hostname), key.as_bytes())?;
    let issuer = if state.config.acme.is_none() {
        SELF_SIGNED.to_owned()
    } else {
        leaf.issuer
    };
    sqlx::query(
        "UPDATE gateway.certificates
            SET status = 'active', issuer = $2, chain_pem = $3, key_id = $4, key_sealed = $5,
                not_before = $6, not_after = $7, attempts = 0, last_error = NULL,
                next_attempt_at = $8, issued_at = now(), updated_at = now()
          WHERE hostname = $1",
    )
    .bind(hostname)
    .bind(&issuer)
    .bind(chain)
    .bind(sealed.key_id)
    .bind(&sealed.bytes)
    .bind(leaf.not_before)
    .bind(leaf.not_after)
    .bind(leaf.not_after - RENEW_BEFORE)
    .execute(&state.db)
    .await?;
    tracing::info!(%hostname, %issuer, not_after = %leaf.not_after, "certificate issued");
    Ok(())
}

/// A 90-day self-signed certificate, for development and tests.
pub(crate) fn self_signed(hostname: &str) -> anyhow::Result<(String, String)> {
    let mut params = rcgen::CertificateParams::new(vec![hostname.to_owned()])?;
    let now = OffsetDateTime::now_utc();
    params.not_before = now - time::Duration::hours(1);
    params.not_after = now + time::Duration::days(90);
    params
        .distinguished_name
        .push(rcgen::DnType::CommonName, hostname);
    let key = rcgen::KeyPair::generate()?;
    let cert = params.self_signed(&key)?;
    Ok((cert.pem(), key.serialize_pem()))
}

/// The ACME account, created on first use and kept (sealed) in `gateway.acme_accounts`.
async fn account(state: &GatewayState) -> anyhow::Result<Account> {
    let acme = state.config.acme.as_ref().expect("acme configured");
    let mut cached = state.acme_account.lock().await;
    if let Some(a) = cached.as_ref() {
        return Ok(a.clone());
    }
    let builder = || match &acme.ca_pem {
        Some(path) => Account::builder_with_root(path),
        None => Account::builder(),
    };
    let stored: Option<(i16, Vec<u8>)> = sqlx::query_as(
        "SELECT key_id, credentials FROM gateway.acme_accounts WHERE directory = $1",
    )
    .bind(&acme.directory)
    .fetch_optional(&state.db)
    .await?;
    let name = format!("acme-account:{}", acme.directory);
    let account = match stored {
        Some((key_id, bytes)) => {
            let json = state
                .secrets
                .open(Uuid::nil(), &name, &Sealed { key_id, bytes })?;
            let credentials: AccountCredentials = serde_json::from_slice(&json)?;
            builder()?.from_credentials(credentials).await?
        }
        None => {
            let contact: Vec<&str> = acme.contact.iter().map(String::as_str).collect();
            let (account, credentials) = builder()?
                .create(
                    &NewAccount {
                        contact: &contact,
                        terms_of_service_agreed: true,
                        only_return_existing: false,
                    },
                    acme.directory.clone(),
                    None,
                )
                .await?;
            let sealed =
                state
                    .secrets
                    .seal(Uuid::nil(), &name, &serde_json::to_vec(&credentials)?)?;
            sqlx::query(
                "INSERT INTO gateway.acme_accounts (directory, key_id, credentials)
                 VALUES ($1, $2, $3) ON CONFLICT (directory) DO NOTHING",
            )
            .bind(&acme.directory)
            .bind(sealed.key_id)
            .bind(&sealed.bytes)
            .execute(&state.db)
            .await?;
            tracing::info!(directory = %acme.directory, "ACME account created");
            account
        }
    };
    *cached = Some(account.clone());
    Ok(account)
}

async fn forget_account(state: &GatewayState) -> anyhow::Result<()> {
    let acme = state.config.acme.as_ref().expect("acme configured");
    *state.acme_account.lock().await = None;
    sqlx::query("DELETE FROM gateway.acme_accounts WHERE directory = $1")
        .bind(&acme.directory)
        .execute(&state.db)
        .await?;
    tracing::warn!(directory = %acme.directory, "the ACME account is gone; making a new one");
    Ok(())
}

/// HTTP-01: the certificate authority fetches
/// `http://<hostname>/.well-known/acme-challenge/<token>` from the gateway's HTTP listener.
async fn acme_issue(state: &GatewayState, hostname: &str) -> anyhow::Result<(String, String)> {
    let account = account(state).await?;
    let ids = [Identifier::Dns(hostname.to_owned())];
    let mut order = account.new_order(&NewOrder::new(&ids)).await?;
    let mut tokens = Vec::new();
    let mut placed = Vec::new();
    // A wildcard can only be proven over DNS.
    let dns = hostname
        .starts_with("*.")
        .then(|| state.config.acme.as_ref().and_then(|a| a.dns.clone()))
        .flatten();
    if hostname.starts_with("*.") && dns.is_none() {
        anyhow::bail!("a wildcard certificate needs gateway.acme.dns (DNS-01)");
    }
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()?;
    let result = async {
        {
            let mut authorizations = order.authorizations();
            while let Some(authz) = authorizations.next().await {
                let mut authz = authz?;
                match authz.status {
                    AuthorizationStatus::Pending => {}
                    AuthorizationStatus::Valid => continue,
                    other => anyhow::bail!("the authorization is {other:?}"),
                }
                if let Some(provider) = &dns {
                    let mut challenge = authz
                        .challenge(ChallengeType::Dns01)
                        .ok_or_else(|| anyhow::anyhow!("the CA offered no DNS-01 challenge"))?;
                    let name = crate::dns::challenge_name(hostname);
                    let value = challenge.key_authorization().dns_value();
                    placed.push(provider.place(&http, &name, &value).await?);
                    tokio::time::sleep(provider.settle()).await;
                    challenge.set_ready().await?;
                    continue;
                }
                let mut challenge = authz
                    .challenge(ChallengeType::Http01)
                    .ok_or_else(|| anyhow::anyhow!("the CA offered no HTTP-01 challenge"))?;
                state.challenges.lock().expect("challenges lock").insert(
                    challenge.token.clone(),
                    challenge.key_authorization().as_str().to_owned(),
                );
                tokens.push(challenge.token.clone());
                challenge.set_ready().await?;
            }
        }
        let retries = RetryPolicy::new()
            .initial_delay(Duration::from_secs(1))
            .backoff(1.5)
            .timeout(Duration::from_secs(90));
        match order.poll_ready(&retries).await? {
            OrderStatus::Ready => {}
            OrderStatus::Invalid => anyhow::bail!("{}", why_invalid(&mut order).await),
            other => anyhow::bail!("the order is {other:?} after 90 s"),
        }
        let key = order.finalize().await?;
        let chain = order.poll_certificate(&retries).await?;
        Ok((chain, key))
    }
    .await;
    if let Some(provider) = &dns {
        for p in placed {
            provider.remove(&http, p).await;
        }
    }
    let mut challenges = state.challenges.lock().expect("challenges lock");
    for t in tokens {
        challenges.remove(&t);
    }
    result
}

/// The certificate authority's reason, e.g. it couldn't fetch the challenge.
async fn why_invalid(order: &mut instant_acme::Order) -> String {
    let mut reasons = Vec::new();
    let mut authorizations = order.authorizations();
    while let Some(Ok(authz)) = authorizations.next().await {
        for c in &authz.challenges {
            if let Some(p) = &c.error {
                reasons.push(p.detail.clone().unwrap_or_else(|| format!("{p:?}")));
            }
        }
    }
    if reasons.is_empty() {
        "the certificate authority refused the order".into()
    } else {
        format!("validation failed: {}", reasons.join("; "))
    }
}

#[derive(sqlx::FromRow)]
struct CertRow {
    hostname: String,
    status: String,
    issuer: Option<String>,
    not_before: Option<OffsetDateTime>,
    not_after: Option<OffsetDateTime>,
    next_attempt_at: OffsetDateTime,
    attempts: i32,
    last_error: Option<String>,
    routes: i64,
}

pub async fn list(state: &GatewayState) -> Result<Vec<Certificate>> {
    let rows: Vec<CertRow> = sqlx::query_as(
        "SELECT c.hostname, c.status, c.issuer, c.not_before, c.not_after, c.next_attempt_at,
                c.attempts, c.last_error,
                (SELECT count(*) FROM gateway.routes r
                  WHERE r.hostname = c.hostname AND r.enabled) AS routes
           FROM gateway.certificates c
          ORDER BY c.hostname",
    )
    .fetch_all(&state.db)
    .await?;
    let now = OffsetDateTime::now_utc();
    Ok(rows
        .into_iter()
        .map(|r| Certificate {
            status: match r.status.as_str() {
                "active" if r.not_after.is_some_and(|t| t <= now) => CertificateStatus::Expired,
                "active" => CertificateStatus::Active,
                "issuing" => CertificateStatus::Issuing,
                "failed" => CertificateStatus::Failed,
                _ => CertificateStatus::Pending,
            },
            next_attempt_at: (r.routes > 0).then_some(r.next_attempt_at),
            hostname: r.hostname,
            issuer: r.issuer,
            not_before: r.not_before,
            not_after: r.not_after,
            attempts: r.attempts,
            error_summary: r.last_error.as_deref().map(explain),
            last_error: r.last_error,
            routes: r.routes,
        })
        .collect())
}

/// Ask for a new certificate now (renewal, or a retry after fixing DNS).
pub async fn renew(state: &GatewayState, hostname: &str) -> Result<()> {
    let done = sqlx::query(
        "UPDATE gateway.certificates SET next_attempt_at = now(), updated_at = now()
          WHERE hostname = $1",
    )
    .bind(hostname)
    .execute(&state.db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found(format!("no certificate for {hostname}")));
    }
    if !wanted(state).iter().any(|h| h == hostname) {
        return Err(Error::invalid(format!(
            "{hostname} has no enabled route (or a wildcard covers it), so it gets no certificate of its own"
        )));
    }
    state.wake.notify_one();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acme_errors_read_plainly() {
        let firewall = "validation failed: 18.138.97.107: Fetching http://sac.example.com/.well-known/acme-challenge/x: Timeout during connect (likely firewall problem)";
        assert!(explain(firewall).contains("port 80"));
        assert!(
            explain("validation failed: DNS problem: NXDOMAIN looking up A for sac.example.com")
                .contains("no DNS records")
        );
        assert!(
            explain("validation failed: DNS problem: SERVFAIL looking up A")
                .contains("DNS servers")
        );
        assert!(explain("validation failed: 1.2.3.4: Invalid response from http://x/.well-known/acme-challenge/y: 404").contains("not this one"));
        assert!(
            explain("urn:ietf:params:acme:error:rateLimited: too many failed authorizations")
                .contains("rate limit")
        );
        assert!(explain("CAA record for example.com prevents issuance").contains("CAA"));
        assert!(explain("something new").contains("details"));
    }

    #[test]
    fn self_signed_loads_and_reads_back() {
        let (chain, key) = self_signed("a.example.com").unwrap();
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let store = CertStore::new(provider);
        store.insert("a.example.com", &chain, &key).unwrap();
        assert!(store.has("a.example.com"));
        let leaf = leaf_facts(&chain).unwrap();
        let days = (leaf.not_after - leaf.not_before).whole_days();
        assert!((89..=91).contains(&days), "{days}");
    }
}
