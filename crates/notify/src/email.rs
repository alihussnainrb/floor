//! Email: sending domains (each with its own DKIM key, checked in DNS every 10 minutes), sender
//! addresses, the suppression list, and composing a signed message for the relay.

use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use floor::api::{
    AddSuppression, CreateEmailDomain, CreateEmailSender, DnsRecord, EmailDomain, EmailOverview,
    EmailSender, Suppression,
};
use floor_core::crypto::Sealed;
use floor_core::{Error, Result, projects};
use hickory_resolver::TokioResolver;
use lettre::message::dkim::{DkimConfig, DkimSigningAlgorithm, DkimSigningKey};
use lettre::message::{Mailbox, MultiPart, header};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::NotifyState;

const SELECTOR: &str = "floor";

fn seal_name(id: Uuid) -> String {
    format!("email-domain:{id}")
}

/// Domain names: lowercase labels joined by dots, at least two.
fn check_domain(domain: &str) -> Result<()> {
    let ok = domain.len() <= 253
        && domain.contains('.')
        && domain.split('.').all(|l| {
            !l.is_empty()
                && l.len() <= 63
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        });
    if ok {
        Ok(())
    } else {
        Err(Error::invalid(
            "use a domain name like street-lights.example.com",
        ))
    }
}

/// `name@domain` with a plain local part. Returns the lowercased address and its domain.
pub fn parse_address(address: &str) -> Result<(String, String)> {
    let address = address.trim().to_ascii_lowercase();
    let Some((local, domain)) = address.rsplit_once('@') else {
        return Err(Error::invalid(format!(
            "{address:?} isn't an email address"
        )));
    };
    let local_ok = !local.is_empty()
        && local.len() <= 64
        && local
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._+-".contains(c));
    if !local_ok || check_domain(domain).is_err() {
        return Err(Error::invalid(format!(
            "{address:?} isn't an email address"
        )));
    }
    let domain = domain.to_owned();
    Ok((address, domain))
}

/// A new 2048-bit RSA key: (PKCS#1 PEM private key, base64 SubjectPublicKeyInfo for DNS).
fn dkim_keypair() -> Result<(String, String)> {
    use rsa::pkcs1::EncodeRsaPrivateKey;
    use rsa::pkcs8::EncodePublicKey;
    let key = rsa::RsaPrivateKey::new(&mut rand_core::OsRng, 2048)
        .map_err(|e| Error::Internal(anyhow::anyhow!("generating a DKIM key: {e}")))?;
    let pem = key
        .to_pkcs1_pem(rsa::pkcs8::LineEnding::LF)
        .map_err(|e| Error::Internal(anyhow::anyhow!("encoding a DKIM key: {e}")))?;
    let public = key
        .to_public_key()
        .to_public_key_der()
        .map_err(|e| Error::Internal(anyhow::anyhow!("encoding a DKIM key: {e}")))?;
    Ok((pem.to_string(), STANDARD.encode(public.as_bytes())))
}

// --- domains ---------------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct DomainRow {
    id: Uuid,
    project: Option<String>,
    domain: String,
    dkim_public: String,
    spf: String,
    dkim: String,
    dmarc_policy: Option<String>,
    checked_at: Option<OffsetDateTime>,
    check_error: Option<String>,
    senders: Vec<String>,
}

/// Whether mail from a domain goes out. A project's domain waits until its SPF and DKIM pass: the
/// records prove the team owns it, so nobody sends as a domain that isn't theirs. Floor's own
/// domains (no project) are added by super admins and send straight away; the relay (Resend,
/// SES) checks them too.
fn can_send(s: &NotifyState, floor_wide: bool, spf: &str, dkim: &str) -> bool {
    floor_wide || !s.email.enforce_dns || (spf == "pass" && dkim == "pass")
}

