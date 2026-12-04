//! Provisioning: the certificate authorities a project trusts, enrollment groups that admit new
//! devices, quarantine for devices nothing admitted, and a log of every attempt.
//!
//! A claim is admitted by a group when the device presents a certificate chain to the group's
//! CA (and its hardware ID starts with the group's prefix), or one of the group's claim codes,
//! while the group has slots left. Anything else waits in quarantine (status `pending`) with the
//! reason, until an operator lets it in or rejects it, which blocks its key and certificate.

use floor::api::{
    AdmitDevice, CaState, CertificateAuthority, CreateCertificateAuthority, CreateEnrollmentGroup,
    Device, EnrollmentEvent, EnrollmentGroup, EnrollmentMethod, EnrollmentOutcome,
    QuarantinedDevice, RejectDevice, UpdateCertificateAuthority, UpdateEnrollmentGroup,
};
use floor_core::{Error, Result, projects};
use sqlx::{PgConnection, PgPool};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::pki::{self, Anchor, Checked};
use crate::registry::{self, fingerprint};

/// Refusals logged per project per hour, at most, so a flood of bad claims can't fill the log.
const MAX_REFUSALS_PER_HOUR: i64 = 1000;

fn ca_state(s: &str) -> CaState {
    match s {
        "retiring" => CaState::Retiring,
        "blocked" => CaState::Blocked,
        _ => CaState::Trusted,
    }
}

fn ca_state_str(s: CaState) -> &'static str {
    match s {
        CaState::Trusted => "trusted",
        CaState::Retiring => "retiring",
        CaState::Blocked => "blocked",
    }
}

fn method_str(m: EnrollmentMethod) -> &'static str {
    match m {
        EnrollmentMethod::Certificate => "certificate",
        EnrollmentMethod::ClaimCode => "claim_code",
    }
}

fn outcome_str(o: EnrollmentOutcome) -> &'static str {
    match o {
        EnrollmentOutcome::Enrolled => "enrolled",
        EnrollmentOutcome::Quarantined => "quarantined",
        EnrollmentOutcome::Approved => "approved",
        EnrollmentOutcome::Rejected => "rejected",
        EnrollmentOutcome::Refused => "refused",
    }
}

fn name(n: &str, what: &str) -> Result<String> {
    let n = n.trim();
    if n.is_empty() || n.chars().count() > 100 {
        return Err(Error::invalid(format!("{what} must be 1-100 characters")));
    }
    Ok(n.to_owned())
}

// ---- The log ------------------------------------------------------------------------------

pub(crate) struct Event<'a> {
    pub project_id: Uuid,
    pub hardware_id: &'a str,
    pub device_id: Option<Uuid>,
    pub group_id: Option<Uuid>,
    pub outcome: EnrollmentOutcome,
    pub detail: &'a str,
    pub actor: Option<&'a str>,
}

pub(crate) async fn log(conn: &mut PgConnection, e: Event<'_>) -> Result<()> {
    let detail: String = e.detail.chars().take(500).collect();
    if e.outcome == EnrollmentOutcome::Refused {
        // The same refusal again within the hour counts on the last one.
        let again = sqlx::query(
            "UPDATE devices.provisioning_events SET count = count + 1, at = now(), detail = $3
             WHERE id = (SELECT id FROM devices.provisioning_events
                         WHERE project_id = $1 AND hardware_id = $2 AND outcome = 'refused'
                           AND at > now() - interval '1 hour'
                         ORDER BY at DESC LIMIT 1)",
        )
        .bind(e.project_id)
        .bind(e.hardware_id)
        .bind(&detail)
        .execute(&mut *conn)
        .await?;
        if again.rows_affected() > 0 {
            return Ok(());
        }
        let recent: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM devices.provisioning_events
             WHERE project_id = $1 AND outcome = 'refused' AND at > now() - interval '1 hour'",
        )
        .bind(e.project_id)
        .fetch_one(&mut *conn)
        .await?;
        if recent >= MAX_REFUSALS_PER_HOUR {
            return Ok(());
        }
    }
    sqlx::query(
        "INSERT INTO devices.provisioning_events
            (id, project_id, hardware_id, device_id, group_id, outcome, detail, actor)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(Uuid::now_v7())
    .bind(e.project_id)
    .bind(e.hardware_id)
    .bind(e.device_id)
    .bind(e.group_id)
    .bind(outcome_str(e.outcome))
    .bind(detail)
    .bind(e.actor)
    .execute(conn)
    .await?;
    Ok(())
}

