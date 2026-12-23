//! What devices call (no auth): claim, then exchange a key-signed assertion for a device token.
//!
//! The device token is an ES256 JWT signed with Floor's key, so floord's broker and MediaMTX verify it
//! against Floor's JWKS. Its claims carry the device's permissions:
//! - `acl`: broker rules (EMQX's format), allowing only `<project>/<hardware_id>/#`;
//! - `mediamtx_permissions`: publishing only under `<project>/<hardware_id>`.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use floor::api::{
    DeviceClaim, DeviceClaimResponse, DeviceStatus, DeviceToken, DeviceTokenRequest,
    EnrollmentOutcome,
};
use floor_core::addresses::DEVICE_TOKEN;
use floor_core::{Error, ProjectAddress, Result, projects};
use floor_identity::{IdentityState, keys};
use serde_json::{Value, json};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::codes;
use crate::provisioning::{self, Admission};
use crate::registry::{fingerprint, parse_status};

/// Device tokens last an hour; devices renew before expiry.
pub const TOKEN_TTL: i64 = 60 * 60;
/// Assertions must be short-lived.
const MAX_ASSERTION_LIFETIME: i64 = 5 * 60;
/// Cap on unreviewed claims per project, so an open claim endpoint can't flood the queue.
const MAX_PENDING: i64 = 200;

pub fn validate_hardware_id(id: &str) -> Result<()> {
    let ok = (1..=64).contains(&id.len())
        && id.starts_with(|c: char| c.is_ascii_alphanumeric())
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if ok {
        Ok(())
    } else {
        Err(Error::invalid(format!(
            "hardware_id {id:?} must be 1-64 chars of letters, digits, '.', '_' and '-'"
        )))
    }
}

fn short(s: Option<&str>, max: usize, what: &str) -> Result<Option<String>> {
    match s.map(str::trim).filter(|s| !s.is_empty()) {
        Some(v) if v.chars().count() > max => Err(Error::invalid(format!(
            "{what} must be at most {max} characters"
        ))),
        v => Ok(v.map(str::to_owned)),
    }
}