fn records(s: &NotifyState, r: &DomainRow) -> Vec<DnsRecord> {
    let spf = match &s.email.spf_include {
        Some(inc) => format!("v=spf1 include:{inc} ~all"),
        None => "v=spf1 include:<your relay's SPF domain> ~all".to_owned(),
    };
    let rua = s
        .email
        .dmarc_rua
        .clone()
        .unwrap_or_else(|| format!("dmarc@{}", r.domain));
    vec![
        DnsRecord {
            purpose: "SPF".into(),
            kind: "TXT".into(),
            name: r.domain.clone(),
            value: spf,
            ok: r.spf == "pass",
        },
        DnsRecord {
            purpose: "DKIM".into(),
            kind: "TXT".into(),
            name: format!("{SELECTOR}._domainkey.{}", r.domain),
            value: format!("v=DKIM1; k=rsa; p={}", r.dkim_public),
            ok: r.dkim == "pass",
        },
        DnsRecord {
            purpose: "DMARC".into(),
            kind: "TXT".into(),
            name: format!("_dmarc.{}", r.domain),
            value: format!("v=DMARC1; p=quarantine; rua=mailto:{rua}"),
            ok: r.dmarc_policy.is_some(),
        },
    ]
}

fn to_domain(s: &NotifyState, r: DomainRow) -> EmailDomain {
    EmailDomain {
        records: records(s, &r),
        can_send: can_send(s, r.project.is_none(), &r.spf, &r.dkim),
        id: r.id,
        project: r.project,
        domain: r.domain,
        spf: r.spf,
        dkim: r.dkim,
        dmarc: r.dmarc_policy,
        checked_at: r.checked_at,
        check_error: r.check_error,
        senders: r.senders,
    }
}

const SELECT_DOMAINS: &str =
    "SELECT d.id, p.slug AS project, d.domain, d.dkim_public, d.spf, d.dkim,
        d.dmarc_policy, d.checked_at, d.check_error,
        coalesce((SELECT array_agg(s.address ORDER BY s.address) FROM notify.email_senders s
                  WHERE s.domain_id = d.id), '{}') AS senders
     FROM notify.email_domains d LEFT JOIN core.projects p ON p.id = d.project_id";

pub async fn domains(s: &NotifyState) -> Result<Vec<EmailDomain>> {
    let rows: Vec<DomainRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT_DOMAINS} ORDER BY p.slug NULLS FIRST, d.domain"
    )))
    .fetch_all(&s.db)
    .await?;
    Ok(rows.into_iter().map(|r| to_domain(s, r)).collect())
}

pub async fn domain(s: &NotifyState, id: Uuid) -> Result<EmailDomain> {
    let row: Option<DomainRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT_DOMAINS} WHERE d.id = $1"
    )))
    .bind(id)
    .fetch_optional(&s.db)
    .await?;
    row.map(|r| to_domain(s, r))
        .ok_or_else(|| Error::not_found("no such email domain"))
}

pub async fn add_domain(
    s: &NotifyState,
    input: CreateEmailDomain,
    actor: &str,
) -> Result<EmailDomain> {
    let name = input
        .domain
        .trim()
        .trim_end_matches('.')
        .to_ascii_lowercase();
    check_domain(&name)?;
    let project_id = match &input.project {
        Some(slug) => Some(projects::id_for_slug(&s.db, slug).await?),
        None => None,
    };
    let taken: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM notify.email_domains WHERE domain = $1)")
            .bind(&name)
            .fetch_one(&s.db)
            .await?;
    if taken {
        return Err(Error::conflict(format!(
            "{name} is already a sending domain"
        )));
    }
    let id = Uuid::now_v7();
    let (private, public) = tokio::task::spawn_blocking(dkim_keypair)
        .await
        .map_err(|e| Error::Internal(e.into()))??;
    // Platform domains seal under the nil project.
    let sealed = s.secrets.seal(
        project_id.unwrap_or_default(),
        &seal_name(id),
        private.as_bytes(),
    )?;
    sqlx::query(
        "INSERT INTO notify.email_domains
            (id, project_id, domain, dkim_selector, key_id, dkim_key, dkim_public, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(id)
    .bind(project_id)
    .bind(&name)
    .bind(SELECTOR)
    .bind(sealed.key_id)
    .bind(&sealed.bytes)
    .bind(&public)
    .bind(actor)
    .execute(&s.db)
    .await?;
    tracing::info!(domain = %name, %actor, "email domain added");
    check_one(s, id).await?;
    domain(s, id).await
}

pub async fn remove_domain(s: &NotifyState, id: Uuid) -> Result<()> {
    let done = sqlx::query("DELETE FROM notify.email_domains WHERE id = $1")
        .bind(id)
        .execute(&s.db)
        .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found("no such email domain"));
    }
    Ok(())
}