#[derive(sqlx::FromRow)]
struct EventRow {
    id: Uuid,
    at: OffsetDateTime,
    hardware_id: String,
    device_id: Option<Uuid>,
    group_name: Option<String>,
    outcome: String,
    detail: String,
    actor: Option<String>,
    count: i32,
}

pub async fn events(db: &PgPool, project_slug: &str, limit: i64) -> Result<Vec<EnrollmentEvent>> {
    let project_id = projects::id_for_slug(db, project_slug).await?;
    let rows: Vec<EventRow> = sqlx::query_as(
        "SELECT e.id, e.at, e.hardware_id, e.device_id, g.name AS group_name, e.outcome, e.detail,
                e.actor, e.count
         FROM devices.provisioning_events e
         LEFT JOIN devices.enrollment_groups g ON g.id = e.group_id
         WHERE e.project_id = $1 ORDER BY e.at DESC LIMIT $2",
    )
    .bind(project_id)
    .bind(limit.clamp(1, 500))
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| EnrollmentEvent {
            id: r.id,
            at: r.at,
            hardware_id: r.hardware_id,
            device_id: r.device_id,
            group: r.group_name,
            outcome: match r.outcome.as_str() {
                "enrolled" => EnrollmentOutcome::Enrolled,
                "quarantined" => EnrollmentOutcome::Quarantined,
                "approved" => EnrollmentOutcome::Approved,
                "rejected" => EnrollmentOutcome::Rejected,
                _ => EnrollmentOutcome::Refused,
            },
            detail: r.detail,
            actor: r.actor,
            count: r.count,
        })
        .collect())
}

// ---- Admission (during a claim) -------------------------------------------------------------

/// Check a claim's key, certificate and chain before anything is written: an error refuses it.
pub(crate) async fn screen(
    db: &PgPool,
    project_id: Uuid,
    hardware_id: &str,
    sec1: &[u8],
    chain: Option<&str>,
) -> Result<Option<Checked>> {
    let checked = match chain.map(str::trim).filter(|c| !c.is_empty()) {
        Some(chain) => {
            let rows: Vec<(Uuid, String, String, Vec<u8>)> = sqlx::query_as(
                "SELECT id, name, state, certificate FROM devices.certificate_authorities
                 WHERE project_id = $1",
            )
            .bind(project_id)
            .fetch_all(db)
            .await?;
            let anchors: Vec<Anchor> = rows
                .into_iter()
                .map(|(id, name, state, der)| Anchor {
                    id,
                    name,
                    blocked: state == "blocked",
                    der,
                })
                .collect();
            Some(pki::check_chain(chain, hardware_id, sec1, &anchors)?)
        }
        None => None,
    };
    let mut prints = vec![pki::sha256_hex(sec1)];
    if let Some(c) = &checked {
        prints.push(c.fingerprint.clone());
    }
    let blocked: Option<String> = sqlx::query_scalar(
        "SELECT kind FROM devices.blocked WHERE project_id = $1 AND fingerprint = ANY($2) LIMIT 1",
    )
    .bind(project_id)
    .bind(&prints)
    .fetch_optional(db)
    .await?;
    let refusal = match (&blocked, &checked) {
        (Some(kind), _) => Some(format!("its {kind} was rejected in this project")),
        (
            None,
            Some(Checked {
                ca: Some((_, ca, true)),
                ..
            }),
        ) => Some(format!(
            "its certificate is signed by {ca}, which this project blocks"
        )),
        _ => None,
    };
    if let Some(why) = refusal {
        let mut conn = db.acquire().await?;
        log(
            &mut conn,
            Event {
                project_id,
                hardware_id,
                device_id: None,
                group_id: None,
                outcome: EnrollmentOutcome::Refused,
                detail: &format!("Refused: {why}."),
                actor: None,
            },
        )
        .await?;
        return Err(Error::forbidden(format!("this device can't join: {why}")));
    }
    Ok(checked)
}