pub async fn claim(db: &sqlx::PgPool, input: DeviceClaim) -> Result<DeviceClaimResponse> {
    validate_hardware_id(&input.hardware_id)?;
    if input.public_key["kty"] != "EC" || input.public_key["crv"] != "P-256" {
        return Err(Error::invalid("public_key must be a P-256 EC JWK"));
    }
    let vk = keys::verifying_key_from_jwk(&input.public_key)
        .map_err(|_| Error::invalid("public_key isn't a valid P-256 point"))?;
    let sec1 = keys::sec1_bytes(&vk);
    let kind = short(input.kind.as_deref(), 40, "kind")?;
    let firmware = short(input.firmware_version.as_deref(), 64, "firmware_version")?;
    let project_id = projects::id_for_slug(db, &input.project).await?;
    let hw = input.hardware_id.as_str();
    // Blocked keys, certificates and CAs are refused before anything changes.
    let cert = provisioning::screen(
        db,
        project_id,
        hw,
        &sec1,
        input.certificate_chain.as_deref(),
    )
    .await?;
    let trusted_cert = cert
        .as_ref()
        .is_some_and(|c| c.problem.is_none() && c.ca.is_some());

    let mut tx = db.begin().await?;
    // The device as Floor knows it first: a re-claim (a reboot) must not spend a claim code.
    let existing: Option<(Uuid, String, Vec<u8>, Option<Uuid>)> = sqlx::query_as(
        "SELECT id, status, public_key, claim_code_id FROM devices.devices
         WHERE project_id = $1 AND hardware_id = $2 FOR UPDATE",
    )
    .bind(project_id)
    .bind(hw)
    .fetch_optional(&mut *tx)
    .await?;
    // A Free team at its cap of devices takes no new ones (a device it has may re-claim).
    if existing
        .as_ref()
        .is_none_or(|(_, status, _, _)| status == "revoked")
        && floor_core::meter::stopped(&input.project, "active_devices")
    {
        return Err(floor_core::meter::stopped_error("devices"));
    }
    let same_key = existing.as_ref().is_some_and(|(_, _, key, _)| *key == sec1);
    let has_code = existing
        .as_ref()
        .is_some_and(|(_, _, _, code)| code.is_some());
    let normalized = input
        .claim_code
        .as_deref()
        .map(codes::normalize)
        .filter(|n| !n.is_empty());
    let hint = normalized.as_deref().map(codes::hint);
    // Already claimed with this key and a code: keep that code, don't use up another.
    let code = match &normalized {
        Some(n) if !(same_key && has_code) => codes::consume(&mut tx, project_id, n).await?,
        _ => None,
    };
    let code_id = code.as_ref().map(|c| c.id);

    if let Some((id, status, key, _)) = &existing
        && status == "active"
    {
        if *key != sec1 {
            return Err(Error::conflict(
                "this hardware_id is already registered with a different key; revoke it in Floor before re-claiming",
            ));
        }
        // Same device claiming again (e.g. after a reboot): nothing changes.
        let org = org_slug(&mut tx, *id).await?;
        tx.commit().await?;
        return Ok(DeviceClaimResponse {
            device_id: *id,
            status: DeviceStatus::Active,
            key_fingerprint: fingerprint(&sec1),
            group: None,
            org,
        });
    }
    // A key proven by a registered code or a trusted certificate may replace a waiting one.
    let strong = code_id.is_some() || trusted_cert;
    if let Some((_, status, _, _)) = &existing
        && status == "pending"
        && !same_key
        && !strong
    {
        // Anyone who knows a hardware id (it's on the label) could otherwise swap the key
        // of a device waiting for approval, just before an operator approves it.
        return Err(Error::conflict(
            "this hardware_id is waiting for approval with a different key; reject that claim in Floor, or claim with a registered claim code or certificate",
        ));
    }

    let admission = provisioning::admit(
        &mut tx,
        project_id,
        hw,
        existing.as_ref().map(|e| e.0),
        provisioning::CodeProof {
            given: normalized.is_some(),
            known: code.is_some() || (same_key && has_code),
            group: code.as_ref().and_then(|c| c.group_id),
        },
        cert.as_ref(),
    )
    .await?;
    let plain_code = code
        .as_ref()
        .is_some_and(|c| c.auto_approve && c.group_id.is_none());
    let (group, reason) = match admission {
        Admission::Group(g) => (Some(g), None),
        // A code made outside any group, set to let devices in, still does.
        Admission::Quarantine(_) if plain_code => (None, None),
        Admission::Quarantine(why) => (None, Some(why)),
    };
    let admitted = reason.is_none();
    let status = if admitted { "active" } else { "pending" };
    let approved_by = match (&group, admitted) {
        (Some(g), _) => Some(format!("enrollment group {}", g.name)),
        (None, true) => Some("pre-registered claim code".to_owned()),
        _ => None,
    };
    let group_id = group.as_ref().map(|g| g.id);
    let kind = kind.or_else(|| group.as_ref().and_then(|g| g.device_type.clone()));
    let (cert_print, cert_subject, cert_issuer, ca_id) = match &cert {
        Some(c) => (
            Some(c.fingerprint.as_str()),
            Some(c.subject.as_str()),
            Some(c.issuer.as_str()),
            c.ca.as_ref().map(|(id, _, _)| *id),
        ),
        None => (None, None, None, None),
    };

    let (device_id, news) = match existing {
        Some((id, s, _, _)) if s == "pending" && same_key => {
            // The same device asking again: keep its claim (and code), note what's new.
            sqlx::query(
                "UPDATE devices.devices SET kind = COALESCE($2, kind),
                        firmware_version = COALESCE($3, firmware_version),
                        claim_code_id = COALESCE($4, claim_code_id),
                        status = $5,
                        approved_at = CASE WHEN $5 = 'active' THEN now() ELSE approved_at END,
                        approved_by = COALESCE($6, approved_by),
                        group_id = COALESCE($7, group_id),
                        cert_fingerprint = COALESCE($8, cert_fingerprint),
                        cert_subject = COALESCE($9, cert_subject),
                        cert_issuer = COALESCE($10, cert_issuer),
                        ca_id = COALESCE($11, ca_id),
                        quarantine_reason = $12,
                        attempts = attempts + 1, last_attempt_at = now()
                 WHERE id = $1",
            )
            .bind(id)
            .bind(kind.as_deref())
            .bind(firmware.as_deref())
            .bind(code_id)
            .bind(status)
            .bind(approved_by.as_deref())
            .bind(group_id)
            .bind(cert_print)
            .bind(cert_subject)
            .bind(cert_issuer)
            .bind(ca_id)
            .bind(reason.as_deref())
            .execute(&mut *tx)
            .await?;
            // Asking again while still waiting isn't news; being let in is.
            (id, admitted)
        }
        Some((id, _, _, _)) => {
            // Revoked (or waiting, with a proven key): take the new key and claim.
            sqlx::query(
                "UPDATE devices.devices SET public_key = $2, status = $3, kind = COALESCE($4, kind),
                        firmware_version = COALESCE($5, firmware_version), claim_code_hint = $6,
                        claim_code_id = $7, claimed_at = now(), revoked_at = NULL,
                        approved_at = CASE WHEN $3 = 'active' THEN now() END, approved_by = $8,
                        group_id = $9, cert_fingerprint = $10, cert_subject = $11,
                        cert_issuer = $12, ca_id = $13, quarantine_reason = $14,
                        attempts = 1, last_attempt_at = now()
                 WHERE id = $1",
            )
            .bind(id)
            .bind(&sec1)
            .bind(status)
            .bind(kind.as_deref())
            .bind(firmware.as_deref())
            .bind(hint.as_deref())
            .bind(code_id)
            .bind(approved_by.as_deref())
            .bind(group_id)
            .bind(cert_print)
            .bind(cert_subject)
            .bind(cert_issuer)
            .bind(ca_id)
            .bind(reason.as_deref())
            .execute(&mut *tx)
            .await?;
            (id, true)
        }
        None => {
            if !admitted {
                let pending: i64 = sqlx::query_scalar(
                    "SELECT count(*) FROM devices.devices WHERE project_id = $1 AND status = 'pending'",
                )
                .bind(project_id)
                .fetch_one(&mut *tx)
                .await?;
                if pending >= MAX_PENDING {
                    return Err(Error::TooManyRequests(
                        "too many devices are waiting for approval in this project".into(),
                    ));
                }
            }
            let id = Uuid::now_v7();
            sqlx::query(
                "INSERT INTO devices.devices
                    (id, project_id, hardware_id, kind, status, public_key, claim_code_hint,
                     claim_code_id, firmware_version, approved_at, approved_by, group_id,
                     cert_fingerprint, cert_subject, cert_issuer, ca_id, quarantine_reason,
                     last_attempt_at)
                 VALUES ($1, $2, $3, COALESCE($4, ''), $5, $6, $7, $8, $9,
                         CASE WHEN $5 = 'active' THEN now() END, $10, $11, $12, $13, $14, $15,
                         $16, now())",
            )
            .bind(id)
            .bind(project_id)
            .bind(hw)
            .bind(kind.as_deref())
            .bind(status)
            .bind(&sec1)
            .bind(hint.as_deref())
            .bind(code_id)
            .bind(firmware.as_deref())
            .bind(approved_by.as_deref())
            .bind(group_id)
            .bind(cert_print)
            .bind(cert_subject)
            .bind(cert_issuer)
            .bind(ca_id)
            .bind(reason.as_deref())
            .execute(&mut *tx)
            .await?;
            (id, true)
        }
    };
    // A code made for one organization puts the device there (a re-claim with another
    // organization's code moves it: the fleet changed hands).
    if let Some(code) = code_id {
        sqlx::query(
            "UPDATE devices.devices d SET org_id = c.org_id
               FROM devices.claim_codes c
              WHERE d.id = $1 AND c.id = $2 AND c.org_id IS NOT NULL",
        )
        .bind(device_id)
        .bind(code)
        .execute(&mut *tx)
        .await?;
    }
    if news {
        let proof = match (&cert, code_id) {
            (Some(c), _) if trusted_cert => format!(
                " with a certificate from {}",
                c.ca.as_ref().map_or("its CA", |(_, n, _)| n.as_str())
            ),
            (_, Some(_)) => " with a claim code".to_owned(),
            _ => String::new(),
        };
        let detail = match (&group, &reason) {
            (_, Some(why)) => format!("Quarantined: {why}."),
            (Some(g), None) => format!("Joined {}{proof}.", g.name),
            (None, None) => "Joined with a pre-registered claim code.".to_owned(),
        };
        provisioning::log(
            &mut tx,
            provisioning::Event {
                project_id,
                hardware_id: hw,
                device_id: Some(device_id),
                group_id,
                outcome: if admitted {
                    EnrollmentOutcome::Enrolled
                } else {
                    EnrollmentOutcome::Quarantined
                },
                detail: &detail,
                actor: None,
            },
        )
        .await?;
    }
    let org = org_slug(&mut tx, device_id).await?;
    tx.commit().await?;
    tracing::info!(project = %input.project, hardware_id = %hw, %status, "device claimed");
    Ok(DeviceClaimResponse {
        device_id,
        status: parse_status(status),
        key_fingerprint: fingerprint(&sec1),
        group: group.map(|g| g.name),
        org,
    })
}