// --- DNS checks ------------------------------------------------------------------------------

/// TXT records at `name`, each joined from its strings. No records is an empty list.
async fn txt(resolver: &TokioResolver, name: &str) -> std::result::Result<Vec<String>, String> {
    match resolver.txt_lookup(format!("{name}.")).await {
        Ok(lookup) => Ok(lookup
            .iter()
            .map(|t| {
                t.txt_data()
                    .iter()
                    .map(|d| String::from_utf8_lossy(d).into_owned())
                    .collect::<String>()
            })
            .collect()),
        Err(e) if e.is_no_records_found() => Ok(Vec::new()),
        Err(e) => Err(e.to_string()),
    }
}

/// `k=v; k=v` tags of a DKIM or DMARC record.
fn tag<'a>(record: &'a str, key: &str) -> Option<&'a str> {
    record.split(';').find_map(|part| {
        let (k, v) = part.split_once('=')?;
        (k.trim().eq_ignore_ascii_case(key)).then(|| v.trim())
    })
}

#[derive(Debug, PartialEq)]
pub struct DnsState {
    pub spf: &'static str,
    pub dkim: &'static str,
    pub dmarc: Option<String>,
}

/// Judge the TXT records found for a domain.
pub fn judge(
    spf_txt: &[String],
    dkim_txt: &[String],
    dmarc_txt: &[String],
    spf_include: Option<&str>,
    dkim_public: &str,
) -> DnsState {
    let spf = match spf_txt
        .iter()
        .find(|r| r.trim_start().to_ascii_lowercase().starts_with("v=spf1"))
    {
        None => "missing",
        Some(r) => match spf_include {
            Some(inc)
                if !r
                    .to_ascii_lowercase()
                    .contains(&format!("include:{}", inc.to_ascii_lowercase())) =>
            {
                "mismatch"
            }
            _ => "pass",
        },
    };
    let dkim = match dkim_txt.iter().find(|r| tag(r, "p").is_some()) {
        None => "missing",
        Some(r) => {
            let p: String = tag(r, "p")
                .unwrap_or_default()
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            if p == dkim_public { "pass" } else { "mismatch" }
        }
    };
    let dmarc = dmarc_txt
        .iter()
        .find(|r| r.trim_start().to_ascii_uppercase().starts_with("V=DMARC1"))
        .map(|r| tag(r, "p").unwrap_or("none").to_ascii_lowercase());
    DnsState { spf, dkim, dmarc }
}

async fn check_one(s: &NotifyState, id: Uuid) -> Result<()> {
    let (domain, public): (String, String) =
        sqlx::query_as("SELECT domain, dkim_public FROM notify.email_domains WHERE id = $1")
            .bind(id)
            .fetch_optional(&s.db)
            .await?
            .ok_or_else(|| Error::not_found("no such email domain"))?;
    let resolver = TokioResolver::builder_tokio()
        .map_err(|e| Error::Internal(anyhow::anyhow!("DNS resolver: {e}")))?
        .build();
    let (dkim_name, dmarc_name) = (
        format!("{SELECTOR}._domainkey.{domain}"),
        format!("_dmarc.{domain}"),
    );
    let lookups = tokio::join!(
        txt(&resolver, &domain),
        txt(&resolver, &dkim_name),
        txt(&resolver, &dmarc_name),
    );
    let state = match lookups {
        (Ok(spf), Ok(dkim), Ok(dmarc)) => {
            judge(&spf, &dkim, &dmarc, s.email.spf_include.as_deref(), &public)
        }
        (a, b, c) => {
            let why = [a.err(), b.err(), c.err()].into_iter().flatten().next();
            tracing::debug!(%domain, error = ?why, "DNS check failed");
            // Keep the last results; record why this check didn't finish.
            sqlx::query("UPDATE notify.email_domains SET checked_at = now(), check_error = $2 WHERE id = $1")
                .bind(id)
                .bind(why.map(|w| w.chars().take(300).collect::<String>()))
                .execute(&s.db)
                .await?;
            return Ok(());
        }
    };
    let before: Option<bool> = sqlx::query_scalar(
        "UPDATE notify.email_domains d SET spf = $2, dkim = $3, dmarc_policy = $4,
                checked_at = now(), check_error = $5
         FROM (SELECT spf = 'pass' AND dkim = 'pass' AS ok FROM notify.email_domains WHERE id = $1) old
         WHERE d.id = $1 RETURNING old.ok",
    )
    .bind(id)
    .bind(state.spf)
    .bind(state.dkim)
    .bind(&state.dmarc)
    .bind(None::<String>)
    .fetch_optional(&s.db)
    .await?;
    if before == Some(false) && state.spf == "pass" && state.dkim == "pass" {
        tracing::info!(%domain, "SPF and DKIM pass: mail from this domain goes out");
        s.wake.notify_one();
    }
    Ok(())
}