/// A group a device is joining.
pub(crate) struct Joined {
    pub id: Uuid,
    pub name: String,
    pub device_type: Option<String>,
}

/// What admits a claim: a group, or nothing (and why).
pub(crate) enum Admission {
    Group(Joined),
    Quarantine(String),
}

#[derive(sqlx::FromRow)]
struct GroupFit {
    id: Uuid,
    name: String,
    device_type: Option<String>,
    enabled: bool,
    hardware_prefix: String,
    slots: Option<i32>,
}

/// Whether `group` takes `hardware_id` now; the group's row is locked until the claim commits,
/// so two claims can't take its last slot.
async fn fits(
    conn: &mut PgConnection,
    g: GroupFit,
    hardware_id: &str,
    device_id: Option<Uuid>,
) -> Result<Admission> {
    if !g.enabled {
        return Ok(Admission::Quarantine(format!(
            "the group {} is turned off",
            g.name
        )));
    }
    if !hardware_id.starts_with(&g.hardware_prefix) {
        return Ok(Admission::Quarantine(format!(
            "{hardware_id} doesn't start with {}, the group {}'s prefix",
            g.hardware_prefix, g.name
        )));
    }
    if let Some(slots) = g.slots {
        let used: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM devices.devices WHERE group_id = $1 AND id IS DISTINCT FROM $2",
        )
        .bind(g.id)
        .bind(device_id)
        .fetch_one(&mut *conn)
        .await?;
        if used >= i64::from(slots) {
            return Ok(Admission::Quarantine(format!(
                "the group {} is full ({slots} slots)",
                g.name
            )));
        }
    }
    Ok(Admission::Group(Joined {
        id: g.id,
        name: g.name,
        device_type: g.device_type,
    }))
}

/// The claim code a claim presented, if any.
pub(crate) struct CodeProof {
    /// It was given.
    pub given: bool,
    /// It's one the project registered.
    pub known: bool,
    /// The group it admits into.
    pub group: Option<Uuid>,
}

/// Decide a claim: by its claim code's group, else by its certificate's CA.
pub(crate) async fn admit(
    conn: &mut PgConnection,
    project_id: Uuid,
    hardware_id: &str,
    device_id: Option<Uuid>,
    code: CodeProof,
    cert: Option<&Checked>,
) -> Result<Admission> {
    const GROUP: &str = "SELECT id, name, device_type, enabled, hardware_prefix, slots
                         FROM devices.enrollment_groups ";
    if let Some(group) = code.group {
        let g: GroupFit = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{GROUP} WHERE id = $1 FOR UPDATE"
        )))
        .bind(group)
        .fetch_one(&mut *conn)
        .await?;
        return fits(conn, g, hardware_id, device_id).await;
    }
    if let Some(c) = cert {
        if let Some(problem) = &c.problem {
            return Ok(Admission::Quarantine(format!(
                "Its certificate isn't trusted: {problem}"
            )));
        }
        if let Some((ca_id, ca_name, _)) = &c.ca {
            // The most specific group for this CA that takes the hardware ID.
            let g: Option<GroupFit> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
                "{GROUP} WHERE project_id = $1 AND method = 'certificate' AND ca_id = $2
                   AND starts_with($3, hardware_prefix)
                 ORDER BY enabled DESC, length(hardware_prefix) DESC, created_at
                 LIMIT 1 FOR UPDATE"
            )))
            .bind(project_id)
            .bind(ca_id)
            .bind(hardware_id)
            .fetch_optional(&mut *conn)
            .await?;
            return match g {
                Some(g) => fits(conn, g, hardware_id, device_id).await,
                None => Ok(Admission::Quarantine(format!(
                    "Signed by {ca_name}, but no enrollment group takes {hardware_id}"
                ))),
            };
        }
    }
    Ok(Admission::Quarantine(match (code.given, code.known) {
        (true, true) => "Its claim code needs an operator's approval".to_owned(),
        (true, false) => "Its claim code isn't one this project registered".to_owned(),
        _ => "No certificate or claim code".to_owned(),
    }))
}

