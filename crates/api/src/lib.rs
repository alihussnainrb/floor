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
    /// `forbidden`, `rate_limited`, `internal`.
    pub code: String,
    pub message: String,
}

// ---------------------------------------------------------------------------------------------
// Identity
// ---------------------------------------------------------------------------------------------

/// A customer, or InLights itself (`inlights`). Every user belongs to at most one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Org {
    pub id: Uuid,
    pub slug: String,
    pub name: String,
    pub users: i64,
    /// Slugs of projects where this org's users hold roles.
    pub projects: Vec<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateOrg {
    pub slug: String,
    pub name: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateOrg {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrgRef {
    pub slug: String,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UserStatus {
    /// Created by an invite; becomes `active` when the link is used.
    Invited,
    Active,
    Disabled,
}

/// One role in one project, e.g. `stc` / `operator`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectRole {
    pub project: String,
    pub role: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct User {
    pub id: Uuid,
    pub email: String,
    pub name: String,
    pub org: Option<OrgRef>,
    /// InLights staff with access to the Floor console.
    pub operator: bool,
    pub status: UserStatus,
    pub roles: Vec<ProjectRole>,
    pub has_password: bool,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub last_sign_in_at: Option<OffsetDateTime>,
    /// For invited users: when the pending invite link expires.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub invite_expires_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateUser {
    pub email: String,
    pub name: String,
    #[serde(default)]
    pub org: Option<String>,
    #[serde(default)]
    pub operator: bool,
    /// Set a password directly (bootstrap, CLI). Otherwise use an invite link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    #[serde(default)]
    pub roles: Vec<ProjectRole>,
}

/// Partial update; `org: null` removes the user from their org, an absent field leaves it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateUser {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "double_option"
    )]
    pub org: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub operator: Option<bool>,
    /// Only `active` or `disabled`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<UserStatus>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetPassword {
    pub password: String,
}

/// Replaces all of a user's project roles.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetRoles {
    pub roles: Vec<ProjectRole>,
}

/// A role a project defines, e.g. `warden` for `stc`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleDef {
    pub role: String,
    #[serde(default)]
    pub description: String,
}

/// Replaces a project's role set.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetRoleDefs {
    pub roles: Vec<RoleDef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateInvite {
    pub email: String,
    pub name: String,
    #[serde(default)]
    pub org: Option<String>,
    #[serde(default)]
    pub operator: bool,
    #[serde(default)]
    pub roles: Vec<ProjectRole>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkKind {
    Invite,
    Reset,
}

/// A one-time link that lets someone set their password. `path` is relative to the console,
/// e.g. `/welcome/flk_…`. Email delivery arrives with `notify` (Phase 4).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Link {
    pub kind: LinkKind,
    pub path: String,
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Invited {
    pub user: User,
    pub link: Link,
}

/// What the public link page shows before the password is set.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LinkInfo {
    pub kind: LinkKind,
    pub email: String,
    pub name: String,
    pub org: Option<String>,
    pub operator: bool,
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UseLink {
    pub password: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoginRequest {
    pub email: String,
    pub password: String,
    /// 30-day session instead of 12 hours.
    #[serde(default)]
    pub remember: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoginResponse {
    pub token: String,
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
    pub user: User,
}

/// Who the current bearer token belongs to.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Me {
    /// The bootstrap admin token from floord's config.
    AdminToken,
    User {
        user: User,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionInfo {
    pub id: Uuid,
    /// `console` (Floor console / CLI) or `sso` (InLights sign-in used by products).
    pub kind: String,
    pub user_agent: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub last_seen_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserEvent {
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    pub kind: String,
    pub detail: String,
    pub actor: String,
}

// ---------------------------------------------------------------------------------------------
// Sign-in clients (OIDC)
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClientKind {
    /// Browser dashboard: authorization code + PKCE, no secret.
    Web,
    /// Mobile / desktop app: authorization code + PKCE, no secret, custom-scheme redirects.
    Native,
    /// Product backend: client credentials with a secret, no users involved.
    Service,
}

/// An app that signs users in through Floor (or, for `service`, calls with its own identity).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OidcClient {
    pub id: Uuid,
    pub client_id: String,
    pub name: String,
    pub kind: ClientKind,
    pub redirect_uris: Vec<String>,
    pub post_logout_redirect_uris: Vec<String>,
    pub has_secret: bool,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub secret_rotated_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateClient {
    pub client_id: String,
    pub name: String,
    pub kind: ClientKind,
    #[serde(default)]
    pub redirect_uris: Vec<String>,
    #[serde(default)]
    pub post_logout_redirect_uris: Vec<String>,
}

/// `secret` is shown once, on creation of a service client or a rotation; Floor keeps a hash.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreatedClient {
    pub client: OidcClient,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClientSecret {
    pub secret: String,
}

/// What the hosted sign-in page shows for a pending authorization.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthRequestInfo {
    pub client_name: String,
    pub project_slug: String,
    pub project_name: String,
    /// Host the user returns to, e.g. `street-lights.inlights.ai`.
    pub return_host: String,
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OidcLogin {
    pub email: String,
    pub password: String,
    #[serde(default)]
    pub remember: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OidcLoginResponse {
    /// Where the browser goes next: the product's redirect URI with `code` and `state`.
    pub redirect: String,
}

/// Lets `UpdateUser.org` tell an absent field (leave as is) from `null` (remove).
mod double_option {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(v: &Option<Option<String>>, s: S) -> Result<S::Ok, S::Error> {
        match v {
            Some(inner) => inner.serialize(s),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        d: D,
    ) -> Result<Option<Option<String>>, D::Error> {
        Option::<String>::deserialize(d).map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_user_org_distinguishes_absent_and_null() {
        let absent: UpdateUser = serde_json::from_str("{}").unwrap();
        assert_eq!(absent.org, None);
        let null: UpdateUser = serde_json::from_str(r#"{"org":null}"#).unwrap();
        assert_eq!(null.org, Some(None));
        let set: UpdateUser = serde_json::from_str(r#"{"org":"cta"}"#).unwrap();
        assert_eq!(set.org, Some(Some("cta".into())));
    }

    #[test]
    fn me_is_tagged() {
        let json = serde_json::to_value(Me::AdminToken).unwrap();
        assert_eq!(json, serde_json::json!({ "kind": "admin_token" }));
    }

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