/// The slug of the organization a device belongs to, if any.
async fn org_slug(tx: &mut sqlx::PgConnection, device_id: Uuid) -> Result<Option<String>> {
    Ok(sqlx::query_scalar(
        "SELECT o.slug FROM devices.devices d JOIN auth.orgs o ON o.id = d.org_id WHERE d.id = $1",
    )
    .bind(device_id)
    .fetch_optional(&mut *tx)
    .await?)
}

/// Escape a hardware ID for MediaMTX's path regex.
fn regex_escape(s: &str) -> String {
    s.chars()
        .flat_map(|c| match c {
            '.' | '-' => vec!['\\', c],
            c => vec![c],
        })
        .collect()
}

fn unverified_claims(token: &str) -> Option<Value> {
    let payload = token.split('.').nth(1)?;
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).ok()?).ok()
}

pub async fn token(s: &IdentityState, input: DeviceTokenRequest) -> Result<DeviceToken> {
    token_for(s, input, None).await
}

/// A product backend passing its device's request on: the device must be in `project`, and its
/// assertion may be addressed to `audience` (the backend's own token URL, which the device
/// signed for) as well as to Floor's.
pub struct ForBackend<'a> {
    pub project: &'a str,
    pub audience: Option<&'a str>,
}

/// Why a device gets no token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// A bad, expired or misaddressed assertion, or a device Floor doesn't know.
    Unauthorized,
    /// Claimed, waiting for an approval.
    Pending,
    /// Revoked: it must claim again.
    Revoked,
}