// ---- Quarantine -------------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct QuarantineRow {
    id: Uuid,
    hardware_id: String,
    kind: String,
    quarantine_reason: Option<String>,
    public_key: Vec<u8>,
    claim_code_hint: Option<String>,
    cert_subject: Option<String>,
    cert_issuer: Option<String>,
    ca_name: Option<String>,
    attempts: i32,
    client_ip: Option<String>,
    claimed_at: OffsetDateTime,
    last_attempt_at: Option<OffsetDateTime>,
}

pub async fn quarantine(db: &PgPool, project_slug: &str) -> Result<Vec<QuarantinedDevice>> {
    let project_id = projects::id_for_slug(db, project_slug).await?;
    let rows: Vec<QuarantineRow> = sqlx::query_as(
        "SELECT d.id, d.hardware_id, d.kind, d.quarantine_reason, d.public_key, d.claim_code_hint,
                d.cert_subject, d.cert_issuer, c.name AS ca_name, d.attempts, d.client_ip,
                d.claimed_at, d.last_attempt_at
         FROM devices.devices d
         LEFT JOIN devices.certificate_authorities c ON c.id = d.ca_id
         WHERE d.project_id = $1 AND d.status = 'pending'
         ORDER BY d.claimed_at",
    )
    .bind(project_id)
    .fetch_all(db)
    .await?;
    Ok(rows
        .into_iter()
        .map(|r| QuarantinedDevice {
            id: r.id,
            hardware_id: r.hardware_id,
            kind: r.kind,
            reason: r
                .quarantine_reason
                .unwrap_or_else(|| "Claimed before provisioning existed".into()),
            key_fingerprint: fingerprint(&r.public_key),
            claim_code_hint: r.claim_code_hint,
            cert_subject: r.cert_subject,
            cert_issuer: r.cert_issuer,
            ca_name: r.ca_name,
            attempts: r.attempts,
            client_ip: r.client_ip,
            first_seen_at: r.claimed_at,
            last_attempt_at: r.last_attempt_at,
        })
        .collect())
}