/// Check one domain now.
pub async fn check(s: &NotifyState, id: Uuid) -> Result<EmailDomain> {
    check_one(s, id).await?;
    domain(s, id).await
}

async fn check_all(s: &NotifyState) -> Result<Option<String>> {
    let ids: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM notify.email_domains")
        .fetch_all(&s.db)
        .await?;
    for id in &ids {
        check_one(s, *id).await?;
    }
    Ok((!ids.is_empty()).then(|| format!("{} domains checked", ids.len())))
}

pub(crate) fn spawn_checks(s: NotifyState) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(600));
        loop {
            tick.tick().await;
            floor_jobs::platform::run(&s.db, "notify.dns-checks", "every 10 minutes", async {
                check_all(&s).await
            })
            .await;
        }
    });
}

// --- senders ---------------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct SenderRow {
    id: Uuid,
    project: Option<String>,
    address: String,
    name: String,
    domain: String,
    spf: String,
    dkim: String,
    floor_wide: bool,
}

pub async fn senders(s: &NotifyState) -> Result<Vec<EmailSender>> {
    let rows: Vec<SenderRow> = sqlx::query_as(
        "SELECT s.id, p.slug AS project, s.address, s.name, d.domain, d.spf, d.dkim,
                d.project_id IS NULL AS floor_wide
         FROM notify.email_senders s JOIN notify.email_domains d ON d.id = s.domain_id
         LEFT JOIN core.projects p ON p.id = s.project_id
         ORDER BY p.slug NULLS FIRST, s.address",
    )
    .fetch_all(&s.db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| EmailSender {
            can_send: can_send(s, r.floor_wide, &r.spf, &r.dkim),
            id: r.id,
            project: r.project,
            address: r.address,
            name: r.name,
            domain: r.domain,
        })
        .collect())
}

/// A From address on one of the sending domains; it belongs to that domain's project.
pub async fn add_sender(
    s: &NotifyState,
    input: CreateEmailSender,
    actor: &str,
) -> Result<EmailSender> {
    let (address, domain) = parse_address(&input.address)?;
    let name = input.name.trim();
    if name.is_empty() || name.chars().count() > 100 {
        return Err(Error::invalid(
            "give the sender a display name (up to 100 characters)",
        ));
    }
    let found: Option<(Uuid, Option<Uuid>, Option<String>)> = sqlx::query_as(
        "SELECT d.id, d.project_id, p.slug FROM notify.email_domains d
         LEFT JOIN core.projects p ON p.id = d.project_id WHERE d.domain = $1",
    )
    .bind(&domain)
    .fetch_optional(&s.db)
    .await?;
    let Some((domain_id, project_id, slug)) = found else {
        return Err(Error::invalid(format!(
            "add {domain} as a sending domain first"
        )));
    };
    if input.project.is_some() && input.project != slug {
        return Err(Error::invalid(format!(
            "{domain} belongs to {}",
            slug.as_deref().unwrap_or("the platform")
        )));
    }
    let id = Uuid::now_v7();
    let inserted = sqlx::query(
        "INSERT INTO notify.email_senders (id, project_id, domain_id, address, name, created_by)
         VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT (address) DO NOTHING",
    )
    .bind(id)
    .bind(project_id)
    .bind(domain_id)
    .bind(&address)
    .bind(name)
    .bind(actor)
    .execute(&s.db)
    .await?;
    if inserted.rows_affected() == 0 {
        return Err(Error::conflict(format!("{address} is already a sender")));
    }
    senders(s)
        .await?
        .into_iter()
        .find(|x| x.id == id)
        .ok_or_else(|| Error::not_found("sender vanished"))
}