impl Refusal {
    pub fn code(self) -> &'static str {
        match self {
            Self::Unauthorized => "unauthorized",
            Self::Pending => "pending",
            Self::Revoked => "revoked",
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::Unauthorized => "the assertion isn't valid for a device Floor knows",
            Self::Pending => "this device is waiting for approval",
            Self::Revoked => "this device was revoked; it must claim again",
        }
    }
}

enum Fail {
    Refused(Refusal),
    Other(Error),
}

impl From<Error> for Fail {
    fn from(e: Error) -> Self {
        Self::Other(e)
    }
}

impl From<sqlx::Error> for Fail {
    fn from(e: sqlx::Error) -> Self {
        Self::Other(e.into())
    }
}

impl From<anyhow::Error> for Fail {
    fn from(e: anyhow::Error) -> Self {
        Self::Other(e.into())
    }
}

const UNAUTHORIZED: Fail = Fail::Refused(Refusal::Unauthorized);

pub async fn token_for(
    s: &IdentityState,
    input: DeviceTokenRequest,
    backend: Option<ForBackend<'_>>,
) -> Result<DeviceToken> {
    answered(checked(s, input, backend.map(Into::into)).await)
}

/// A device signing in at its project's own address: it must be one of that project's, and may
/// have signed for the token URL there.
pub async fn token_at(
    s: &IdentityState,
    input: DeviceTokenRequest,
    at: &ProjectAddress,
) -> Result<DeviceToken> {
    let aud = unverified_claims(&input.assertion)
        .and_then(|c| c["aud"].as_str().map(str::to_owned))
        .filter(|aud| at.is_url(aud, DEVICE_TOKEN));
    let through = Through {
        project: &at.project,
        audience: aud.as_deref(),
        floors: true,
    };
    answered(checked(s, input, Some(through)).await)
}

fn answered(r: std::result::Result<DeviceToken, Fail>) -> Result<DeviceToken> {
    match r {
        Ok(t) => Ok(t),
        Err(Fail::Refused(Refusal::Unauthorized)) => Err(Error::Unauthorized),
        Err(Fail::Refused(r)) => Err(Error::forbidden(r.message())),
        Err(Fail::Other(e)) => Err(e),
    }
}

/// [`token_for`] with the refusal kept apart from failures.
pub async fn token_refusable(
    s: &IdentityState,
    input: DeviceTokenRequest,
    backend: Option<ForBackend<'_>>,
) -> Result<std::result::Result<DeviceToken, Refusal>> {
    match checked(s, input, backend.map(Into::into)).await {
        Ok(t) => Ok(Ok(t)),
        Err(Fail::Refused(r)) => Ok(Err(r)),
        Err(Fail::Other(e)) => Err(e),
    }
}

/// Where a request came through, when not Floor's own address: only `project`'s devices, whose
/// assertion may be for `audience` too.
struct Through<'a> {
    project: &'a str,
    audience: Option<&'a str>,
    /// `audience` is Floor at the project's address, not the project's backend.
    floors: bool,
}

impl<'a> From<ForBackend<'a>> for Through<'a> {
    fn from(b: ForBackend<'a>) -> Self {
        Self {
            project: b.project,
            audience: b.audience,
            floors: false,
        }
    }
}