/// Let a quarantined device in, into `group_id` when given.
pub async fn admit_device(
    db: &PgPool,
    id: Uuid,
    input: AdmitDevice,
    actor: &str,
) -> Result<Device> {
    let mut tx = db.begin().await?;
    let row: Option<(Uuid, String, String)> = sqlx::query_as(
        "SELECT project_id, hardware_id, status FROM devices.devices WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let (project_id, hardware_id, status) =
        row.ok_or_else(|| Error::not_found("device not found"))?;
    if status != "pending" {
        return Err(Error::conflict(format!(
            "only devices in quarantine can be let in; this one is {status}"
        )));
    }
    let group: Option<(String, Option<String>)> = match input.group_id {
        Some(g) => Some(
            sqlx::query_as(
                "SELECT name, device_type FROM devices.enrollment_groups
                 WHERE id = $1 AND project_id = $2",
            )
            .bind(g)
            .bind(project_id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| Error::not_found("enrollment group not found in this project"))?,
        ),
        None => None,
    };
    sqlx::query(
        "UPDATE devices.devices SET status = 'active', approved_at = now(), approved_by = $2,
                group_id = COALESCE($3, group_id), quarantine_reason = NULL,
                kind = CASE WHEN kind = '' THEN COALESCE($4, kind) ELSE kind END
         WHERE id = $1",
    )
    .bind(id)
    .bind(actor)
    .bind(input.group_id)
    .bind(group.as_ref().and_then(|(_, t)| t.as_deref()))
    .execute(&mut *tx)
    .await?;
    let detail = match &group {
        Some((g, _)) => format!("Let in from quarantine into {g}."),
        None => "Let in from quarantine.".to_owned(),
    };
    log(
        &mut tx,
        Event {
            project_id,
            hardware_id: &hardware_id,
            device_id: Some(id),
            group_id: input.group_id,
            outcome: EnrollmentOutcome::Approved,
            detail: &detail,
            actor: Some(actor),
        },
    )
    .await?;
    tx.commit().await?;
    tracing::info!(device = %id, %actor, "device let in from quarantine");
    registry::get(db, id).await
}

/// Reject a quarantined device: revoke it and block its key and certificate in the project.
pub async fn reject_device(
    db: &PgPool,
    id: Uuid,
    input: RejectDevice,
    actor: &str,
) -> Result<Device> {
    let reason: String = input.reason.trim().chars().take(300).collect();
    let mut tx = db.begin().await?;
    #[derive(sqlx::FromRow)]
    struct Row {
        project_id: Uuid,
        hardware_id: String,
        status: String,
        public_key: Vec<u8>,
        cert_fingerprint: Option<String>,
    }
    let row: Option<Row> = sqlx::query_as(
        "SELECT project_id, hardware_id, status, public_key, cert_fingerprint
         FROM devices.devices WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let Row {
        project_id,
        hardware_id,
        status,
        public_key: key,
        cert_fingerprint: cert,
    } = row.ok_or_else(|| Error::not_found("device not found"))?;
    if status != "pending" {
        return Err(Error::conflict(format!(
            "only devices in quarantine can be rejected; revoke this {status} one instead"
        )));
    }
    let mut prints = vec![(pki::sha256_hex(&key), "key")];
    if let Some(c) = cert {
        prints.push((c, "certificate"));
    }
    for (print, kind) in prints {
        sqlx::query(
            "INSERT INTO devices.blocked (project_id, fingerprint, kind, hardware_id, reason, blocked_by)
             VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT (project_id, fingerprint) DO NOTHING",
        )
        .bind(project_id)
        .bind(print)
        .bind(kind)
        .bind(&hardware_id)
        .bind(&reason)
        .bind(actor)
        .execute(&mut *tx)
        .await?;
    }
    let detail = if reason.is_empty() {
        "Rejected; its key is blocked.".to_owned()
    } else {
        format!("Rejected: {reason}")
    };
    log(
        &mut tx,
        Event {
            project_id,
            hardware_id: &hardware_id,
            device_id: Some(id),
            group_id: None,
            outcome: EnrollmentOutcome::Rejected,
            detail: &detail,
            actor: Some(actor),
        },
    )
    .await?;
    tx.commit().await?;
    registry::revoke(db, id, actor).await
}

// ---- Certificate authorities ------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct CaRow {
    id: Uuid,
    name: String,
    fingerprint: String,
    subject: String,
    not_after: OffsetDateTime,
    state: String,
    devices: i64,
    created_by: String,
    created_at: OffsetDateTime,
}

impl From<CaRow> for CertificateAuthority {
    fn from(r: CaRow) -> Self {
        Self {
            id: r.id,
            name: r.name,
            fingerprint: pki::colon_hex(&r.fingerprint),
            subject: r.subject,
            not_after: r.not_after,
            state: ca_state(&r.state),
            devices: r.devices,
            created_by: r.created_by,
            created_at: r.created_at,
        }
    }
}

const SELECT_CAS: &str = "SELECT c.id, c.name, c.fingerprint, c.subject, c.not_after, c.state,
        (SELECT count(*) FROM devices.devices d WHERE d.ca_id = c.id AND d.status <> 'revoked') AS devices,
        c.created_by, c.created_at
     FROM devices.certificate_authorities c";

pub async fn list_cas(db: &PgPool, project_slug: &str) -> Result<Vec<CertificateAuthority>> {
    let project_id = projects::id_for_slug(db, project_slug).await?;
    let rows: Vec<CaRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT_CAS} WHERE c.project_id = $1
         ORDER BY CASE c.state WHEN 'trusted' THEN 0 WHEN 'retiring' THEN 1 ELSE 2 END, c.name"
    )))
    .bind(project_id)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}

async fn get_ca(db: &PgPool, project_id: Uuid, id: Uuid) -> Result<CertificateAuthority> {
    let row: Option<CaRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT_CAS} WHERE c.id = $1 AND c.project_id = $2"
    )))
    .bind(id)
    .bind(project_id)
    .fetch_optional(db)
    .await?;
    row.map(Into::into)
        .ok_or_else(|| Error::not_found("certificate authority not found"))
}