pub async fn remove_sender(s: &NotifyState, id: Uuid) -> Result<()> {
    let done = sqlx::query("DELETE FROM notify.email_senders WHERE id = $1")
        .bind(id)
        .execute(&s.db)
        .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found("no such sender"));
    }
    Ok(())
}

/// The From address for a project's email: the one asked for (it must be the project's), else
/// the project's first sender, else the platform's. From the platform's, a project's email is
/// named after the project ("Frostline via Floor"): its customers don't know Floor.
pub(crate) async fn pick_sender(
    s: &NotifyState,
    project_id: Option<Uuid>,
    from: Option<&str>,
) -> Result<(String, String)> {
    if let Some(from) = from {
        let (address, _) = parse_address(from)?;
        let found: Option<(String, String)> = sqlx::query_as(
            "SELECT s.address, CASE WHEN s.project_id IS NULL AND p.id IS NOT NULL AND s.name <> ''
                                    THEN p.name || ' via ' || s.name ELSE s.name END
             FROM notify.email_senders s LEFT JOIN core.projects p ON p.id = $2
             WHERE s.address = $1 AND (s.project_id IS NOT DISTINCT FROM $2 OR s.project_id IS NULL)",
        )
        .bind(&address)
        .bind(project_id)
        .fetch_optional(&s.db)
        .await?;
        return found.ok_or_else(|| {
            Error::invalid(format!("{address} isn't a sender this project may use"))
        });
    }
    let found: Option<(String, String)> = sqlx::query_as(
        "SELECT s.address, CASE WHEN s.project_id IS NULL AND p.id IS NOT NULL AND s.name <> ''
                                THEN p.name || ' via ' || s.name ELSE s.name END
         FROM notify.email_senders s LEFT JOIN core.projects p ON p.id = $1
         WHERE s.project_id IS NOT DISTINCT FROM $1 OR s.project_id IS NULL
         ORDER BY s.project_id IS NULL, s.created_at LIMIT 1",
    )
    .bind(project_id)
    .fetch_optional(&s.db)
    .await?;
    found.ok_or_else(|| {
        Error::invalid(
            "no email sender yet: add a sending domain and a sender under Messages → Email domains",
        )
    })
}

// --- suppressions ----------------------------------------------------------------------------

pub async fn suppressions(s: &NotifyState) -> Result<Vec<Suppression>> {
    let rows: Vec<(String, String, String, OffsetDateTime, String)> = sqlx::query_as(
        "SELECT address, reason, detail, created_at, created_by FROM notify.suppressions
         ORDER BY created_at DESC",
    )
    .fetch_all(&s.db)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(address, reason, detail, created_at, created_by)| Suppression {
                address,
                reason,
                detail,
                created_at,
                created_by,
            },
        )
        .collect())
}

pub async fn suppress(
    s: &NotifyState,
    address: &str,
    reason: &str,
    detail: &str,
    actor: &str,
) -> Result<()> {
    let (address, _) = parse_address(address)?;
    sqlx::query(
        "INSERT INTO notify.suppressions (address, reason, detail, created_by)
         VALUES ($1, $2, $3, $4)
         ON CONFLICT (address) DO UPDATE SET reason = EXCLUDED.reason, detail = EXCLUDED.detail,
             created_at = now(), created_by = EXCLUDED.created_by",
    )
    .bind(&address)
    .bind(reason)
    .bind(detail.chars().take(500).collect::<String>())
    .bind(actor)
    .execute(&s.db)
    .await?;
    Ok(())
}

pub async fn add_suppression(s: &NotifyState, input: AddSuppression, actor: &str) -> Result<()> {
    suppress(s, &input.address, "manual", input.detail.trim(), actor).await
}

