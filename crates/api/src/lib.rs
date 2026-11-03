//! Request and response bodies for the Floor admin API (`/v1`).
//!
//! Kept free of server dependencies so the `floor` CLI and the TypeScript SDK generator can
//! share one definition of the wire format.

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use uuid::Uuid;

/// A product hosted on Floor (e.g. `sac`, `stc`, `sl`). The slug is the tenancy key: it is
/// also the project's MQTT topic prefix, media path prefix, blob prefix and KV namespace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub id: Uuid,
    pub slug: String,
    pub name: String,
    pub hostnames: Vec<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateProject {
    pub slug: String,
    pub name: String,
    #[serde(default)]
    pub hostnames: Vec<String>,
}

/// Partial update; `None` leaves a field unchanged. `hostnames` replaces the whole set.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateProject {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hostnames: Option<Vec<String>>,
}

/// Secret metadata. Values are write-only over the API; only Floor modules read them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretInfo {
    pub name: String,
    pub version: i32,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PutSecret {
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Health {
    pub status: HealthStatus,
    pub version: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<HealthCheck>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HealthStatus {
    Ok,
    Degraded,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthCheck {
    pub name: String,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// Every non-2xx response carries this body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorBody {
    pub error: ErrorDetail,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorDetail {
    /// Stable machine-readable code: `not_found`, `conflict`, `invalid`, `unauthorized`,
    /// `internal`.
    pub code: String,
    pub message: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_project_omits_unset_fields() {
        let body = serde_json::to_value(UpdateProject {
            name: Some("Street Lights".into()),
            hostnames: None,
        })
        .unwrap();
        assert_eq!(body, serde_json::json!({ "name": "Street Lights" }));
    }

    #[test]
    fn project_timestamps_are_rfc3339() {
        let project = Project {
            id: Uuid::nil(),
            slug: "sl".into(),
            name: "Street Lights".into(),
            hostnames: vec![],
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: OffsetDateTime::UNIX_EPOCH,
        };
        let json = serde_json::to_value(&project).unwrap();
        assert_eq!(json["created_at"], "1970-01-01T00:00:00Z");
    }
}