pub async fn create_ca(
    db: &PgPool,
    project_slug: &str,
    input: CreateCertificateAuthority,
    actor: &str,
) -> Result<CertificateAuthority> {
    let name = name(&input.name, "name")?;
    if input.certificate.len() > 32 * 1024 {
        return Err(Error::invalid("the certificate is too large"));
    }
    let ca = pki::read_ca(&input.certificate)?;
    let project_id = projects::id_for_slug(db, project_slug).await?;
    let id = Uuid::now_v7();
    let done = sqlx::query(
        "INSERT INTO devices.certificate_authorities
            (id, project_id, name, certificate, fingerprint, subject, not_after, state, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
         ON CONFLICT (project_id, fingerprint) DO NOTHING",
    )
    .bind(id)
    .bind(project_id)
    .bind(&name)
    .bind(&ca.der)
    .bind(&ca.fingerprint)
    .bind(&ca.subject)
    .bind(ca.not_after)
    .bind(ca_state_str(input.state.unwrap_or(CaState::Trusted)))
    .bind(actor)
    .execute(db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(Error::conflict(
            "this project already has that certificate authority",
        ));
    }
    tracing::info!(project = %project_slug, ca = %name, "certificate authority added");
    get_ca(db, project_id, id).await
}

pub async fn update_ca(
    db: &PgPool,
    project_slug: &str,
    id: Uuid,
    input: UpdateCertificateAuthority,
) -> Result<CertificateAuthority> {
    let name = input.name.as_deref().map(|n| name(n, "name")).transpose()?;
    let project_id = projects::id_for_slug(db, project_slug).await?;
    let done = sqlx::query(
        "UPDATE devices.certificate_authorities SET name = COALESCE($3, name),
                state = COALESCE($4, state)
         WHERE id = $1 AND project_id = $2",
    )
    .bind(id)
    .bind(project_id)
    .bind(name)
    .bind(input.state.map(ca_state_str))
    .execute(db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found("certificate authority not found"));
    }
    get_ca(db, project_id, id).await
}

pub async fn delete_ca(db: &PgPool, project_slug: &str, id: Uuid) -> Result<()> {
    let project_id = projects::id_for_slug(db, project_slug).await?;
    let groups: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM devices.enrollment_groups WHERE ca_id = $1 ORDER BY name",
    )
    .bind(id)
    .fetch_all(db)
    .await?;
    if !groups.is_empty() {
        return Err(Error::conflict(format!(
            "enrollment groups use this CA: {}; delete them or block the CA instead",
            groups.join(", ")
        )));
    }
    let done = sqlx::query(
        "DELETE FROM devices.certificate_authorities WHERE id = $1 AND project_id = $2",
    )
    .bind(id)
    .bind(project_id)
    .execute(db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found("certificate authority not found"));
    }
    Ok(())
}

// ---- Enrollment groups ------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct GroupRow {
    id: Uuid,
    name: String,
    description: String,
    method: String,
    ca_id: Option<Uuid>,
    ca_name: Option<String>,
    hardware_prefix: String,
    device_type: Option<String>,
    slots: Option<i32>,
    used: i64,
    codes_unused: i64,
    enabled: bool,
    last_enrolled_at: Option<OffsetDateTime>,
    created_by: String,
    created_at: OffsetDateTime,
}

impl From<GroupRow> for EnrollmentGroup {
    fn from(r: GroupRow) -> Self {
        Self {
            id: r.id,
            name: r.name,
            description: r.description,
            method: if r.method == "certificate" {
                EnrollmentMethod::Certificate
            } else {
                EnrollmentMethod::ClaimCode
            },
            ca_id: r.ca_id,
            ca_name: r.ca_name,
            hardware_prefix: r.hardware_prefix,
            device_type: r.device_type,
            slots: r.slots,
            used: r.used,
            codes_unused: r.codes_unused,
            enabled: r.enabled,
            last_enrolled_at: r.last_enrolled_at,
            created_by: r.created_by,
            created_at: r.created_at,
        }
    }
}