pub async fn remove_suppression(s: &NotifyState, address: &str) -> Result<()> {
    let done = sqlx::query("DELETE FROM notify.suppressions WHERE address = $1")
        .bind(address.trim().to_ascii_lowercase())
        .execute(&s.db)
        .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found("that address isn't suppressed"));
    }
    Ok(())
}

pub(crate) async fn suppressed(s: &NotifyState, address: &str) -> Result<Option<String>> {
    Ok(
        sqlx::query_scalar("SELECT reason FROM notify.suppressions WHERE address = $1")
            .bind(address.trim().to_ascii_lowercase())
            .fetch_optional(&s.db)
            .await?,
    )
}

// --- overview --------------------------------------------------------------------------------

pub async fn overview(s: &NotifyState) -> Result<EmailOverview> {
    let (sent_today, finished, failed, suppressed): (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT
            (SELECT count(*) FROM notify.messages WHERE channel = 'email' AND direction = 'out'
               AND status IN ('sent', 'delivered', 'read')
               AND created_at >= date_trunc('day', now() AT TIME ZONE 'Asia/Karachi')
                                 AT TIME ZONE 'Asia/Karachi'),
            (SELECT count(*) FROM notify.messages WHERE channel = 'email' AND direction = 'out'
               AND status IN ('sent', 'delivered', 'read', 'failed')
               AND created_at > now() - interval '30 days'),
            (SELECT count(*) FROM notify.messages WHERE channel = 'email' AND direction = 'out'
               AND status = 'failed' AND created_at > now() - interval '30 days'),
            (SELECT count(*) FROM notify.suppressions)",
    )
    .fetch_one(&s.db)
    .await?;
    Ok(EmailOverview {
        configured: s.mailer.is_some(),
        relay: if s.email.relay.is_empty() {
            "SMTP relay".into()
        } else {
            s.email.relay.clone()
        },
        enforce_dns: s.email.enforce_dns,
        sent_today,
        bounce_rate_30d: if finished > 0 {
            failed as f64 * 100.0 / finished as f64
        } else {
            0.0
        },
        suppressed,
        domains: domains(s).await?,
        senders: senders(s).await?,
    })
}

// --- composing -------------------------------------------------------------------------------

/// id, project, sealed DKIM key (key id, bytes), SPF and DKIM state.
type DomainKey = (Uuid, Option<Uuid>, i16, Vec<u8>, String, String);

/// What the sender needs to know about a message's domain.
pub(crate) struct Signer {
    pub domain: String,
    pub can_send: bool,
    /// The DKIM private key (PKCS#1 PEM).
    key: Option<String>,
}

pub(crate) async fn signer(s: &NotifyState, from: &str) -> Result<Signer> {
    let (_, domain) = parse_address(from)?;
    let row: Option<DomainKey> = sqlx::query_as(
        "SELECT id, project_id, key_id, dkim_key, spf, dkim FROM notify.email_domains WHERE domain = $1",
    )
    .bind(&domain)
    .fetch_optional(&s.db)
    .await?;
    let Some((id, project_id, key_id, bytes, spf, dkim)) = row else {
        return Ok(Signer {
            domain,
            can_send: false,
            key: None,
        });
    };
    let pem = s.secrets.open(
        project_id.unwrap_or_default(),
        &seal_name(id),
        &Sealed { key_id, bytes },
    )?;
    let key = String::from_utf8(pem)
        .map_err(|_| Error::Internal(anyhow::anyhow!("DKIM key for {domain} isn't text")))?;
    Ok(Signer {
        can_send: can_send(s, project_id.is_none(), &spf, &dkim),
        domain,
        // A key that isn't in DNS would add a signature that fails, so until it's published the
        // relay's own signature (Resend, SES) is the one that counts. Development (DNS not
        // enforced) always signs, to show the signature in Mailpit.
        key: (dkim == "pass" || !s.email.enforce_dns).then_some(key),
    })
}

pub(crate) struct Outgoing<'a> {
    pub id: Uuid,
    pub from: &'a str,
    pub from_name: &'a str,
    pub to: &'a str,
    pub subject: &'a str,
    pub text: &'a str,
    pub html: Option<&'a str>,
}