async fn checked(
    s: &IdentityState,
    input: DeviceTokenRequest,
    through: Option<Through<'_>>,
) -> std::result::Result<DeviceToken, Fail> {
    // `iss` names the device ("<project>/<hardware_id>"); its stored key then proves the claim.
    let claims = unverified_claims(&input.assertion).ok_or(UNAUTHORIZED)?;
    let iss = claims["iss"].as_str().ok_or(UNAUTHORIZED)?;
    let (slug, hardware_id) = iss.split_once('/').ok_or(UNAUTHORIZED)?;
    if through.as_ref().is_some_and(|t| t.project != slug) {
        return Err(UNAUTHORIZED);
    }

    let row: Option<(Uuid, String, Vec<u8>)> = sqlx::query_as(
        "SELECT d.id, d.status, d.public_key FROM devices.devices d
         JOIN core.projects p ON p.id = d.project_id
         WHERE p.slug = $1 AND d.hardware_id = $2",
    )
    .bind(slug)
    .bind(hardware_id)
    .fetch_optional(&s.db)
    .await?;
    let Some((device_id, status, public_key)) = row else {
        return Err(UNAUTHORIZED);
    };
    let vk = keys::verifying_key_from_sec1(&public_key)?;
    let claims = keys::verify_es256(&input.assertion, &vk).map_err(|_| UNAUTHORIZED)?;

    let now = OffsetDateTime::now_utc().unix_timestamp();
    let expected_aud = format!("{}{DEVICE_TOKEN}", s.issuer);
    let exp = claims["exp"].as_i64().ok_or(UNAUTHORIZED)?;
    let iat = claims["iat"].as_i64().unwrap_or(now);
    let aud = claims["aud"].as_str().unwrap_or_default();
    let other_aud = through.as_ref().and_then(|t| t.audience);
    if (aud != expected_aud && Some(aud) != other_aud)
        || exp <= now
        || exp - now > MAX_ASSERTION_LIFETIME + 60
        || iat > now + 60
    {
        return Err(UNAUTHORIZED);
    }
    match status.as_str() {
        "active" => {}
        "pending" => return Err(Fail::Refused(Refusal::Pending)),
        _ => {
            return Err(Fail::Refused(Refusal::Revoked));
        }
    }
    let firmware = short(input.firmware_version.as_deref(), 64, "firmware_version")?;
    // Where the device knows Floor. A backend's address isn't Floor's: nothing to note.
    let address = (aud == expected_aud || through.as_ref().is_some_and(|t| t.floors))
        .then(|| aud.strip_suffix(DEVICE_TOKEN))
        .flatten();
    sqlx::query(
        "UPDATE devices.devices SET last_token_at = now(), token_count = token_count + 1,
                firmware_version = COALESCE($2, firmware_version), address = $3
         WHERE id = $1",
    )
    .bind(device_id)
    .bind(firmware.as_deref())
    .bind(address)
    .execute(&s.db)
    .await?;

    let topics = format!("{slug}/{hardware_id}/#");
    let mqtt_username = format!("{slug}:{hardware_id}");
    let media_path = format!("{slug}/{hardware_id}");
    let key = keys::active(&s.db, &s.secrets).await?;
    let access = keys::sign(
        &key,
        &json!({
            "iss": s.issuer, "sub": format!("device:{device_id}"), "aud": "floor-device",
            "iat": now, "exp": now + TOKEN_TTL, "jti": Uuid::now_v7(), "token_use": "device",
            "project": slug, "hardware_id": hardware_id, "device_id": device_id,
            "mqtt_username": mqtt_username,
            "acl": [{ "permission": "allow", "action": "all", "topic": topics }],
            "mediamtx_permissions": [{
                "action": "publish",
                "path": format!("~^{slug}/{}(/.*)?$", regex_escape(hardware_id)),
            }],
        }),
    )?;
    Ok(DeviceToken {
        access_token: access,
        token_type: "Bearer".into(),
        expires_in: TOKEN_TTL,
        mqtt_username,
        mqtt_topics: topics,
        media_path,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hardware_ids_and_regex() {
        for ok in ["SL-GW-0142", "PC-F9-CTRL", "jetson.gate_2"] {
            assert!(validate_hardware_id(ok).is_ok(), "{ok}");
        }
        for bad in ["", "-x", "a/b", "a#", "a+b", "a b"] {
            assert!(validate_hardware_id(bad).is_err(), "{bad}");
        }
        assert_eq!(regex_escape("SL-GW.1"), "SL\\-GW\\.1");
    }
}