const SELECT_GROUPS: &str =
    "SELECT g.id, g.name, g.description, g.method, g.ca_id, c.name AS ca_name,
        g.hardware_prefix, g.device_type, g.slots,
        (SELECT count(*) FROM devices.devices d WHERE d.group_id = g.id) AS used,
        (SELECT count(*) FROM devices.claim_codes k
          WHERE k.group_id = g.id AND k.uses = 0 AND (k.expires_at IS NULL OR k.expires_at > now()))
          AS codes_unused,
        g.enabled,
        (SELECT max(e.at) FROM devices.provisioning_events e
          WHERE e.group_id = g.id AND e.outcome IN ('enrolled', 'approved')) AS last_enrolled_at,
        g.created_by, g.created_at
     FROM devices.enrollment_groups g
     LEFT JOIN devices.certificate_authorities c ON c.id = g.ca_id";

pub async fn list_groups(db: &PgPool, project_slug: &str) -> Result<Vec<EnrollmentGroup>> {
    let project_id = projects::id_for_slug(db, project_slug).await?;
    let rows: Vec<GroupRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT_GROUPS} WHERE g.project_id = $1 ORDER BY g.enabled DESC, g.created_at"
    )))
    .bind(project_id)
    .fetch_all(db)
    .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}

async fn get_group(db: &PgPool, project_id: Uuid, id: Uuid) -> Result<EnrollmentGroup> {
    let row: Option<GroupRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT_GROUPS} WHERE g.id = $1 AND g.project_id = $2"
    )))
    .bind(id)
    .bind(project_id)
    .fetch_optional(db)
    .await?;
    row.map(Into::into)
        .ok_or_else(|| Error::not_found("enrollment group not found"))
}

fn prefix(p: &str) -> Result<String> {
    let p = p.trim();
    let ok = p.len() <= 64
        && p.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if ok {
        Ok(p.to_owned())
    } else {
        Err(Error::invalid(
            "the hardware ID prefix takes up to 64 letters, digits, '.', '_' and '-'",
        ))
    }
}

fn description(d: &str) -> Result<String> {
    let d = d.trim();
    if d.chars().count() > 300 {
        return Err(Error::invalid("description must be at most 300 characters"));
    }
    Ok(d.to_owned())
}

fn slots(s: Option<i32>) -> Result<Option<i32>> {
    match s {
        Some(n) if n < 1 => Err(Error::invalid(
            "slots must be at least 1, or none for no limit",
        )),
        s => Ok(s),
    }
}

async fn device_type(db: &PgPool, project_id: Uuid, t: Option<&str>) -> Result<Option<String>> {
    let Some(t) = t.map(str::trim).filter(|t| !t.is_empty()) else {
        return Ok(None);
    };
    let known: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM devices.types WHERE project_id = $1 AND slug = $2)",
    )
    .bind(project_id)
    .bind(t)
    .fetch_one(db)
    .await?;
    if !known {
        return Err(Error::invalid(format!(
            "this project has no device type {t:?}"
        )));
    }
    Ok(Some(t.to_owned()))
}