/// A MIME message, DKIM-signed for its domain.
pub(crate) fn compose(m: &Outgoing<'_>, signer: &Signer) -> Result<lettre::Message> {
    let bad = |e: lettre::address::AddressError| Error::invalid(format!("address: {e}"));
    let from = Mailbox::new(
        (!m.from_name.is_empty()).then(|| m.from_name.to_owned()),
        m.from.parse().map_err(bad)?,
    );
    let builder = lettre::Message::builder()
        .from(from)
        .to(Mailbox::new(None, m.to.parse().map_err(bad)?))
        .subject(m.subject)
        .message_id(Some(format!("<{}@{}>", m.id, signer.domain)))
        .user_agent("Floor".to_owned());
    let built = match m.html {
        Some(html) => builder.multipart(MultiPart::alternative_plain_html(
            m.text.to_owned(),
            html.to_owned(),
        )),
        None => builder
            .header(header::ContentType::TEXT_PLAIN)
            .body(m.text.to_owned()),
    };
    let mut message = built.map_err(|e| Error::invalid(format!("building the email: {e}")))?;
    if let Some(pem) = &signer.key {
        let key = DkimSigningKey::new(pem, DkimSigningAlgorithm::Rsa).map_err(|e| {
            Error::Internal(anyhow::anyhow!("DKIM key for {}: {e:?}", signer.domain))
        })?;
        message.sign(&DkimConfig::default_config(
            SELECTOR.to_owned(),
            signer.domain.clone(),
            key,
        ));
    }
    Ok(message)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| (*x).to_owned()).collect()
    }

    #[test]
    fn judges_dns() {
        let ok = judge(
            &v(&[
                "google-site-verification=x",
                "v=spf1 include:amazonses.com ~all",
            ]),
            &v(&["v=DKIM1; k=rsa; p=ABC DEF"]),
            &v(&["v=DMARC1; p=quarantine; rua=mailto:d@x"]),
            Some("amazonses.com"),
            "ABCDEF",
        );
        assert_eq!(
            ok,
            DnsState {
                spf: "pass",
                dkim: "pass",
                dmarc: Some("quarantine".into())
            }
        );
        let bad = judge(
            &v(&["v=spf1 -all"]),
            &v(&["v=DKIM1; p=OTHER"]),
            &[],
            Some("amazonses.com"),
            "ABCDEF",
        );
        assert_eq!(
            bad,
            DnsState {
                spf: "mismatch",
                dkim: "mismatch",
                dmarc: None
            }
        );
        let none = judge(&[], &[], &v(&["v=DMARC1"]), None, "ABCDEF");
        assert_eq!(
            none,
            DnsState {
                spf: "missing",
                dkim: "missing",
                dmarc: Some("none".into())
            }
        );
    }

    #[test]
    fn addresses() {
        assert_eq!(
            parse_address(" Alerts@Street-Lights.example.com ").unwrap(),
            (
                "alerts@street-lights.example.com".into(),
                "street-lights.example.com".into()
            )
        );
        assert!(parse_address("no-at-sign").is_err());
        assert!(parse_address("a@localhost").is_err());
        assert!(parse_address("a b@x.com").is_err());
    }

    #[test]
    fn dkim_keys_sign() {
        let (pem, public) = dkim_keypair().unwrap();
        assert!(pem.starts_with("-----BEGIN RSA PRIVATE KEY-----"));
        assert!(public.len() > 300, "a 2048-bit key");
        let signer = Signer {
            domain: "x.example.com".into(),
            can_send: true,
            key: Some(pem),
        };
        let m = compose(
            &Outgoing {
                id: Uuid::nil(),
                from: "alerts@x.example.com",
                from_name: "Street Lights",
                to: "crew@example.com",
                subject: "Fault at SL-GW-0217",
                text: "Switch 3 not responding",
                html: Some("<p>Switch 3 not responding</p>"),
            },
            &signer,
        )
        .unwrap();
        let raw = String::from_utf8(m.formatted()).unwrap();
        assert!(
            raw.contains("DKIM-Signature: v=1; a=rsa-sha256; d=x.example.com; s=floor;"),
            "{raw}"
        );
        assert!(raw.contains("Message-ID: <00000000-0000-0000-0000-000000000000@x.example.com>"));
        assert!(raw.contains("multipart/alternative"));
    }
}