pub async fn create_group(
    db: &PgPool,
    project_slug: &str,
    input: CreateEnrollmentGroup,
    actor: &str,
) -> Result<EnrollmentGroup> {
    let name = name(&input.name, "name")?;
    let description = description(&input.description)?;
    let prefix = prefix(&input.hardware_prefix)?;
    let slots = slots(input.slots)?;
    let project_id = projects::id_for_slug(db, project_slug).await?;
    let device_type = device_type(db, project_id, input.device_type.as_deref()).await?;
    match (input.method, input.ca_id) {
        (EnrollmentMethod::Certificate, None) => {
            return Err(Error::invalid(
                "a certificate group needs the CA it trusts (ca_id)",
            ));
        }
        (EnrollmentMethod::ClaimCode, Some(_)) => {
            return Err(Error::invalid("a claim-code group doesn't take a CA"));
        }
        (EnrollmentMethod::Certificate, Some(ca)) => {
            let state: Option<String> = sqlx::query_scalar(
                "SELECT state FROM devices.certificate_authorities WHERE id = $1 AND project_id = $2",
            )
            .bind(ca)
            .bind(project_id)
            .fetch_optional(db)
            .await?;
            match state.as_deref() {
                None => {
                    return Err(Error::not_found(
                        "certificate authority not found in this project",
                    ));
                }
                Some("blocked") => {
                    return Err(Error::invalid("that CA is blocked; trust it first"));
                }
                Some(_) => {}
            }
        }
        (EnrollmentMethod::ClaimCode, None) => {}
    }
    let id = Uuid::now_v7();
    let done = sqlx::query(
        "INSERT INTO devices.enrollment_groups
            (id, project_id, name, description, method, ca_id, hardware_prefix, device_type, slots,
             created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
         ON CONFLICT (project_id, name) DO NOTHING",
    )
    .bind(id)
    .bind(project_id)
    .bind(&name)
    .bind(description)
    .bind(method_str(input.method))
    .bind(input.ca_id)
    .bind(prefix)
    .bind(device_type)
    .bind(slots)
    .bind(actor)
    .execute(db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(Error::conflict(format!(
            "there's already a group called {name}"
        )));
    }
    tracing::info!(project = %project_slug, group = %name, "enrollment group created");
    get_group(db, project_id, id).await
}

pub async fn update_group(
    db: &PgPool,
    project_slug: &str,
    id: Uuid,
    input: UpdateEnrollmentGroup,
) -> Result<EnrollmentGroup> {
    let name = input.name.as_deref().map(|n| name(n, "name")).transpose()?;
    let description = input.description.as_deref().map(description).transpose()?;
    let prefix = input.hardware_prefix.as_deref().map(prefix).transpose()?;
    let slots_set = input.slots.is_some();
    let slots = slots(input.slots.flatten())?;
    let project_id = projects::id_for_slug(db, project_slug).await?;
    let type_set = input.device_type.is_some();
    let device_type = device_type(db, project_id, input.device_type.flatten().as_deref()).await?;
    let done = sqlx::query(
        "UPDATE devices.enrollment_groups SET name = COALESCE($3, name),
                description = COALESCE($4, description),
                hardware_prefix = COALESCE($5, hardware_prefix),
                device_type = CASE WHEN $6 THEN $7 ELSE device_type END,
                slots = CASE WHEN $8 THEN $9 ELSE slots END,
                enabled = COALESCE($10, enabled)
         WHERE id = $1 AND project_id = $2",
    )
    .bind(id)
    .bind(project_id)
    .bind(name)
    .bind(description)
    .bind(prefix)
    .bind(type_set)
    .bind(device_type)
    .bind(slots_set)
    .bind(slots)
    .bind(input.enabled)
    .execute(db)
    .await
    .map_err(|e| match &e {
        sqlx::Error::Database(d) if d.is_unique_violation() => {
            Error::conflict("there's already a group with that name")
        }
        _ => e.into(),
    })?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found("enrollment group not found"));
    }
    get_group(db, project_id, id).await
}

/// Delete a group and its claim codes; its devices stay, outside any group.
pub async fn delete_group(db: &PgPool, project_slug: &str, id: Uuid) -> Result<()> {
    let project_id = projects::id_for_slug(db, project_slug).await?;
    let done =
        sqlx::query("DELETE FROM devices.enrollment_groups WHERE id = $1 AND project_id = $2")
            .bind(id)
            .bind(project_id)
            .execute(db)
            .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found("enrollment group not found"));
    }
    Ok(())
}

/// The claim-code group `id` in `project_id`, for creating its codes.
pub(crate) async fn code_group(db: &PgPool, project_id: Uuid, id: Uuid) -> Result<()> {
    let method: Option<String> = sqlx::query_scalar(
        "SELECT method FROM devices.enrollment_groups WHERE id = $1 AND project_id = $2",
    )
    .bind(id)
    .bind(project_id)
    .fetch_optional(db)
    .await?;
    match method.as_deref() {
        None => Err(Error::not_found(
            "enrollment group not found in this project",
        )),
        Some("claim_code") => Ok(()),
        Some(_) => Err(Error::invalid(
            "that group admits by certificate, not by claim code",
        )),
    }
}
