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
    /// The console's colour for it, `#rrggbb`; `None` lets the console pick one from the slug.
    #[serde(default)]
    pub color: Option<String>,
    /// For an environment (e.g. `sac-staging`), the project it belongs to (`sac`). A project
    /// with no parent is its own production.
    #[serde(default)]
    pub parent: Option<String>,
    /// `production` for a project itself, else the environment's name (`staging`).
    #[serde(default = "production")]
    pub environment: String,
    /// The team (organization slug) it belongs to.
    #[serde(default)]
    pub org: Option<String>,
    /// IANA zone its schedules and its days are read in, e.g. `Europe/Berlin`.
    #[serde(default = "utc")]
    pub timezone: String,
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

fn production() -> String {
    "production".into()
}

fn utc() -> String {
    "UTC".into()
}

/// A new environment of a project: a project of its own, `<project>-<name>`, with its own data.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateEnvironment {
    /// Lowercase, e.g. `staging` or `qa`.
    pub name: String,
    /// Its addresses. Left out, each of the project's becomes `<name>.<address>`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hostnames: Option<Vec<String>>,
}

/// Partial update; `None` leaves a field unchanged. `hostnames` replaces the whole set.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateProject {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hostnames: Option<Vec<String>>,
    /// `#rrggbb`, or `""` to go back to the colour picked from the slug.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// IANA zone, e.g. `Europe/Berlin`. Schedules that name no zone move to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timezone: Option<String>,
}

/// A value apps read while they run. A secret one is write-only over the API (only Floor
/// modules read it); a plain one comes back in `value`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretInfo {
    pub name: String,
    pub version: i32,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
    #[serde(default = "yes")]
    pub secret: bool,
    /// Only for a plain value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PutSecret {
    pub value: String,
    /// False stores a plain value that the console shows. Left out, the value is a secret.
    #[serde(default = "yes")]
    pub secret: bool,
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

/// A customer, or the team that runs Floor. Every user belongs to at most one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Org {
    pub id: Uuid,
    pub slug: String,
    pub name: String,
    pub users: i64,
    /// Slugs of the projects it owns.
    pub projects: Vec<String>,
    /// `active`, or `suspended` (its people can't use the console).
    #[serde(default = "active")]
    pub status: String,
    /// Who made it (the person who onboarded, or the super admin).
    #[serde(default)]
    pub created_by: String,
    /// The super admin who approved its early-access request, if it came from one.
    #[serde(default)]
    pub approved_by: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

fn active() -> String {
    "active".into()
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
    /// `active` or `suspended`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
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
    /// Platform operators (Floor's super admins), with access to everything in the console.
    pub operator: bool,
    /// A customer: uses the console for their own team's projects.
    #[serde(default)]
    pub customer: bool,
    /// Their role in their team: `owner` or `developer`.
    #[serde(default)]
    pub team_role: Option<String>,
    /// How many passkeys they sign in with.
    #[serde(default)]
    pub passkeys: i64,
    /// The GitHub account linked for signing in.
    #[serde(default)]
    pub github: Option<String>,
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
    /// Refused: super users are accounts of their own (`/v1/admin/superusers`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub operator: bool,
    /// Their role in `org`'s team, `owner` or `developer`: they use the console for its projects.
    /// None: the account only signs in to products.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team_role: Option<String>,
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
    /// Their role in their team (`owner` or `developer`), which lets them use the console;
    /// `null` takes the console away.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "double_option"
    )]
    pub team_role: Option<Option<String>>,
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
    /// For a role this list leaves out: the role its people get instead, e.g.
    /// `{ "warden": "guard" }`. Leaving out a role people hold is refused (409) without one.
    #[serde(default)]
    pub replace: std::collections::BTreeMap<String, String>,
}

/// One of a project's roles, and how many of the project's own users hold it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleInUse {
    pub role: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub users: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateInvite {
    pub email: String,
    pub name: String,
    #[serde(default)]
    pub org: Option<String>,
    /// Refused: super users are accounts of their own (`/v1/admin/superusers`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub operator: bool,
    /// Their role in `org`'s team, `owner` or `developer`: they use the console for its projects.
    /// None: the account only signs in to products.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team_role: Option<String>,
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
    /// The account uses the console (a customer), not only products.
    #[serde(default)]
    pub customer: bool,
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
#[allow(clippy::large_enum_variant)] // a response body, made once per request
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
    /// `console` (Floor console / CLI) or `sso` (the sign-in products use).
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
    /// An AI tool (MCP client) asking to work with Floor itself, not a product's app: answered on
    /// the console's allow page, not here. `project_*` are empty then.
    #[serde(default)]
    pub platform: bool,
    /// For a platform client: `floor:read` or `floor:write`.
    #[serde(default)]
    pub scope: String,
    /// For a platform client: exactly where the browser goes back to.
    #[serde(default)]
    pub return_to: String,
    pub project_slug: String,
    pub project_name: String,
    /// Host the user returns to, e.g. `street-lights.example.com`.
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

// ---------------------------------------------------------------------------------------------
// Devices
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceStatus {
    /// Claimed, waiting for an operator.
    Pending,
    /// Can get device tokens.
    Active,
    /// Rejected or revoked; can't get tokens until it claims again and is approved.
    Revoked,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Device {
    pub id: Uuid,
    pub project: String,
    pub hardware_id: String,
    pub name: String,
    /// Free-form type, e.g. `ESP32 gateway`, `Jetson Nano`.
    pub kind: String,
    pub status: DeviceStatus,
    /// SHA-256 of the public key, as colon-separated hex.
    pub key_fingerprint: String,
    /// Arbitrary labels; `site` is shown in the console.
    pub labels: serde_json::Map<String, serde_json::Value>,
    /// The code the device presented (shortened), and whether it was pre-registered.
    pub claim_code_hint: Option<String>,
    pub claim_code_registered: bool,
    pub firmware_version: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub claimed_at: OffsetDateTime,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub approved_at: Option<OffsetDateTime>,
    pub approved_by: Option<String>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub last_token_at: Option<OffsetDateTime>,
    pub token_count: i64,
    /// MQTT topic filter the device may use, e.g. `sl/SL-GW-0142/#`.
    pub mqtt_topics: String,
    /// Connected to the broker now (floord's own).
    pub online: bool,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub connected_at: Option<OffsetDateTime>,
    /// The last message the device sent (or its last connect).
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub last_seen_at: Option<OffsetDateTime>,
    pub client_ip: Option<String>,
    /// The latest JSON the device published on `<project>/<device>/health`.
    pub health: Option<serde_json::Value>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub health_at: Option<OffsetDateTime>,
    /// The version of its type's definition the device says it speaks (`v` in its telemetry).
    #[serde(default)]
    pub type_version: Option<i32>,
    /// The Auth organization the device belongs to, if any: its id and slug. Signed-in users
    /// of that organization hear its realtime messages when the project scopes them by org.
    #[serde(default)]
    pub org_id: Option<Uuid>,
    #[serde(default)]
    pub org: Option<String>,
    /// The URL it last signed in at: its project's address (`https://sl.floor.example`) or
    /// Floor's. None for one that signs in through its product's backend.
    #[serde(default)]
    pub address: Option<String>,
    /// The hostname it last connected to MQTT at.
    #[serde(default)]
    pub mqtt_host: Option<String>,
    /// When it last published faster than Floor takes messages from one device, and so was made
    /// to wait. Its QoS 1 messages arrive later; none is lost.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub slowed_at: Option<OffsetDateTime>,
    /// When Floor last dropped a QoS 0 message of its for the same reason.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub dropped_at: Option<OffsetDateTime>,
    /// How many it has dropped in all.
    #[serde(default)]
    pub dropped_messages: i64,
}

/// One page of a device list, asked for with `limit`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DevicePage {
    pub devices: Vec<Device>,
    /// The next page's `cursor`; none on the last page.
    #[serde(default)]
    pub next: Option<String>,
}

/// How many of a project's devices match a list's filters, without the devices.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FleetCounts {
    /// Every match: the four below together.
    pub total: i64,
    /// Approved and connected now.
    pub online: i64,
    /// Approved and not connected.
    pub offline: i64,
    /// Waiting to be let in.
    pub pending: i64,
    pub revoked: i64,
    /// By type, firmware version and organization (its slug): the largest first, 200 at most.
    /// Devices without one aren't in it.
    pub kinds: Vec<FleetCount>,
    pub firmware: Vec<FleetCount>,
    pub orgs: Vec<FleetCount>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FleetCount {
    pub name: String,
    pub devices: i64,
}

/// Where a device is in its project's list, and the ones beside it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceNeighbors {
    /// From 1.
    pub at: i64,
    pub total: i64,
    pub prev: Option<DeviceNeighbor>,
    pub next: Option<DeviceNeighbor>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceNeighbor {
    pub id: Uuid,
    pub hardware_id: String,
}

/// Puts a device in one of the project's Auth organizations (by id or slug), or takes it out.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SetDeviceOrg {
    pub org: Option<String>,
}

/// One setting, desired by Floor and reported by the device.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConfigSetting {
    pub key: String,
    pub desired: Option<serde_json::Value>,
    pub reported: Option<serde_json::Value>,
    /// Desired and reported agree (settings only the device reports count as in sync).
    pub in_sync: bool,
}

/// A device's configuration: what Floor wants (published retained on `<project>/<device>/config`)
/// and what the device last reported (on `<project>/<device>/state`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceConfig {
    pub device: String,
    pub version: i32,
    pub desired: serde_json::Map<String, serde_json::Value>,
    pub reported: Option<serde_json::Map<String, serde_json::Value>>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub desired_at: Option<OffsetDateTime>,
    pub desired_by: Option<String>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub reported_at: Option<OffsetDateTime>,
    pub settings: Vec<ConfigSetting>,
    /// When the device fell behind the desired config, if it has.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub pending_since: Option<OffsetDateTime>,
}

/// Change some desired settings; others stay as they are.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PatchConfig {
    #[serde(default)]
    pub set: serde_json::Map<String, serde_json::Value>,
    #[serde(default)]
    pub remove: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SendCommand {
    /// e.g. `reboot`, `relay.set`, `lora.discover`.
    pub name: String,
    #[serde(default)]
    pub args: serde_json::Value,
    /// Seconds to wait for the device's ack, 1-3600 (default 30).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandStatus {
    /// Published; waiting for the device's ack.
    Sent,
    Acked,
    /// The device answered that it couldn't do it.
    Failed,
    TimedOut,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Command {
    pub id: Uuid,
    pub device: String,
    pub name: String,
    pub args: serde_json::Value,
    pub status: CommandStatus,
    pub timeout_secs: i32,
    #[serde(with = "time::serde::rfc3339")]
    pub sent_at: OffsetDateTime,
    pub sent_by: String,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub answered_at: Option<OffsetDateTime>,
    /// What the device sent back with its ack.
    pub result: Option<serde_json::Value>,
    pub error: Option<String>,
}

/// One stretch of being connected or not.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectionSegment {
    #[serde(with = "time::serde::rfc3339")]
    pub from: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub to: OffsetDateTime,
    pub online: bool,
    /// Why it went offline, when known.
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectionHistory {
    #[serde(with = "time::serde::rfc3339")]
    pub from: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub to: OffsetDateTime,
    pub segments: Vec<ConnectionSegment>,
    /// Share of the window spent connected, 0-1.
    pub connected_ratio: f64,
    /// Times it went offline in the window.
    pub drops: i64,
}

/// How many of a project's devices were online over a window, for the project's home chart.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FleetOnline {
    #[serde(with = "time::serde::rfc3339")]
    pub from: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub to: OffsetDateTime,
    /// Seconds between points.
    pub step: i64,
    /// Oldest first; the last point is now.
    pub points: Vec<FleetOnlinePoint>,
    /// Approved devices now (the chart's dashed line).
    pub joined: i64,
    /// The fewest online at any moment in the window, and when.
    pub lowest: Option<FleetOnlinePoint>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FleetOnlinePoint {
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    pub online: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateDevice {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Replaces all labels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub labels: Option<serde_json::Map<String, serde_json::Value>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaimCode {
    pub id: Uuid,
    pub hint: String,
    pub label: String,
    pub auto_approve: bool,
    pub max_uses: Option<i32>,
    pub uses: i32,
    pub created_by: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub expires_at: Option<OffsetDateTime>,
    /// The enrollment group the code admits into, if any.
    #[serde(default)]
    pub group_id: Option<Uuid>,
    /// The Auth organization devices claiming with it join, if any.
    #[serde(default)]
    pub org_id: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateClaimCodes {
    /// How many codes to make (1-500).
    #[serde(default = "one")]
    pub count: u32,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub auto_approve: bool,
    /// Uses per code; default 1.
    #[serde(default)]
    pub max_uses: Option<i32>,
    #[serde(default)]
    pub expires_in_days: Option<u32>,
    /// A claim-code enrollment group to admit into (its codes are always approved straight away).
    #[serde(default)]
    pub group_id: Option<Uuid>,
    /// An Auth organization (id or slug): devices that claim with these codes belong to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub org: Option<String>,
}

fn one() -> u32 {
    1
}

/// New codes, shown once (Floor keeps hashes).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreatedClaimCodes {
    pub codes: Vec<String>,
    pub claim_codes: Vec<ClaimCode>,
}

/// Sent by a device (no auth): its identity, its public key and the code on its label.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceClaim {
    pub project: String,
    pub hardware_id: String,
    /// P-256 public key as a JWK (`kty`, `crv`, `x`, `y`).
    pub public_key: serde_json::Value,
    #[serde(default)]
    pub claim_code: Option<String>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub firmware_version: Option<String>,
    /// PEM certificates: the device's own (its key, its hardware ID as the common name), then any
    /// intermediates up to one of the project's certificate authorities.
    #[serde(default)]
    pub certificate_chain: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceClaimResponse {
    pub device_id: Uuid,
    pub status: DeviceStatus,
    pub key_fingerprint: String,
    /// The enrollment group that admitted it.
    #[serde(default)]
    pub group: Option<String>,
    /// The Auth organization it belongs to (its slug), when it belongs to one.
    #[serde(default)]
    pub org: Option<String>,
}

// ---- Provisioning ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaState {
    Trusted,
    Retiring,
    Blocked,
}

/// A certificate authority a project trusts (or refuses) for device certificates.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CertificateAuthority {
    pub id: Uuid,
    pub name: String,
    /// Colon-separated SHA-256 of the certificate.
    pub fingerprint: String,
    pub subject: String,
    #[serde(with = "time::serde::rfc3339")]
    pub not_after: OffsetDateTime,
    pub state: CaState,
    /// Devices whose chain reached it.
    pub devices: i64,
    pub created_by: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateCertificateAuthority {
    pub name: String,
    /// The CA's certificate, PEM.
    pub certificate: String,
    #[serde(default)]
    pub state: Option<CaState>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateCertificateAuthority {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub state: Option<CaState>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EnrollmentMethod {
    /// A certificate chain to the group's CA.
    Certificate,
    /// One of the group's claim codes.
    ClaimCode,
}

/// How a set of new devices proves it's the project's, and what they get when they join.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnrollmentGroup {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub method: EnrollmentMethod,
    pub ca_id: Option<Uuid>,
    pub ca_name: Option<String>,
    /// Only hardware IDs starting with this; empty for any.
    pub hardware_prefix: String,
    pub device_type: Option<String>,
    /// How many devices it admits; `None` for no limit.
    pub slots: Option<i32>,
    /// Devices in the group.
    pub used: i64,
    /// Claim codes not yet used (claim-code groups).
    pub codes_unused: i64,
    pub enabled: bool,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub last_enrolled_at: Option<OffsetDateTime>,
    pub created_by: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateEnrollmentGroup {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub method: EnrollmentMethod,
    #[serde(default)]
    pub ca_id: Option<Uuid>,
    #[serde(default)]
    pub hardware_prefix: String,
    #[serde(default)]
    pub device_type: Option<String>,
    #[serde(default)]
    pub slots: Option<i32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateEnrollmentGroup {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub hardware_prefix: Option<String>,
    /// `null` clears it; absent leaves it.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "double_option"
    )]
    pub device_type: Option<Option<String>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "double_option"
    )]
    pub slots: Option<Option<i32>>,
    #[serde(default)]
    pub enabled: Option<bool>,
}

/// A device nothing admitted, waiting for an operator.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuarantinedDevice {
    pub id: Uuid,
    pub hardware_id: String,
    pub kind: String,
    pub reason: String,
    pub key_fingerprint: String,
    pub claim_code_hint: Option<String>,
    pub cert_subject: Option<String>,
    pub cert_issuer: Option<String>,
    /// The project's CA its chain reached, if any.
    pub ca_name: Option<String>,
    pub attempts: i32,
    pub client_ip: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub first_seen_at: OffsetDateTime,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub last_attempt_at: Option<OffsetDateTime>,
}

/// Let a quarantined device in, into a group if given.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AdmitDevice {
    #[serde(default)]
    pub group_id: Option<Uuid>,
}

/// Refuse a quarantined device: its key (and certificate) are blocked in the project.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RejectDevice {
    #[serde(default)]
    pub reason: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EnrollmentOutcome {
    Enrolled,
    Quarantined,
    Approved,
    Rejected,
    Refused,
}

/// One provisioning attempt or decision.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnrollmentEvent {
    pub id: Uuid,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    pub hardware_id: String,
    pub device_id: Option<Uuid>,
    pub group: Option<String>,
    pub outcome: EnrollmentOutcome,
    pub detail: String,
    pub actor: Option<String>,
    /// Times it happened (repeated refusals within the hour count here).
    pub count: i32,
}

/// A device proves it holds its key with a short-lived ES256 JWT (`assertion`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceTokenRequest {
    pub assertion: String,
    #[serde(default)]
    pub firmware_version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceToken {
    pub access_token: String,
    pub token_type: String,
    pub expires_in: i64,
    /// Use as the MQTT username, with the token as the password.
    pub mqtt_username: String,
    pub mqtt_topics: String,
    pub media_path: String,
}

// --- device types ---------------------------------------------------------------------------

/// How a telemetry field's numbers behave.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldKind {
    Float,
    Int,
    /// Only goes up; a drop is a reset, flagged rather than stored as a drop.
    Counter,
    /// Stored as 1 or 0.
    Bool,
}

/// One value a device reports.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TelemetryField {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    #[serde(rename = "type")]
    pub kind: FieldKind,
    /// The healthy range.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect: Option<[f64; 2]>,
    /// The healthy range while the device is on, and while it's off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect_on: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect_off: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alert_over: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alert_under: Option<f64>,
    /// Seconds the value must stay past `alert_over`/`alert_under`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alert_for_secs: Option<u64>,
    /// Where in the device's message the value is, as a dotted path, when not at its name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// Multiply, then divide, what the device sends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mul: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub div: Option<f64>,
    /// The field's old name: devices still sending it are read as this field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub renamed_from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingKind {
    Bool,
    Int,
    Float,
    String,
    Duration,
    Schedule,
    Enum,
}

/// Something Floor asks a device to use, which the device reports back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SettingDef {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: SettingKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<serde_json::Value>,
    /// Lowest and highest allowed (numbers, or durations as text like `30s`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub range: Option<[serde_json::Value; 2]>,
    /// The choices of an `enum`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArgKind {
    Int,
    Float,
    Bool,
    String,
    Duration,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommandArg {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: ArgKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommandDef {
    pub name: String,
    #[serde(default)]
    pub args: Vec<CommandArg>,
    /// Seconds to wait for the device's answer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_secs: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retries: Option<u32>,
    /// Ask the operator before sending it.
    #[serde(default)]
    pub confirm: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// A device type's definition, as published from its TOML file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TypeDefinition {
    pub name: String,
    pub version: i32,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub telemetry: Vec<TelemetryField>,
    #[serde(default)]
    pub settings: Vec<SettingDef>,
    #[serde(default)]
    pub commands: Vec<CommandDef>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TypeChange {
    First,
    /// Devices on the previous version still fit.
    Compatible,
    /// Devices on the previous version send or take something else.
    Breaking,
}

/// A device type at a glance.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceType {
    pub slug: String,
    pub name: String,
    pub description: String,
    pub version: i32,
    pub fields: usize,
    pub settings: usize,
    pub commands: usize,
    /// Devices of this type (any status but revoked).
    pub devices: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub published_at: OffsetDateTime,
    pub published_by: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TypeVersion {
    pub version: i32,
    pub change: TypeChange,
    pub changes: Vec<String>,
    pub published_by: String,
    #[serde(with = "time::serde::rfc3339")]
    pub published_at: OffsetDateTime,
    /// Devices that say they speak this version.
    pub devices: i64,
}

/// The fleet's middle value for a field, from each device's latest report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FieldNow {
    pub field: String,
    pub median: f64,
    pub devices: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceTypeDetail {
    pub slug: String,
    pub definition: TypeDefinition,
    pub source: String,
    /// Newest first.
    pub versions: Vec<TypeVersion>,
    pub devices: i64,
    /// Devices of this type that haven't said which version they speak.
    pub devices_unversioned: i64,
    pub now: Vec<FieldNow>,
}

/// A definition to check or publish, as TOML.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PublishType {
    pub source: String,
}

/// What publishing would do.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TypeCheck {
    pub definition: TypeDefinition,
    pub change: TypeChange,
    pub changes: Vec<String>,
    /// Devices that speak an older version than this one.
    pub devices_behind: i64,
}

// --- telemetry --------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Aggregate {
    #[default]
    Avg,
    Min,
    Max,
    Sum,
    Count,
}

/// A question about one telemetry field across devices.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TelemetryQuery {
    pub field: String,
    #[serde(default)]
    pub agg: Aggregate,
    /// `type`, `device`, or `label:<key>` (e.g. `label:area`); none puts every device in one line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_by: Option<String>,
    /// Only devices of this type.
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Only devices with all of these labels.
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub labels: serde_json::Map<String, serde_json::Value>,
    /// Only these devices (hardware ids).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub devices: Vec<String>,
    /// `1h`, `24h`, `7d` or `30d` back from now.
    #[serde(default = "day")]
    pub range: String,
    /// Also compare with the same stretch on the 7 days before (ranges up to 24 hours).
    #[serde(default)]
    pub compare_usual: bool,
}

fn day() -> String {
    "24h".to_owned()
}

/// Each group's devices, by their newest reading.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GroupNow {
    pub devices: i64,
    /// Devices that reported in the last 30 minutes.
    pub reporting: i64,
    pub avg: Option<f64>,
    pub min: Option<f64>,
    pub min_device: Option<String>,
    pub max: Option<f64>,
    pub max_device: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelemetryGroup {
    pub key: String,
    /// `[unix seconds, value]`, oldest first.
    pub points: Vec<(i64, f64)>,
    /// The same buckets, averaged over the 7 stretches before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usual: Option<Vec<(i64, f64)>>,
    /// The whole range against the usual, e.g. 0.06 for 6% above.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vs_usual: Option<f64>,
    pub now: GroupNow,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelemetryResult {
    pub field: String,
    pub unit: Option<String>,
    pub agg: Aggregate,
    /// `raw`, `5m` or `1h`: what the buckets were read from.
    pub tier: String,
    pub bucket_secs: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub from: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub to: OffsetDateTime,
    pub groups: Vec<TelemetryGroup>,
    /// The query Floor ran, with its values filled in, to read or copy.
    pub sql: String,
    pub took_ms: u64,
}

/// What can be asked: fields across the project's types, and the labels devices carry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelemetryCatalog {
    pub fields: Vec<CatalogField>,
    pub types: Vec<CatalogType>,
    /// Label keys on the project's devices, most used first.
    pub label_keys: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogField {
    pub name: String,
    pub unit: Option<String>,
    #[serde(rename = "type")]
    pub kind: FieldKind,
    /// Type slugs that declare it.
    pub types: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CatalogType {
    pub slug: String,
    pub name: String,
}

// --- device rules -------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompareOp {
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
    /// Outside `[value, value2]`.
    Outside,
    /// Inside `[value, value2]`.
    Inside,
}

/// What starts a rule: a telemetry field arriving, or a device's side of a geofence (its
/// condition then is `inside` or `outside`), from one device type or any.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RuleTrigger {
    /// The field; empty for a geofence rule.
    #[serde(default)]
    pub telemetry: String,
    /// A geofence's name: the rule watches which side of it devices are on (1 inside, 0 out).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub geofence: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_type: Option<String>,
}

/// What must hold, and for how long, before the rule fires.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RuleCondition {
    pub op: CompareOp,
    pub value: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value2: Option<f64>,
    /// Seconds it must keep holding; 0 fires on the first reading.
    #[serde(default)]
    pub for_secs: u64,
    /// Only while this field (or message key) is true; `!name` for while it's false.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub only_if: Option<String>,
    /// A gap in readings longer than this starts the waiting over; none ignores gaps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gap_secs: Option<u64>,
}

/// One alert per device; it clears once the condition has stopped holding this long.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RuleGroup {
    pub clear_after_secs: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum RuleAction {
    /// An alert in the console's inbox, cleared with the rule.
    OpenAlert {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        severity: Option<AlertSeverity>,
        /// `{device}`, `{value}`, any field (`{power_w}`) or label (`{site}`) are filled in.
        title: String,
    },
    /// A message through the project's messaging.
    Notify {
        channel: Channel,
        /// A phone number, an email address, or a user's push token, by channel.
        to: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        template: Option<String>,
    },
    /// An event to the project's webhook endpoints that subscribe to it.
    Webhook {
        #[serde(default = "rule_fired")]
        event: String,
    },
}

fn rule_fired() -> String {
    "rule.fired".to_owned()
}

/// A device rule, as its TOML file says it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RuleDefinition {
    pub name: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub severity: AlertSeverity,
    #[serde(default)]
    pub description: String,
    pub trigger: RuleTrigger,
    pub condition: RuleCondition,
    pub group: RuleGroup,
    #[serde(default)]
    pub actions: Vec<RuleAction>,
}

/// A rule's definition, from either its TOML or its fields; Floor answers with both.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RuleInput {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<RuleDefinition>,
    /// Where the flow editor drew each node (ignored by the engine).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleChecked {
    pub definition: RuleDefinition,
    pub source: String,
    /// Devices it would watch now.
    pub devices: i64,
}

/// One time a rule fired for a device.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleFiring {
    pub device: String,
    pub title: String,
    pub value: Option<f64>,
    #[serde(with = "time::serde::rfc3339")]
    pub since: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub fired_at: OffsetDateTime,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub cleared_at: Option<OffsetDateTime>,
    /// What each action did, e.g. `alert opened`, `sms sent`, `webhook: 2 endpoints`.
    pub actions: Vec<String>,
    /// Labels of the device (its site, area…).
    pub labels: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleSummary {
    pub name: String,
    pub enabled: bool,
    pub severity: AlertSeverity,
    pub description: String,
    pub trigger: RuleTrigger,
    pub version: i32,
    pub firing: i64,
    pub fired_30d: i64,
    pub updated_by: String,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleVersion {
    pub version: i32,
    pub changed_by: String,
    #[serde(with = "time::serde::rfc3339")]
    pub changed_at: OffsetDateTime,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleDetail {
    pub definition: RuleDefinition,
    pub source: String,
    pub layout: serde_json::Value,
    pub version: i32,
    pub updated_by: String,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
    /// Devices it watches now, and their readings of the trigger field in the last day.
    pub devices: i64,
    pub readings_24h: i64,
    /// Open now.
    pub firing: Vec<RuleFiring>,
    /// The last 30 days, newest first (at most 50).
    pub recent: Vec<RuleFiring>,
    pub fired_30d: i64,
    pub versions: Vec<RuleVersion>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleTest {
    #[serde(flatten)]
    pub rule: RuleInput,
    /// How far back to replay: 24 (default) or 168 hours.
    #[serde(default)]
    pub hours: Option<u32>,
}

/// What a rule would have done over stored readings.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleTestResult {
    pub hours: u32,
    pub devices: i64,
    pub readings: i64,
    /// The readings were more than the replay reads; the oldest were left out.
    pub truncated: bool,
    pub took_ms: u64,
    /// Each time it would have fired.
    pub fires: Vec<RuleFiring>,
    /// Devices firing, per slice of the range (48 slices).
    pub timeline: Vec<(i64, i64)>,
}

// --- device positions and geofences --------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PositionSource {
    /// Devices send it in telemetry.
    Reported,
    /// Each device is placed by hand.
    Set,
    /// Devices of the type stay off the map.
    #[default]
    None,
}

/// How a device type's devices get a position.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TypePosition {
    pub source: PositionSource,
    /// Telemetry fields, for `reported`: latitude and longitude in degrees, and optionally the
    /// accuracy in metres, the heading in degrees and the speed in km/h.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lat: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accuracy: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heading: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed: Option<String>,
    /// The trail is kept this many days (1-365), a point only after moving this far (0-1000 m).
    #[serde(default = "thirty")]
    pub keep_days: i32,
    #[serde(default = "twenty_five")]
    pub min_move_m: i32,
}

fn thirty() -> i32 {
    30
}

fn twenty_five() -> i32 {
    25
}

impl Default for TypePosition {
    fn default() -> Self {
        Self {
            source: PositionSource::None,
            lat: None,
            lon: None,
            accuracy: None,
            heading: None,
            speed: None,
            keep_days: 30,
            min_move_m: 25,
        }
    }
}

/// A type's position settings, with how its devices are doing.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TypePositionDetail {
    pub position: TypePosition,
    /// Whether it was ever saved (else `position` is what Floor suggests).
    pub saved: bool,
    /// Active devices of the type, and how many have a position / reported one in the last hour.
    pub devices: i64,
    pub placed: i64,
    pub reported_1h: i64,
    /// The device whose position is oldest, and when it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stalest: Option<(String, i64)>,
}

/// A device on the map.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MapDevice {
    pub id: Uuid,
    pub hardware_id: String,
    pub name: String,
    pub kind: String,
    pub online: bool,
    /// A rule is firing for it.
    pub alerting: bool,
    pub lat: f64,
    pub lon: f64,
    pub accuracy_m: Option<f32>,
    pub heading: Option<f32>,
    pub speed_kmh: Option<f32>,
    pub source: PositionSource,
    #[serde(with = "time::serde::rfc3339")]
    pub ts: OffsetDateTime,
    /// Geofences it's inside.
    pub geofences: Vec<String>,
    /// What the firing rules say, newest first.
    pub alerts: Vec<String>,
    /// When it was last heard from.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub last_seen_at: Option<OffsetDateTime>,
    /// Its `site` label.
    #[serde(default)]
    pub site: Option<String>,
}

/// A device type, as the map shows it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MapType {
    pub slug: String,
    pub name: String,
    pub source: PositionSource,
    pub devices: i64,
    pub placed: i64,
    /// Telemetry fields that look like a latitude and a longitude, for a type that has no
    /// position yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggested: Option<(String, String)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GeofenceShape {
    Polygon,
    Circle,
}

/// An area on the map whose crossings rules can act on.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeofenceInput {
    pub title: String,
    pub shape: GeofenceShape,
    /// A polygon's corners `[lon, lat]` (3-200, not closed); a circle's centre (one point).
    pub points: Vec<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius_m: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_type: Option<String>,
    #[serde(default = "thirty")]
    pub dwell_secs: i32,
    /// Only when creating: the name rules use; else made from the title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Geofence {
    pub name: String,
    pub title: String,
    pub shape: GeofenceShape,
    pub points: Vec<[f64; 2]>,
    pub radius_m: Option<f64>,
    pub device_type: Option<String>,
    pub dwell_secs: i32,
    /// Square metres.
    pub area_m2: f64,
    /// Devices inside now.
    pub inside: i64,
    pub crossings_today: i64,
    /// Rules started by it: name, and the side they watch (`inside`/`outside`) and for how long.
    pub rules: Vec<GeofenceRule>,
    pub updated_by: String,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeofenceRule {
    pub name: String,
    pub inside: bool,
    pub for_secs: u64,
    pub enabled: bool,
}

/// A device arrived in or left a geofence.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Crossing {
    pub geofence: String,
    pub geofence_title: String,
    pub device: String,
    pub arrived: bool,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
}

/// One point a device passed.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrailPoint {
    pub lat: f64,
    pub lon: f64,
    pub speed_kmh: Option<f32>,
    #[serde(with = "time::serde::rfc3339")]
    pub ts: OffsetDateTime,
}

/// A device placed by hand.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetPosition {
    pub lat: f64,
    pub lon: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Basemap {
    /// openfreemap.org: free, no key.
    #[default]
    Openfreemap,
    /// A MapLibre style URL from a provider.
    Style,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MapTheme {
    Light,
    Dark,
    /// Follows the console's.
    #[default]
    Auto,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MapView {
    pub lat: f64,
    pub lon: f64,
    pub zoom: f64,
}

/// What a project's maps draw on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct MapSettings {
    #[serde(default)]
    pub basemap: Basemap,
    /// For `style`: the style URL; `{key}` in it is filled with `style_key`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style_url: Option<String>,
    /// A browser key from the provider: every visitor's browser sees it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style_key: Option<String>,
    #[serde(default)]
    pub theme: MapTheme,
    /// Where maps open; none fits all devices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_view: Option<MapView>,
    /// `km` or `mi`.
    #[serde(default = "km")]
    pub units: String,
}

fn km() -> String {
    "km".to_owned()
}

/// Everything the project's map draws.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectMap {
    pub devices: Vec<MapDevice>,
    pub geofences: Vec<Geofence>,
    pub types: Vec<MapType>,
    pub settings: MapSettings,
}

/// How long a project keeps telemetry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelemetryRetention {
    /// Every reading as the device sent it, 1-90 days.
    pub raw_days: i32,
    /// 5-minute rollups (avg, min, max, count per device), 7-1830 days.
    pub rollup_days: i32,
    /// Hourly rollups; `None` keeps them forever.
    pub hourly_days: Option<i32>,
    #[serde(default)]
    pub updated_by: String,
}

// --- data: project databases and caches --------------------------------------------------------

/// A project's Postgres database and the role its product connects as.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Database {
    pub project: String,
    pub name: String,
    pub role: String,
    /// `host:port` products connect to.
    pub host: String,
    pub extensions: Vec<String>,
    pub connection_limit: i32,
    /// Live figures; `None` when the server couldn't be reached or the database is gone.
    pub size_bytes: Option<i64>,
    pub connections: Option<i64>,
    /// `false` when Floor has a record but the database no longer exists on the server.
    pub present: Option<bool>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub created_by: String,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub password_rotated_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CreateDatabase {
    /// From `DatabaseServer.extensions`, e.g. `timescaledb`, `postgis`, `vector`.
    #[serde(default)]
    pub extensions: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection_limit: Option<i32>,
}

/// Extensions are only ever added; Floor doesn't drop them.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateDatabase {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub add_extensions: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection_limit: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Extension {
    pub name: String,
    pub label: String,
    /// Version the server can install; `None` when it isn't available there.
    pub version: Option<String>,
}

/// Floor's own database, on the server Floor itself uses.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlatformDatabase {
    pub name: String,
    pub size_bytes: i64,
    pub connections: i64,
}

/// The Postgres server holding project databases.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DatabaseServer {
    pub host: String,
    pub reachable: bool,
    pub error: Option<String>,
    pub version: Option<String>,
    pub connections: Option<i64>,
    pub max_connections: Option<i64>,
    pub extensions: Vec<Extension>,
    pub databases: Vec<Database>,
    pub platform: Option<PlatformDatabase>,
}

/// A project's Valkey user. Its keys and pub/sub channels must start with `key_prefix`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cache {
    pub project: String,
    pub username: String,
    pub key_prefix: String,
    pub host: String,
    pub clients: Option<i64>,
    /// `false` when Valkey lost the user (e.g. a restart); Floor recreates it within a minute.
    pub present: Option<bool>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub created_by: String,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub password_rotated_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheServer {
    /// `false` when floord has no `data.valkey_url`.
    pub configured: bool,
    pub host: String,
    pub reachable: bool,
    pub error: Option<String>,
    pub version: Option<String>,
    pub used_memory_bytes: Option<i64>,
    /// 0 means no limit.
    pub max_memory_bytes: Option<i64>,
    pub clients: Option<i64>,
    pub caches: Vec<Cache>,
}

/// How a product connects. Shown on request; Floor keeps the password sealed.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Connection {
    pub url: String,
    pub host: String,
    pub username: String,
    pub password: String,
    /// The database name, or the Valkey key prefix.
    pub namespace: String,
}

// --- data: KV and blob storage -----------------------------------------------------------------

/// A key in a project's KV namespace (the value itself is fetched separately).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KvKey {
    pub key: String,
    pub size: i64,
    pub content_type: String,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub expires_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KvPage {
    pub keys: Vec<KvKey>,
    /// Pass as `after` for the next page; `None` on the last one.
    pub next: Option<String>,
}

/// Keys that start the same way, up to the first `:` or `/`: `session:` for `session:ab12`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KvPrefix {
    /// Empty for the keys with neither.
    pub prefix: String,
    pub keys: i64,
    pub bytes: i64,
    /// How many of them expire.
    pub expiring: i64,
}

/// A project's KV namespace with its durable keys, and the keys in its Valkey cache prefix.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KvNamespace {
    pub project: String,
    pub keys: i64,
    pub bytes: i64,
    /// Reads in the last full minute, counted by this floord.
    pub reads_per_minute: u64,
    /// Keys under `<project>:` in Valkey, counted about once a minute; `None` when unknown.
    pub cached_keys: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlobObject {
    /// Relative to the project's prefix.
    pub key: String,
    pub size: u64,
    pub last_modified: Option<String>,
    pub etag: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlobPage {
    pub objects: Vec<BlobObject>,
    /// Pass as `after` for the next page; `None` on the last one.
    pub next: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UploadUrlRequest {
    pub key: String,
    /// The upload's exact size in bytes (required; up to 5 GiB). The URL is signed for it, so
    /// the store refuses a body of any other length, and it counts toward the project's quota.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    /// When set, the upload must send this exact `Content-Type`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    /// Seconds, 1 to 604800 (7 days). Default 900.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_in: Option<u64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DownloadUrlRequest {
    pub key: String,
    /// Seconds, 1 to 604800 (7 days). Default 3600.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_in: Option<u64>,
    /// Download it under this name (`Content-Disposition: attachment`), not the key's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filename: Option<String>,
}

/// A presigned S3 request: send `method` to `url` with `headers`, no Floor credentials needed.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignedUrl {
    pub url: String,
    pub method: String,
    pub headers: std::collections::BTreeMap<String, String>,
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
}

/// Start a resumable upload: S3 multipart, with each part (5 MiB or more, except the last)
/// uploaded straight to storage through its own signed URL.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CreateMultipart {
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    /// The whole file's exact size in bytes (required).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    /// Bytes per part, 5 MiB to 5 GiB; every part but the last is exactly this. Default 16 MiB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part_size: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Multipart {
    pub key: String,
    pub upload_id: String,
    /// Bytes per part (the last may be shorter); each part's URL is signed for its length.
    #[serde(default)]
    pub part_size: u64,
    /// How many parts the upload has.
    #[serde(default)]
    pub parts: u16,
}

/// Signed URLs for parts `1..=parts` (or the ones listed in `part_numbers`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SignParts {
    pub key: String,
    pub upload_id: String,
    pub part_numbers: Vec<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_in: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignedPart {
    pub part_number: u16,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignedParts {
    pub parts: Vec<SignedPart>,
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
}

/// What the store answered for an uploaded part (its `ETag` header).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UploadedPart {
    pub part_number: u16,
    pub etag: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CompleteMultipart {
    pub key: String,
    pub upload_id: String,
    /// Omit to use every part the store has (lets a client resume without keeping ETags).
    #[serde(default)]
    pub parts: Vec<UploadedPart>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MultipartRef {
    pub key: String,
    pub upload_id: String,
}

/// Objects under `<project>/<prefix>` older than `delete_after_days` are deleted (hourly).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlobRule {
    pub prefix: String,
    pub delete_after_days: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlobPrefix {
    pub project: String,
    pub bytes: Option<u64>,
    pub objects: Option<u64>,
    pub rules: Vec<BlobRule>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlobStore {
    /// `false` when floord has no `data.blob` settings.
    pub configured: bool,
    pub provider: String,
    pub bucket: String,
    pub endpoint: String,
    pub reachable: bool,
    pub error: Option<String>,
    pub total_bytes: Option<u64>,
    pub total_objects: Option<u64>,
    /// When usage was last counted (every 15 minutes, or on request).
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub scanned_at: Option<OffsetDateTime>,
    /// Every file from before then also has a copy off the server. Unset when files aren't copied.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub backed_up_at: Option<OffsetDateTime>,
    pub prefixes: Vec<BlobPrefix>,
}

// --- webhooks ------------------------------------------------------------------------------

/// A product URL Floor sends events to.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebhookEndpoint {
    pub id: Uuid,
    pub project: String,
    pub url: String,
    pub description: String,
    /// Event types or patterns (`device.*`); empty means every event.
    pub events: Vec<String>,
    pub enabled: bool,
    /// Last characters of the signing secret, to tell secrets apart.
    pub secret_hint: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub created_by: String,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub last_delivery_at: Option<OffsetDateTime>,
    /// Finished deliveries in the last 24 hours, and how many of them succeeded.
    pub deliveries_24h: i64,
    pub delivered_24h: i64,
    /// Deliveries that ran out of attempts and wait for a redelivery.
    pub failed: i64,
    pub retrying: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CreateWebhook {
    pub url: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub events: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateWebhook {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub events: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
}

/// The signing secret, shown once (when the endpoint is created or the secret rotated).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebhookSecret {
    pub endpoint: WebhookEndpoint,
    pub secret: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryStatus {
    Pending,
    Delivered,
    Retrying,
    /// Out of attempts (8 over 24 hours); redeliver by hand.
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebhookDelivery {
    pub id: Uuid,
    pub event_id: Uuid,
    pub event: String,
    pub project: String,
    pub endpoint_id: Uuid,
    pub url: String,
    pub status: DeliveryStatus,
    pub attempts: i32,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub next_attempt_at: Option<OffsetDateTime>,
    pub last_status_code: Option<i32>,
    pub last_error: Option<String>,
    pub last_latency_ms: Option<i32>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub delivered_at: Option<OffsetDateTime>,
}

/// One delivery with what was sent and what came back.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebhookDeliveryDetail {
    #[serde(flatten)]
    pub delivery: WebhookDelivery,
    /// The JSON body Floor posts.
    pub body: serde_json::Value,
    /// Response body of the last attempt (first 2 KB).
    pub last_response: Option<String>,
}

// --- notify: messages, templates, email ------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Channel {
    Email,
    Sms,
    /// Push notifications to a person's devices (Expo, Firebase or Apple).
    Push,
    /// WhatsApp, through the project's numbers on Meta's Cloud API.
    Whatsapp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageStatus {
    Queued,
    Sending,
    /// The provider accepted it.
    Sent,
    Delivered,
    Read,
    Failed,
    /// An inbound message.
    Received,
}

/// `POST /v1/projects/{slug}/messages`: a template with variables, or a subject and text.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SendMessage {
    pub channel: Option<Channel>,
    pub to: String,
    /// A sender address of the project; defaults to its first sender.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
    /// `en` or `ur`; defaults to English, else the template's only language.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub vars: serde_json::Map<String, serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub html: Option<String>,
    /// The same key again within the log's 30 days returns the first message instead of a new one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idempotency_key: Option<String>,
    /// Push only: JSON handed to the app with the notification (about 4 KB at most).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
}

/// One step in a message's life.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageEvent {
    pub status: MessageStatus,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Message {
    pub id: Uuid,
    /// None for the platform's own mail.
    pub project: Option<String>,
    pub channel: Channel,
    /// `out` or `in`.
    pub direction: String,
    pub status: MessageStatus,
    pub to: String,
    pub from: String,
    pub from_name: String,
    pub template: Option<String>,
    pub template_version: Option<i32>,
    pub lang: Option<String>,
    pub subject: Option<String>,
    /// The start of the text body.
    pub preview: String,
    pub attempts: i32,
    pub error: Option<String>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub next_attempt_at: Option<OffsetDateTime>,
    pub sent_by: String,
    pub idempotency_key: Option<String>,
    /// The provider it went out through; None for Floor's built-in email and push.
    #[serde(default)]
    pub provider: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
    pub events: Vec<MessageEvent>,
}

/// A message with its full bodies.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageDetail {
    #[serde(flatten)]
    pub message: Message,
    pub text: String,
    pub html: Option<String>,
    pub provider_ref: Option<String>,
    /// Push: the JSON data sent with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
    /// Push: each device it went to.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub devices: Vec<PushDelivery>,
}

/// A push message on one device: `sent` (the provider took it), `delivered` (Apple or Google
/// took it from Expo) or `failed`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PushDelivery {
    pub token: String,
    #[serde(default)]
    pub kind: PushKind,
    pub device: String,
    pub platform: Option<String>,
    pub status: String,
    pub error: Option<String>,
}

/// A product's app on one device, as registered by its backend.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PushToken {
    pub id: Uuid,
    pub project: String,
    /// `ExponentPushToken[…]`, a Firebase registration token or an Apple device token.
    pub token: String,
    #[serde(default)]
    pub kind: PushKind,
    /// The product's id for the person; send to `user:<user>`.
    pub user: String,
    pub platform: Option<String>,
    pub device: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub last_seen_at: OffsetDateTime,
    /// Set when the app was removed from the device; it gets no more pushes.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub disabled_at: Option<OffsetDateTime>,
    pub disabled_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegisterPushToken {
    pub token: String,
    /// Which service the token is for; Expo tokens are recognised without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<PushKind>,
    pub user: String,
    /// `ios`, `android` or `web`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
    /// A name for the device, e.g. `Pixel 8`.
    #[serde(default)]
    pub device: String,
}

/// Message counts by status over the log's 30 days, and how many went out in the last day.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MessageStats {
    pub total: i64,
    pub queued: i64,
    pub sent: i64,
    pub delivered: i64,
    pub read: i64,
    pub failed: i64,
    pub received: i64,
    /// Messages the project sent in the last 24 hours, whatever became of them.
    #[serde(default)]
    pub sent_24h: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TemplateVariable {
    pub name: String,
    #[serde(default)]
    pub required: bool,
    /// Used for test sends and previews.
    #[serde(default)]
    pub sample: String,
}

/// One language of a template. `{{name}}` marks a variable.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TemplateContent {
    /// Email only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    pub text: String,
    /// Email only; without it the email is plain text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub html: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Template {
    pub id: Uuid,
    pub project: String,
    pub name: String,
    pub channel: Channel,
    pub description: String,
    /// By language: `en`, `ur`.
    pub content: std::collections::BTreeMap<String, TemplateContent>,
    pub variables: Vec<TemplateVariable>,
    /// Goes up by one on every save.
    pub version: i32,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
    pub updated_by: String,
    pub sent_today: i64,
}

/// Create a template, or save a new version of it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PutTemplate {
    pub channel: Channel,
    #[serde(default)]
    pub description: String,
    pub content: std::collections::BTreeMap<String, TemplateContent>,
    #[serde(default)]
    pub variables: Vec<TemplateVariable>,
}

/// Send a template with its sample variables.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestTemplate {
    pub to: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
}

/// One DNS record a sending domain needs.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DnsRecord {
    /// `SPF`, `DKIM` or `DMARC`.
    pub purpose: String,
    pub kind: String,
    pub name: String,
    pub value: String,
    pub ok: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmailDomain {
    pub id: Uuid,
    /// None for the platform's own domain.
    pub project: Option<String>,
    pub domain: String,
    /// `pass`, `missing` or `mismatch`.
    pub spf: String,
    pub dkim: String,
    /// The DMARC policy found (`none`, `quarantine`, `reject`), or None without a record.
    pub dmarc: Option<String>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub checked_at: Option<OffsetDateTime>,
    pub check_error: Option<String>,
    /// SPF and DKIM pass (or floord doesn't require them): mail from it goes out.
    pub can_send: bool,
    pub records: Vec<DnsRecord>,
    pub senders: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateEmailDomain {
    pub domain: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmailSender {
    pub id: Uuid,
    pub project: Option<String>,
    pub address: String,
    pub name: String,
    pub domain: String,
    pub can_send: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateEmailSender {
    pub address: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Suppression {
    pub address: String,
    /// `bounce`, `complaint` or `manual`.
    pub reason: String,
    pub detail: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub created_by: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AddSuppression {
    pub address: String,
    #[serde(default)]
    pub detail: String,
}

/// The Email senders page: the relay, today's numbers, domains and senders.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmailOverview {
    /// An SMTP relay is configured.
    pub configured: bool,
    /// How the relay is described in the console, e.g. `Amazon SES · ap-southeast-1`.
    pub relay: String,
    /// Mail only goes out from domains whose SPF and DKIM pass.
    pub enforce_dns: bool,
    pub sent_today: i64,
    /// Failed share of finished emails over 30 days, in percent.
    pub bounce_rate_30d: f64,
    pub suppressed: i64,
    pub domains: Vec<EmailDomain>,
    pub senders: Vec<EmailSender>,
}

// --- notify: providers ------------------------------------------------------------------------

/// Which service a push token belongs to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PushKind {
    #[default]
    Expo,
    /// Firebase Cloud Messaging (Android, and iOS through Firebase).
    Fcm,
    /// Apple Push Notification service, with the app's own device tokens.
    Apns,
}

/// A service a project sends through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    Smtp,
    Resend,
    Ses,
    Postmark,
    Twilio,
    Vonage,
    /// The project's own HTTPS endpoint, for any SMS gateway.
    Webhook,
    Expo,
    Fcm,
    Apns,
    /// A WhatsApp number on Meta's WhatsApp Business Platform (Cloud API).
    WhatsappCloud,
}

impl ProviderKind {
    pub const ALL: [ProviderKind; 11] = [
        Self::Smtp,
        Self::Resend,
        Self::Ses,
        Self::Postmark,
        Self::Twilio,
        Self::Vonage,
        Self::Webhook,
        Self::Expo,
        Self::Fcm,
        Self::Apns,
        Self::WhatsappCloud,
    ];

    pub fn channel(self) -> Channel {
        match self {
            Self::Smtp | Self::Resend | Self::Ses | Self::Postmark => Channel::Email,
            Self::Twilio | Self::Vonage | Self::Webhook => Channel::Sms,
            Self::Expo | Self::Fcm | Self::Apns => Channel::Push,
            Self::WhatsappCloud => Channel::Whatsapp,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Smtp => "smtp",
            Self::Resend => "resend",
            Self::Ses => "ses",
            Self::Postmark => "postmark",
            Self::Twilio => "twilio",
            Self::Vonage => "vonage",
            Self::Webhook => "webhook",
            Self::Expo => "expo",
            Self::Fcm => "fcm",
            Self::Apns => "apns",
            Self::WhatsappCloud => "whatsapp_cloud",
        }
    }

    /// The push tokens a push provider sends to.
    pub fn push_kind(self) -> Option<PushKind> {
        match self {
            Self::Expo => Some(PushKind::Expo),
            Self::Fcm => Some(PushKind::Fcm),
            Self::Apns => Some(PushKind::Apns),
            _ => None,
        }
    }
}

/// What a provider does for its channel. Email and SMS go through the main provider and, when
/// it can't be reached, the backup; push sends each token through its service's provider.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderRole {
    #[default]
    Main,
    Backup,
    /// Kept, but sends nothing.
    Off,
}

/// One of a project's providers. Secrets are never returned: `secrets` names the ones set.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageProvider {
    pub id: Uuid,
    pub project: String,
    pub channel: Channel,
    pub kind: ProviderKind,
    pub name: String,
    pub role: ProviderRole,
    /// The settings that aren't secret, e.g. `from_email`, `host`, `account_sid`.
    pub settings: serde_json::Map<String, serde_json::Value>,
    /// The secret settings that are set, e.g. `["api_key"]`.
    pub secrets: Vec<String>,
    /// When Floor last checked it could use the provider, and what went wrong if it couldn't.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub checked_at: Option<OffsetDateTime>,
    pub check_error: Option<String>,
    /// A WhatsApp number's state at Meta and its webhook, for `whatsapp_cloud` providers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whatsapp: Option<WhatsappNumber>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

/// A WhatsApp number's state as the console shows it, from Meta's view of the number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NumberStatus {
    /// Registered with the Cloud API and able to send.
    Connected,
    /// Not registered or verified yet (Meta says `PENDING`, `UNVERIFIED`, …): finish its setup
    /// in WhatsApp Manager.
    Pending,
    /// Meta flagged the number for low quality; sending still works for now.
    Flagged,
    /// Meta restricted, banned or rate-limited the number, or it moved elsewhere.
    Restricted,
    /// Floor couldn't read the number from Meta (the token or ids are wrong, or Meta is down).
    Unreachable,
}

/// A WhatsApp number (a `whatsapp_cloud` provider) as Meta describes it, and where Meta sends its
/// webhook. Its name and role (main, backup or off) are the provider's.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WhatsappNumber {
    pub phone_number_id: String,
    /// The WhatsApp Business Account the number belongs to.
    pub waba_id: String,
    /// `+92 345 5550977`, as Meta shows it.
    pub display_phone_number: Option<String>,
    /// The business name people see, once Meta approved it.
    pub verified_name: Option<String>,
    /// Meta's quality rating: `GREEN`, `YELLOW`, `RED` or `UNKNOWN`.
    pub quality_rating: Option<String>,
    pub status: NumberStatus,
    /// Meta's own word for the number's state (`CONNECTED`, `PENDING`, `FLAGGED`, …).
    pub meta_status: Option<String>,
    /// Meta's review of the display name (`APPROVED`, `PENDING_REVIEW`, `DECLINED`, …).
    pub name_status: Option<String>,
    /// What went wrong the last time Floor asked Meta about the number.
    pub last_error: Option<String>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub checked_at: Option<OffsetDateTime>,
    /// The callback URL to paste into the Meta app's WhatsApp → Configuration.
    pub webhook_url: String,
    /// The verify token to paste next to it.
    pub verify_token: String,
    /// When Meta last verified the callback URL (its GET challenge).
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub webhook_verified_at: Option<OffsetDateTime>,
    /// When Floor subscribed the Meta app to the business account's webhooks.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub subscribed_at: Option<OffsetDateTime>,
    /// When a signed webhook last came in for the number.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub last_event_at: Option<OffsetDateTime>,
    /// Over 7 days: sends, how many were delivered (or read), replies received, failures.
    pub sent_7d: i64,
    pub delivered_7d: i64,
    pub replies_7d: i64,
    pub failed_7d: i64,
}

/// A file that came in with a message (a WhatsApp image or document), kept privately for the
/// project: `GET /v1/projects/{slug}/messaging/media/{id}` has its bytes.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageMedia {
    pub id: Uuid,
    /// The message it came with.
    pub message_id: Option<Uuid>,
    pub mimetype: String,
    pub filename: Option<String>,
    /// Bytes.
    pub size: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    /// When Floor deletes it.
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
}

/// Add a provider (`kind` set) or change one (`kind` left out). Secrets left out stay as they
/// are; settings replace the old ones.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PutProvider {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<ProviderKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<ProviderRole>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<serde_json::Map<String, serde_json::Value>>,
    #[serde(default, skip_serializing_if = "serde_json::Map::is_empty")]
    pub secrets: serde_json::Map<String, serde_json::Value>,
}

/// `POST …/providers/{id}/test`: send one message through this provider now.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestProvider {
    /// An address, a phone number (`+…`), or for push `user:<id>` or a token.
    pub to: String,
}

/// Floor's own email for projects without an email provider: for getting started.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuiltinEmail {
    /// Floor has an SMTP relay and a sender of its own.
    pub available: bool,
    /// The address it sends from, when it can.
    pub from: Option<String>,
    pub used_this_month: i64,
    /// 0: projects need their own provider.
    pub monthly_limit: i64,
}

/// A project's messaging: its providers by channel, and what Floor sends when it has none.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessagingOverview {
    pub providers: Vec<MessageProvider>,
    pub builtin_email: BuiltinEmail,
    /// Expo push without a provider of the project's own.
    pub builtin_push: bool,
    /// Whether the project can add WhatsApp numbers (Meta's Cloud API; always on).
    #[serde(default)]
    pub whatsapp: bool,
}

// --- data: telemetry ingest ----------------------------------------------------------------

/// One column an ingest rule fills from the message payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IngestColumn {
    /// Column name: lowercase letters, digits and `_`.
    pub name: String,
    /// `double`, `bigint`, `integer`, `boolean`, `text`, `jsonb` or `timestamptz`.
    #[serde(rename = "type")]
    pub kind: String,
    /// Where in the JSON payload, as a dotted path (`lux`, `sensors.temp_c`); default the name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub field: Option<String>,
}

/// Messages on `topic` (an MQTT filter in the project's prefix) become rows in `table` of the
/// project's database. Every row also gets `time` and `device` (the topic's second level).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PutIngestRule {
    pub topic: String,
    pub table: String,
    pub columns: Vec<IngestColumn>,
    /// Payload field holding the reading's time (epoch seconds/ms or RFC 3339); default the time
    /// Floor received it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_field: Option<String>,
    /// Drop rows older than this (a TimescaleDB retention policy).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retention_days: Option<i32>,
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IngestRule {
    pub project: String,
    pub name: String,
    pub topic: String,
    pub table: String,
    pub columns: Vec<IngestColumn>,
    pub time_field: Option<String>,
    pub retention_days: Option<i32>,
    pub enabled: bool,
    /// Rows written since the rule was created.
    pub rows: i64,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub last_row_at: Option<OffsetDateTime>,
    /// Messages that matched but couldn't be written (bad JSON, failed inserts).
    pub rejected: i64,
    pub last_error: Option<String>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub last_error_at: Option<OffsetDateTime>,
}

/// Try a payload against a rule without writing anything.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestIngest {
    pub topic: String,
    pub payload: serde_json::Value,
}

// --- data: backups -------------------------------------------------------------------------

/// One pgBackRest backup of the whole Postgres server (Floor's and every project's database).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Backup {
    pub label: String,
    /// `full`, `diff` (changes since the last full) or `incr`.
    pub kind: String,
    #[serde(with = "time::serde::rfc3339")]
    pub started_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub finished_at: OffsetDateTime,
    /// Size of the databases it covers.
    pub database_bytes: i64,
    /// What it takes in the repository (compressed, encrypted, only the changes for diffs).
    pub stored_bytes: i64,
}

/// WAL archiving: every change, shipped to the repository at least once a minute.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Archiving {
    pub enabled: bool,
    pub last_archived_wal: Option<String>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub last_archived_at: Option<OffsetDateTime>,
    pub failed_count: i64,
    pub last_failed_wal: Option<String>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub last_failed_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupRun {
    pub kind: String,
    #[serde(with = "time::serde::rfc3339")]
    pub started_at: OffsetDateTime,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub finished_at: Option<OffsetDateTime>,
    pub ok: Option<bool>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RestoreDrill {
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    pub ok: bool,
    pub duration_secs: i64,
    pub backup_label: Option<String>,
    /// `latest`, or the point in time restored to.
    pub target: String,
    pub notes: Option<String>,
    pub recorded_by: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupStatus {
    /// `false` when floord has no `data.backups` settings.
    pub configured: bool,
    /// Where backups go, as floord's settings call it, e.g. `Amazon S3 · floor-backups`.
    pub repository: String,
    /// Whether they are kept off this server, as pgBackRest itself says: `false` when losing the
    /// server's disk loses them too. Unset until floord has asked, soon after it starts.
    #[serde(default)]
    pub off_server: Option<bool>,
    pub ok: bool,
    pub error: Option<String>,
    /// Newest first.
    pub backups: Vec<Backup>,
    /// The earliest point a restore can go back to.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub restore_from: Option<OffsetDateTime>,
    pub archiving: Option<Archiving>,
    pub running: Option<BackupRun>,
    pub last_run: Option<BackupRun>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub next_run_at: Option<OffsetDateTime>,
    /// Newest first.
    pub drills: Vec<RestoreDrill>,
    /// The copy of the projects' files off the server; unset when they aren't copied anywhere.
    #[serde(default)]
    pub files: Option<FilesBackup>,
}

/// How the copy of the projects' files stands. It is brought up to date every hour.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FilesBackup {
    pub ok: bool,
    /// Every file from before then has a copy. Unset until the first pass is through.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub complete_at: Option<OffsetDateTime>,
    /// How many files that was, and how big.
    pub files: Option<i64>,
    pub bytes: Option<i64>,
    /// While a pass runs: since when, and how many files it copied so far.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub running_since: Option<OffsetDateTime>,
    pub copied: Option<u64>,
    /// Why the last pass didn't finish.
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StartBackup {
    /// `full` or `diff`; default `diff` (`full` when there is none yet).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReportDrill {
    pub ok: bool,
    pub duration_secs: i64,
    #[serde(default)]
    pub backup_label: Option<String>,
    #[serde(default)]
    pub target: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
}

// --- jobs: queues, cron and platform tasks ----------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JobState {
    /// Ready, or scheduled for `run_at`.
    Waiting,
    /// Claimed by a worker until `lease_until`.
    Running,
    Done,
    /// Out of attempts; kept 30 days for a look and a retry.
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Job {
    pub id: Uuid,
    pub project: String,
    pub queue: String,
    pub state: JobState,
    pub payload: serde_json::Value,
    pub attempts: i32,
    pub max_attempts: i32,
    #[serde(with = "time::serde::rfc3339")]
    pub run_at: OffsetDateTime,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub lease_until: Option<OffsetDateTime>,
    pub last_error: Option<String>,
    pub dedupe_key: Option<String>,
    /// `api`, or `cron:<name>` for scheduled jobs.
    pub source: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub finished_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Enqueue {
    /// Any JSON, up to 256 KiB.
    #[serde(default)]
    pub payload: serde_json::Value,
    /// Run no earlier than this many seconds from now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delay_secs: Option<u64>,
    /// Attempts before the job counts as failed (default 5, at most 50).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_attempts: Option<i32>,
    /// While a job with this key is waiting or running in the queue, enqueueing again returns
    /// that job instead of adding another.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dedupe_key: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Enqueued {
    pub job: Job,
    /// `false` when `dedupe_key` matched a job already queued.
    pub created: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Claim {
    /// 1-100, default 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// How long the worker has before the job goes back to the queue: 5-3600, default 60.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lease_secs: Option<u32>,
    /// Wait up to this long (0-20 s) for a job when the queue is empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait_secs: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClaimedJob {
    pub id: Uuid,
    pub queue: String,
    pub payload: serde_json::Value,
    /// This attempt's number, from 1.
    pub attempt: i32,
    pub max_attempts: i32,
    /// Present it to complete, fail or extend; a stale worker's token stops working.
    pub lease_token: Uuid,
    #[serde(with = "time::serde::rfc3339")]
    pub lease_until: OffsetDateTime,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Lease {
    pub lease_token: Uuid,
    /// For extend: seconds from now, 5-3600.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lease_secs: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FailJob {
    pub lease_token: Uuid,
    pub error: String,
    /// Retry after this many seconds instead of the default backoff (10 s, doubling, up to
    /// an hour). Ignored on the last attempt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_in_secs: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueueStats {
    pub project: String,
    pub queue: String,
    /// Ready to run now.
    pub waiting: i64,
    /// Waiting for their `run_at`.
    pub scheduled: i64,
    pub running: i64,
    pub oldest_waiting_secs: Option<i64>,
    pub done_24h: i64,
    pub failed: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CronEntry {
    pub project: String,
    pub name: String,
    /// Five-field cron (`*/5 * * * *`, `15 2 * * *`) or `@hourly` / `@daily`.
    pub schedule: String,
    /// IANA zone the schedule is read in, e.g. `Europe/Berlin`.
    pub timezone: String,
    /// That is the project's zone (it names none of its own), and changes with it.
    #[serde(default)]
    pub follows_project: bool,
    /// The queue each run's job goes to.
    pub queue: String,
    pub payload: serde_json::Value,
    pub enabled: bool,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub next_run_at: Option<OffsetDateTime>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub last_run_at: Option<OffsetDateTime>,
    /// The state of the job the last run created.
    pub last_job_state: Option<JobState>,
    pub last_job_error: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PutCron {
    pub schedule: String,
    /// IANA zone; left out, the project's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timezone: Option<String>,
    pub queue: String,
    #[serde(default)]
    pub payload: serde_json::Value,
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}

fn is_true(b: &bool) -> bool {
    *b
}

/// Floor's own background work (KV expiry, blob usage, lifecycle, cache users, job retention).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlatformTask {
    pub name: String,
    pub every: String,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub last_finished_at: Option<OffsetDateTime>,
    pub last_duration_ms: Option<i64>,
    pub ok: Option<bool>,
    /// What the last run did, or why it failed.
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CronOverview {
    pub entries: Vec<CronEntry>,
    pub platform: Vec<PlatformTask>,
}

/// Lets a partial update tell an absent field (leave as is) from `null` (remove).
mod double_option {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<T: Serialize, S: Serializer>(
        v: &Option<Option<T>>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        match v {
            Some(inner) => inner.serialize(s),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
        d: D,
    ) -> Result<Option<Option<T>>, D::Error> {
        Option::<T>::deserialize(d).map(Some)
    }
}

// --- gateway -------------------------------------------------------------------------------

/// What a route does with a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RouteKind {
    /// Proxy to the route's upstream servers (a product's backend).
    Upstream,
    /// floord itself: the API, the console and sign-in.
    Floor,
    /// MediaMTX's WebRTC endpoints (WHEP playback); a project's route only reaches its own paths.
    Media,
    /// MQTT over TLS on the gateway's MQTTS port, passed to the broker. No HTTP.
    Mqtt,
    /// Permanent redirect to another URL.
    Redirect,
    /// A project's functions, started when a request comes. Deploys make these.
    Functions,
}

/// A hostname (and path prefix) and where its requests go.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GatewayRoute {
    pub id: Uuid,
    pub hostname: String,
    /// `/` for the whole hostname; longer prefixes win.
    pub path_prefix: String,
    /// The project the hostname belongs to; `None` for Floor's own hostnames.
    pub project: Option<String>,
    pub kind: RouteKind,
    /// `http://10.0.0.5:3000` or `https://…`; requests take turns among healthy ones.
    pub upstreams: Vec<String>,
    pub redirect_to: Option<String>,
    /// Remove `path_prefix` before passing the path on.
    pub strip_prefix: bool,
    /// Requests per minute from one client address; `None` is unlimited.
    pub rate_limit: Option<i32>,
    pub enabled: bool,
    pub note: String,
    /// Why an enabled route isn't serving, e.g. its hostname left the project.
    pub problem: Option<String>,
    /// Upstreams that answered the last health check.
    pub healthy: Vec<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
    /// Last 24 hours.
    pub requests_24h: i64,
    pub errors_24h: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateRoute {
    pub hostname: String,
    #[serde(default = "default_path_prefix")]
    pub path_prefix: String,
    /// Project slug; the hostname must be one of the project's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    pub kind: RouteKind,
    #[serde(default)]
    pub upstreams: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redirect_to: Option<String>,
    #[serde(default)]
    pub strip_prefix: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate_limit: Option<i32>,
    #[serde(default)]
    pub note: String,
}

fn default_path_prefix() -> String {
    "/".into()
}

/// Partial update; `None` leaves a field unchanged. `rate_limit: 0` removes the limit.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateRoute {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upstreams: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redirect_to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strip_prefix: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rate_limit: Option<i32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CertificateStatus {
    /// Waiting to be requested.
    Pending,
    /// The certificate authority is checking the hostname.
    Issuing,
    Active,
    /// Never issued; see `last_error`. Retried with backoff.
    Failed,
    Expired,
}

/// The TLS certificate of one hostname.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Certificate {
    pub hostname: String,
    pub status: CertificateStatus,
    /// `Let's Encrypt`, `Pebble`, `self-signed (development)`.
    pub issuer: Option<String>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub not_before: Option<OffsetDateTime>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub not_after: Option<OffsetDateTime>,
    /// When Floor next requests one: renewal 30 days before expiry, or the next retry.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub next_attempt_at: Option<OffsetDateTime>,
    pub attempts: i32,
    /// The last failure; on an active certificate, a renewal that is failing. The certificate
    /// authority's own words.
    pub last_error: Option<String>,
    /// `last_error` in plain words: what went wrong and what to do.
    #[serde(default)]
    pub error_summary: Option<String>,
    /// Routes using the hostname; 0 means the certificate is no longer needed.
    pub routes: i64,
}

/// Whether an address's DNS sends visitors to this server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DomainState {
    /// Its records point here.
    Valid,
    /// No A, AAAA or CNAME record yet.
    PendingDns,
    /// Its records point somewhere else (or partly: an AAAA record elsewhere).
    WrongRecords,
    /// Cloudflare's proxy answers for it (the orange cloud), so it can't be checked and
    /// certificates over HTTP may fail.
    Proxied,
    /// The records couldn't be compared: the lookup failed, or this server's public address
    /// isn't known.
    Unknown,
}

/// One DNS record of an address, found or to add.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DomainRecord {
    /// `A`, `AAAA`, `CNAME` or `TXT`.
    pub kind: String,
    /// Relative to the zone: `@` for the zone itself, `app` for `app.example.com`.
    pub name: String,
    pub value: String,
}

/// What public DNS says about one address, and what to change.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DomainCheck {
    pub hostname: String,
    pub state: DomainState,
    /// The DNS zone it lives in (`example.com`), from its NS records.
    pub zone: Option<String>,
    /// It is the zone itself, so it can't take a CNAME.
    pub apex: bool,
    /// Who hosts the zone's DNS (`Cloudflare`, `Amazon Route 53`), from its nameservers.
    pub provider: Option<String>,
    pub nameservers: Vec<String>,
    /// What DNS answers now.
    pub found: Vec<DomainRecord>,
    /// The records to add.
    pub records: Vec<DomainRecord>,
    /// Another way to connect it (A records for a subdomain told to use a CNAME).
    pub alternative: Vec<DomainRecord>,
    /// Records to remove: they send visitors somewhere else.
    pub remove: Vec<DomainRecord>,
    /// One or two sentences: what is wrong and what to do.
    pub message: String,
    /// Why the lookup failed, when it did.
    pub error: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub checked_at: OffsetDateTime,
}

/// Every address's DNS, and what they should point at.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GatewayDomains {
    /// floord's own hostname (from `server.public_url`): subdomains can CNAME to it.
    pub hostname: Option<String>,
    /// This server's public addresses, as far as Floor knows.
    pub addresses: Vec<String>,
    /// Floor checks DNS before asking for a certificate.
    pub checks_dns: bool,
    pub domains: Vec<DomainCheck>,
}

/// How far a project's hostname is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectDomainState {
    /// Waiting for the TXT record that proves the domain is the team's.
    NeedsProof,
    /// Proven; its records don't point at Floor yet.
    NeedsDns,
    /// It points here, and nothing of the project answers there yet.
    Ready,
    /// Its certificate is being asked for.
    GettingCertificate,
    /// The certificate can't be had; `certificate_error` says why. Floor keeps trying.
    CertificateFailed,
    /// Visitors reach the project there.
    Live,
    /// It pointed here and doesn't any more: Floor lets it go at `lets_go_at`.
    Away,
    /// Floor let it go. It's the project's again once it points here.
    LetGo,
}

/// One of a project's hostnames: its address on Floor's domain, or a domain of the team's own.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectDomain {
    pub hostname: String,
    pub state: ProjectDomainState,
    /// What's going on and what to do, in one or two sentences.
    pub message: String,
    /// Its address on Floor's own domain, which needs no records.
    pub from_floor: bool,
    /// The TXT record that proves it, until it's proven. `name` is relative to `dns.zone`.
    pub proof: Option<DomainRecord>,
    /// The TXT record's whole name, `_floor.app.example.com`.
    pub proof_name: Option<String>,
    /// What DNS says: the records to add and remove so it points here. None before the first
    /// look, for Floor's own, and where Floor doesn't compare DNS.
    pub dns: Option<DomainCheck>,
    /// The certificate's last failure in plain words.
    pub certificate_error: Option<String>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub certificate_expires_at: Option<OffsetDateTime>,
    /// For one that's away: when Floor lets it go.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub lets_go_at: Option<OffsetDateTime>,
    /// Floor looks again on its own; false once it gave up waiting, until someone checks.
    pub checking: bool,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub checked_at: Option<OffsetDateTime>,
    /// Who added it.
    pub added_by: Option<String>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub added_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectDomains {
    pub domains: Vec<ProjectDomain>,
    /// How many of its own a project may have.
    pub limit: i64,
    /// The caller may add and remove them: a team's owners, and Floor's super users.
    pub may_change: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AddDomain {
    pub hostname: String,
}

/// One request through the gateway (the most recent ones are kept in memory).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GatewayRequest {
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    pub hostname: String,
    pub method: String,
    pub path: String,
    pub status: u16,
    pub duration_ms: u64,
    pub bytes_out: u64,
    pub client: String,
    pub project: Option<String>,
    pub route_id: Option<Uuid>,
    /// The upstream that answered, `floord`, `mediamtx`, or why none did.
    pub upstream: Option<String>,
    pub request_id: String,
}

/// Requests per route per bucket.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouteTraffic {
    pub route_id: Uuid,
    pub hostname: String,
    pub path_prefix: String,
    pub project: Option<String>,
    pub points: Vec<TrafficPoint>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrafficPoint {
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    pub requests: i64,
    pub client_errors: i64,
    pub server_errors: i64,
    /// Turned away by the route's rate limit (counted in `client_errors` too).
    pub limited: i64,
    pub bytes_out: i64,
    pub avg_ms: i64,
    pub slowest_ms: i64,
}

/// What the gateway listens on and how certificates are made.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GatewayOverview {
    pub enabled: bool,
    pub http: Option<String>,
    pub https: Option<String>,
    pub mqtts: Option<String>,
    /// `acme` or `self_signed`.
    pub certificates: String,
    pub acme_directory: Option<String>,
    pub redirect_http: bool,
    pub routes: i64,
    pub hostnames: i64,
    pub certificates_active: i64,
    pub certificates_failing: i64,
    /// Certificates that expire within 14 days.
    pub certificates_expiring: i64,
    pub requests_24h: i64,
    pub errors_24h: i64,
    /// Open MQTTS connections.
    pub mqtt_connections: i64,
}

// --- media ---------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraStatus {
    /// Publishing at a healthy bitrate.
    Live,
    /// Publishing, but below the weak-signal bitrate.
    Weak,
    /// Asked to push (a viewer, recording or always-on) and not publishing yet.
    Starting,
    /// Asked to push for over 30 s and still not publishing: the device or its uplink is down.
    Offline,
    /// Nobody is watching; an on-demand camera doesn't push.
    Idle,
}

/// A camera: a stream a project's device pushes to MediaMTX at `<project>/<device>/<stream>`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Camera {
    pub id: Uuid,
    pub project: String,
    /// Unique in the project, e.g. `gate-1-entry`.
    pub name: String,
    pub label: String,
    /// The device that pushes it (its hardware id).
    pub device: String,
    pub stream: String,
    /// MediaMTX path: `<project>/<device>/<stream>`.
    pub path: String,
    /// Push only while someone holds a viewer lease.
    pub on_demand: bool,
    /// Keep recordings (it then pushes all the time).
    pub record: bool,
    pub record_days: i32,
    pub status: CameraStatus,
    pub bitrate_kbps: Option<i64>,
    /// Viewers watching now (MediaMTX readers).
    pub readers: i64,
    /// Open viewer leases.
    pub leases: i64,
    /// Tracks being published, e.g. `H264`.
    pub tracks: Vec<String>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub live_since: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateCamera {
    pub name: String,
    #[serde(default)]
    pub label: String,
    /// Hardware id of the project's device that pushes the stream.
    pub device: String,
    /// Sub-path under the device, e.g. `cam1`.
    pub stream: String,
    #[serde(default = "default_true")]
    pub on_demand: bool,
    #[serde(default)]
    pub record: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record_days: Option<i32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateCamera {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_demand: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record_days: Option<i32>,
}

/// Ask to watch cameras: they push while the lease is renewed (every 30 s; it lapses after 60).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CreateLease {
    /// Camera names in the project.
    pub cameras: Vec<String>,
    /// Who is watching, shown in the console: a person's name, `Control room wall`.
    #[serde(default)]
    pub viewer: String,
    /// Never lapses until ended (a control-room wall). Operators and service tokens only.
    #[serde(default)]
    pub pinned: bool,
}

/// A viewer lease, with what the player needs.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ViewerLease {
    pub id: Uuid,
    pub project: String,
    pub viewer: String,
    pub held_by: String,
    pub pinned: bool,
    pub cameras: Vec<LeaseCamera>,
    /// Bearer token for MediaMTX: read (WHEP) on these cameras only.
    pub token: String,
    #[serde(with = "time::serde::rfc3339")]
    pub token_expires_at: OffsetDateTime,
    /// Renew before this; `None` when pinned.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub expires_at: Option<OffsetDateTime>,
    pub renew_every_secs: u64,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LeaseCamera {
    pub name: String,
    pub label: String,
    pub path: String,
    /// POST an SDP offer here with `Authorization: Bearer <token>` (WHEP).
    pub whep_url: String,
}

/// A recorded segment kept in object storage.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Recording {
    pub id: Uuid,
    pub camera: String,
    #[serde(with = "time::serde::rfc3339")]
    pub started_at: OffsetDateTime,
    pub size_bytes: i64,
    /// The object's key in the project's blob storage.
    pub key: String,
    /// A signed link to download or play it (1 hour).
    pub url: Option<String>,
}

/// The media plane at a glance.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaOverview {
    /// MediaMTX answered the last status check.
    pub mediamtx: bool,
    /// MediaMTX should be running. `false` when no project has a camera and Floor keeps it
    /// stopped until one does.
    #[serde(default = "yes")]
    pub needed: bool,
    pub cameras: i64,
    pub live: i64,
    pub weak: i64,
    pub idle: i64,
    pub offline: i64,
    pub readers: i64,
    pub leases: i64,
    pub in_kbps: i64,
    pub recording: i64,
    pub recordings_bytes: i64,
}

// --- releases ------------------------------------------------------------------------------

/// A P-256 public key that signs a project's releases.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SigningKey {
    pub id: Uuid,
    pub project: String,
    pub name: String,
    /// SHA-256 of the key (DER), hex: compare with `openssl pkey -pubin -outform DER | sha256sum`.
    pub fingerprint: String,
    pub public_key: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub revoked_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AddSigningKey {
    pub name: String,
    /// PEM (`-----BEGIN PUBLIC KEY-----`), from `openssl ec -in key.pem -pubout`.
    pub public_key: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReleaseKind {
    Firmware,
    Model,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReleaseStatus {
    /// Waiting for the upload and its check.
    Pending,
    Verified,
    /// The upload didn't match its hash or signature; see `problem`.
    Rejected,
}

/// Announce a release; the answer has a signed URL to upload the file to.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateRelease {
    /// The device type it is for (devices whose `kind` matches), e.g. `sl-gateway`.
    pub target: String,
    pub kind: ReleaseKind,
    pub version: String,
    /// `stable` (every device of the type) or `beta` (devices labelled `channel=beta`).
    #[serde(default = "default_channel")]
    pub channel: String,
    #[serde(default)]
    pub notes: String,
    pub size_bytes: i64,
    /// Hex SHA-256 of the file.
    pub sha256: String,
    /// ECDSA P-256 over SHA-256 of the file, DER or raw r||s, base64
    /// (`openssl dgst -sha256 -sign key.pem -out file.sig file`).
    pub signature: String,
}

fn default_channel() -> String {
    "stable".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Release {
    pub id: Uuid,
    pub project: String,
    pub target: String,
    pub kind: ReleaseKind,
    pub version: String,
    pub channel: String,
    pub notes: String,
    pub size_bytes: i64,
    pub sha256: String,
    pub status: ReleaseStatus,
    pub problem: Option<String>,
    /// The key whose signature matched.
    pub signed_by: Option<String>,
    pub uploaded_by: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    pub rollout: Option<Rollout>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreatedRelease {
    pub release: Release,
    /// PUT the file here.
    pub upload: SignedUrl,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RolloutState {
    Rolling,
    Paused,
    Complete,
    Aborted,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StartRollout {
    /// Cumulative percentages of the devices, ending at 100 (default 5, 25, 100).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rings: Option<Vec<i32>>,
    /// Wait after a ring finishes before the next (default 60).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub soak_minutes: Option<i32>,
    /// Pause when this share of attempted devices failed (default 5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fail_percent: Option<i32>,
    /// A device that doesn't report the new version within this long has failed (default 15).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub install_minutes: Option<i32>,
    /// Only these devices (hardware ids); default every device of the type on the channel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub devices: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RolloutRing {
    pub ring: i32,
    pub percent: i32,
    pub devices: i64,
    pub installed: i64,
    pub failed: i64,
    pub in_progress: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Rollout {
    pub state: RolloutState,
    pub ring: i32,
    pub rings: Vec<RolloutRing>,
    pub soak_minutes: i32,
    pub fail_percent: i32,
    pub install_minutes: i32,
    /// Failed share of the devices offered so far.
    pub failure_rate: f64,
    pub attempted: i64,
    pub failed: i64,
    pub installed: i64,
    pub total: i64,
    pub paused_reason: Option<String>,
    pub started_by: String,
    #[serde(with = "time::serde::rfc3339")]
    pub started_at: OffsetDateTime,
    /// When the current ring's soak ends, while soaking.
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub soak_until: Option<OffsetDateTime>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub finished_at: Option<OffsetDateTime>,
}

/// One device in a rollout.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RolloutDevice {
    pub device: String,
    pub name: String,
    pub ring: i32,
    /// `waiting`, `offered`, `downloading`, `installing`, `installed`, `failed`.
    pub state: String,
    pub progress: Option<i32>,
    pub from_version: Option<String>,
    pub error: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

/// One release as one device met it: whether the rollout reached it, and how that went.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceUpdate {
    pub release: Uuid,
    pub version: String,
    /// `firmware` or `model`.
    pub kind: String,
    /// `waiting`, `offered`, `downloading`, `installing`, `installed`, `failed`.
    pub state: String,
    pub progress: Option<i32>,
    pub from_version: Option<String>,
    pub error: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReleaseEvent {
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    pub message: String,
    pub actor: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReleaseDetail {
    #[serde(flatten)]
    pub release: Release,
    pub devices: Vec<RolloutDevice>,
    pub timeline: Vec<ReleaseEvent>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PauseRollout {
    #[serde(default)]
    pub reason: String,
}

// --- ai ------------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    /// `user` or `assistant`.
    pub role: String,
    pub content: String,
}

/// One request to a hosted model through Floor (the project's key, limits and usage log).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatRequest {
    /// `claude-opus-5-5` (the default), another Claude model, `anthropic/<model>` for an
    /// Anthropic-compatible provider, or `openai/<model>` for an OpenAI-compatible one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<String>,
    pub messages: Vec<ChatMessage>,
    /// Default 4096, at most 32000.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u32>,
    /// Claude: `low`, `medium`, `high`, `xhigh` or `max`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TokenUsage {
    pub input_tokens: i64,
    pub output_tokens: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatResponse {
    pub text: String,
    /// The model that answered (a fallback model when the first declined).
    pub model: String,
    pub provider: String,
    /// `end_turn`, `max_tokens`, `refusal`, …
    pub stop_reason: Option<String>,
    pub usage: TokenUsage,
    pub ms: i64,
}

/// A project's AI use over a period.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiUsage {
    pub project: String,
    pub requests: i64,
    pub failed: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    /// Per model.
    pub models: Vec<ModelUsage>,
    /// This calendar month (UTC), against the limits.
    pub month_tokens: i64,
    pub limits: AiLimits,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelUsage {
    pub model: String,
    pub requests: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
}

/// Per project and calendar month; `None` is unlimited.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AiLimits {
    #[serde(default)]
    pub monthly_tokens: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiOverview {
    pub providers: Vec<String>,
    pub default_model: String,
    pub requests_24h: i64,
    pub tokens_24h: i64,
}

// --- ops: audit log, logs, metrics, alerts, settings --------------------------------------

/// One change made through the API: who, what, to which project, from where, and how it went.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditEvent {
    pub id: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    /// An operator's email, `admin token`, `service <client>`, `device <id>` or `unknown`.
    pub actor: String,
    /// e.g. `releases.rollout.pause`, `workers.put`, `auth.login`.
    pub action: String,
    pub method: String,
    /// The route template, e.g. `/v1/projects/{slug}/releases/{id}/rollout/pause`.
    pub route: String,
    /// The route's parameters other than the project, e.g. a worker's name.
    pub target: String,
    pub project: Option<String>,
    /// `console`, `cli`, or the caller's user agent.
    pub client: String,
    pub ip: Option<String>,
    pub status: i32,
    /// The error message when it was refused.
    pub error: Option<String>,
    pub request_id: Option<String>,
}

/// A line from the system journal.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogLine {
    #[serde(with = "time::serde::rfc3339")]
    pub time: OffsetDateTime,
    /// `error`, `warn`, `info`, `debug`, or empty when the source doesn't say.
    pub level: String,
    /// `floord.webhooks`, `worker sl-fault-alerts`, `mediamtx`, …
    pub source: String,
    pub message: String,
    /// Every other field of the line.
    pub fields: std::collections::BTreeMap<String, String>,
}

/// Matching lines over time, for the volume chart.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LogHits {
    pub total: u64,
    pub step_secs: u64,
    /// Bucket start times (unix seconds).
    pub buckets: Vec<i64>,
    /// Counts per bucket, by level.
    pub levels: std::collections::BTreeMap<String, Vec<u64>>,
    /// Matching lines by source and by level, for the filters.
    pub sources: std::collections::BTreeMap<String, u64>,
    pub level_counts: std::collections::BTreeMap<String, u64>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertSeverity {
    Critical,
    #[default]
    Warning,
}

/// An alert rule: a PromQL query over Floor's metrics; every series it returns is an alert.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AlertRule {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    pub expr: String,
    /// The series must keep matching this long before the alert fires.
    pub for_minutes: i32,
    pub severity: AlertSeverity,
    /// What an alert says, with `{{label}}` placeholders, e.g. `{{device}} is offline`.
    pub summary: String,
    /// Message the ops recipients (`[alerts]` in floord's config).
    pub notify_ops: bool,
    /// Send `alert.fired` / `alert.resolved` webhooks to the project named by the `project` label.
    pub notify_webhook: bool,
    pub enabled: bool,
    /// Shipped with Floor; can be turned off and changed, not deleted.
    pub builtin: bool,
    /// Why the last evaluation failed, e.g. a PromQL error.
    pub problem: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PutAlertRule {
    #[serde(default)]
    pub description: String,
    pub expr: String,
    #[serde(default)]
    pub for_minutes: i32,
    pub severity: AlertSeverity,
    #[serde(default)]
    pub summary: String,
    #[serde(default = "default_true")]
    pub notify_ops: bool,
    #[serde(default)]
    pub notify_webhook: bool,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertState {
    /// Matching, waiting out the rule's `for_minutes`.
    Pending,
    Firing,
    Resolved,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Alert {
    pub id: Uuid,
    pub rule: String,
    pub severity: AlertSeverity,
    pub summary: String,
    pub labels: std::collections::BTreeMap<String, String>,
    pub value: Option<f64>,
    pub state: AlertState,
    #[serde(with = "time::serde::rfc3339")]
    pub started_at: OffsetDateTime,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub fired_at: Option<OffsetDateTime>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub resolved_at: Option<OffsetDateTime>,
    pub acknowledged_by: Option<String>,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub silenced_until: Option<OffsetDateTime>,
}

/// Alerts at a glance: what fires now, recent ones, the rules and where alerts go.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AlertsOverview {
    /// Pending and firing, worst first.
    pub active: Vec<Alert>,
    /// Resolved in the last 24 hours, the newest 50 first.
    pub recent: Vec<Alert>,
    /// How many resolved in the last 24 hours in all.
    #[serde(default)]
    pub recent_total: i64,
    pub rules: Vec<AlertRule>,
    /// Who the ops messages go to, e.g. `SMS +92 333 5550188`, `email ops@example.com`.
    pub recipients: Vec<String>,
    /// The project whose senders send them; `None` means alerts show here and in webhooks only.
    pub notify_project: Option<String>,
    /// The metrics could be read at the last evaluation.
    pub metrics_ok: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SilenceAlert {
    /// 1 to 10080 (a week).
    pub minutes: i64,
}

/// A service Floor depends on, and whether it answered.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServiceStatus {
    pub name: String,
    pub detail: String,
    /// `ok`, `degraded`, `down` or `off` (not configured).
    pub status: String,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OperatorInfo {
    pub email: String,
    pub name: String,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub last_sign_in_at: Option<OffsetDateTime>,
}

/// How this Floor is set up, for the Settings page.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlatformSettings {
    pub version: String,
    #[serde(with = "time::serde::rfc3339")]
    pub started_at: OffsetDateTime,
    pub public_url: String,
    /// The admin panel's own URL, when it has one (`server.admin_url`).
    #[serde(default)]
    pub admin_url: Option<String>,
    pub timezone: String,
    /// e.g. `linux x86_64 · floor-sg-1`.
    pub host: String,
    pub database: String,
    pub admin_token_enabled: bool,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub admin_token_last_used_at: Option<OffsetDateTime>,
    pub operators: Vec<OperatorInfo>,
    pub services: Vec<ServiceStatus>,
    /// Token signing keys published in the JWKS.
    pub signing_keys: i64,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub signing_key_since: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetAdminToken {
    pub enabled: bool,
}

/// Where the console runs, public (`/v1/console`): the console reads it before sign-in, to
/// know whether it is on the admin panel's host and where the other one is.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConsoleConfig {
    /// The console for customers and products (`server.public_url`).
    pub public_url: String,
    /// The admin panel's own URL (`server.admin_url`), when it has one.
    #[serde(default)]
    pub admin_url: Option<String>,
    /// Floor's own hosted service (`[server] hosted`): early access is shown only there.
    pub hosted: bool,
    /// Where projects get addresses of their own, `<project>.<domain>`
    /// (`deploys.projects_domain`); none: they start without one.
    #[serde(default)]
    pub projects_domain: Option<String>,
}

// --- feature requests -----------------------------------------------------------------------

/// One feature request, from the landing page's form; the admin panel triages them.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeatureRequest {
    pub id: Uuid,
    pub title: String,
    pub detail: String,
    pub email: String,
    pub name: String,
    /// `new`, `planned`, `done` or `declined`.
    pub status: String,
    /// What Floor decided or said, kept with the request.
    pub note: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

/// The admin panel's list, with a count per status.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeatureRequests {
    pub new: i64,
    pub planned: i64,
    pub done: i64,
    pub declined: i64,
    pub requests: Vec<FeatureRequest>,
}

/// A super admin's decision on one request.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetFeatureRequest {
    /// `new`, `planned`, `done` or `declined`.
    pub status: String,
    #[serde(default)]
    pub note: String,
}

// --- rate limits ----------------------------------------------------------------------------

/// One throttled key, as the admin panel lists it (`/v1/admin/limits`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RateLimit {
    /// `ip:…`, an email, `ask:…`, `feature:…`, `link:…` or `cli-code:…`.
    pub key: String,
    /// Attempts counted in the window.
    pub count: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub window_start: OffsetDateTime,
    /// Until the window ends (0: it has).
    pub seconds_left: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RateLimits {
    pub limits: Vec<RateLimit>,
}

// --- deploys --------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeployKind {
    /// Files served by floord (an SPA or dashboard), from blob storage.
    Site,
    /// A container image run by Docker on the Floor server, behind a gateway route.
    App,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeployEnvironment {
    Production,
    /// A pull request's own copy, at its own hostname.
    Preview,
}

/// What a repo deploys, from its `floor.toml`; sent with each deployment.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DeployTargetSpec {
    pub name: String,
    pub kind: Option<DeployKind>,
    /// Where production answers: one of the project's hostnames, and for an app a path under it
    /// (`gates.example.com/api`). `/api` alone, or nothing, is the project's own address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hostname: Option<String>,
    /// Sites: answer unknown paths with index.html (client-side routing).
    #[serde(default)]
    pub spa: bool,
    /// Sites: path prefixes (`/api`) never answered with index.html; an unknown path under one
    /// is a JSON 404. A backend mounted on the site's hostname is always excluded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spa_exclude: Option<Vec<String>>,
    /// Apps: no longer used. An app listens on the port Floor gives it in `PORT`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    /// Apps: these are functions (docs/functions.md), which Floor starts when there's something
    /// to do: `.floor/manifest.json` in the folder says what runs, not `run`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub functions: bool,
    /// Apps: how to start it, run with `sh -c` in its folder, e.g. `./sac-api`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    /// Apps: answers 2xx/3xx when ready (default `/`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health_path: Option<String>,
    /// Apps: memory limit (default 256).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_mb: Option<i32>,
    /// Apps: CPU limit in cores, e.g. 0.5 or 2 (default 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu: Option<f64>,
    /// Apps: run once in the new release's sandbox before it starts, e.g. a framework
    /// backend's `./sac --migrate`. If it fails, the deploy stops and the old version serves on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub migrate: Option<String>,
    /// Apps: stop after this many seconds with no request or trigger, and start again on the
    /// next one (staging, quiet tools). Unset: always running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idle_secs: Option<u64>,
    /// Apps: the hosts (`api.github.com`, `smtp.example.com:587`), addresses or CIDRs it may
    /// reach; everything else is refused. Unset: anywhere.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outbound: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateDeployment {
    pub target: DeployTargetSpec,
    pub environment: DeployEnvironment,
    /// The pull request a preview is for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<i32>,
    #[serde(default)]
    pub branch: String,
    #[serde(default)]
    pub commit: String,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub author: String,
    /// The CI run that built it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ci_url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeployStatus {
    /// Waiting for its files, image or component.
    Pending,
    /// Uploading, pulling or starting.
    Deploying,
    /// Serving (or was, until a newer one replaced it).
    Ready,
    Failed,
    /// Its preview was removed, or it was cancelled before it was ready.
    Removed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Deployment {
    pub id: Uuid,
    pub project: String,
    pub target: String,
    pub kind: DeployKind,
    pub environment: DeployEnvironment,
    pub pr: Option<i32>,
    pub branch: String,
    pub commit: String,
    pub message: String,
    pub author: String,
    pub ci_url: Option<String>,
    /// The GitHub repo whose CI made it (`owner/name`).
    pub repository: Option<String>,
    pub status: DeployStatus,
    pub error: Option<String>,
    /// Where it's served.
    pub url: Option<String>,
    /// What was deployed: `{files, bytes}`, `{image, container}` or `{version}`.
    pub artifact: serde_json::Value,
    /// Serving now for its environment (and pull request).
    pub active: bool,
    pub created_by: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub ready_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeployEvent {
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    /// `info`, `warn` or `error`.
    pub level: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeploymentDetail {
    #[serde(flatten)]
    pub deployment: Deployment,
    pub events: Vec<DeployEvent>,
    /// What going live changed in who may do what.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions: Option<DeployPermissions>,
}

/// What a release changes in who may do what, against the one it replaces in production.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeployPermissions {
    /// Project roles. A permission with a limit says so: `vehicles:edit (own)`.
    #[serde(default)]
    pub roles: Vec<AuthRoleDiff>,
    /// Organization roles.
    #[serde(default)]
    pub org_roles: Vec<AuthRoleDiff>,
    /// Project roles the code names and the project doesn't have: a misspelt one, usually.
    #[serde(default)]
    pub unknown_roles: Vec<UnknownRole>,
    #[serde(default)]
    pub unknown_org_roles: Vec<UnknownRole>,
    /// The code names organization roles, but the project sets their permissions in the console:
    /// they stay as they are, and `org_roles` is what the code would change.
    #[serde(default)]
    pub console: bool,
    /// In an environment such as staging: what the release would change in the project's
    /// production.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub production: Option<Box<DeployPermissions>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnknownRole {
    pub role: String,
    /// What the code gives it.
    #[serde(default)]
    pub permissions: Vec<String>,
    /// A role the project has whose name is nearly the same.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meant: Option<String>,
}

/// A `.floor` release file Floor keeps (`GET /v1/projects/{slug}/bundles`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReleaseFile {
    /// `sac-1.4.2+3f2c1ab`; the file is `<release>.floor`.
    pub release: String,
    pub size: u64,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
}

/// A variable a CI build gets (`GET /v1/projects/{slug}/build-env`): the environment's deploy
/// variables, so a repo keeps none of its own in GitHub.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BuildVariable {
    pub name: String,
    pub value: String,
    /// Hide it in build logs (`::add-mask::`); pass it to `docker build` as a secret.
    pub secret: bool,
}

/// A variable a project's apps and workers get, per environment.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeployVariable {
    /// `production`, `preview` or `all`.
    pub environment: String,
    pub name: String,
    pub secret: bool,
    /// Hidden for secrets.
    pub value: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PutDeployVariable {
    pub value: String,
    #[serde(default)]
    pub secret: bool,
}

/// A GitHub repository that deploys to a project.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LinkedRepo {
    pub project: String,
    /// `owner/name`.
    pub repository: String,
    pub production_branch: String,
    /// The Floor GitHub App reaches it; `None` when the App isn't set up on this Floor.
    pub app_installed: Option<bool>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LinkRepo {
    pub repository: String,
    #[serde(default = "default_branch")]
    pub production_branch: String,
}

fn default_branch() -> String {
    "main".into()
}

/// The repositories the Floor GitHub App can read (`GET /v1/github/repositories`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GithubRepositories {
    /// The App is set up on this Floor (`deploys.github_app`); `false` lists nothing.
    pub configured: bool,
    /// Where to add the App to another GitHub account.
    pub install_url: Option<String>,
    /// One per account the App is installed on.
    pub accounts: Vec<GithubAccount>,
}

/// A GitHub organization or user the App is installed on.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GithubAccount {
    pub installation_id: i64,
    pub login: String,
    /// `Organization` or `User`.
    pub kind: String,
    /// The installation's settings on GitHub, where it's given more repositories.
    pub settings_url: Option<String>,
    pub repositories: Vec<GithubRepository>,
    /// Why its repositories couldn't be listed, when they couldn't.
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GithubRepository {
    /// `owner/name`, as GitHub writes it.
    pub full_name: String,
    pub private: bool,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub pushed_at: Option<OffsetDateTime>,
    pub default_branch: String,
    /// The branches of it that already deploy somewhere, by branch.
    pub links: Vec<GithubRepoLink>,
    /// It has a `floor.toml` on its default branch; `None` when GitHub didn't say.
    pub floor_toml: Option<bool>,
}

/// A repository's branches and whether each has a `floor.toml`
/// (`GET /v1/github/repositories/{owner}/{name}/branches`): only a branch built for Floor can be
/// linked.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GithubBranches {
    /// `owner/name`, as GitHub writes it.
    pub repository: String,
    pub default_branch: String,
    /// The default branch first, then the rest by name; at most 100.
    pub branches: Vec<GithubBranch>,
    /// There were more than 100 branches; the rest aren't listed.
    pub more: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GithubBranch {
    pub name: String,
    /// It has a `floor.toml`; `None` when GitHub didn't say.
    pub floor_toml: Option<bool>,
}

/// What a branch's `floor.toml` says, for New project to fill itself in from
/// (`GET /v1/github/repositories/{owner}/{name}/floor-toml?branch=main`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GithubFloorToml {
    /// `owner/name`, as it was asked for.
    pub repository: String,
    pub branch: String,
    /// Where the file is: `floor.toml`, or in a folder (`backend/floor.toml`).
    pub path: String,
    /// The file itself.
    pub text: String,
    /// The project it deploys to, by short name.
    pub project: Option<String>,
    /// What it deploys: the backend, then its sites, then its apps.
    pub targets: Vec<FloorTomlTarget>,
    /// Why the file couldn't be understood, when it couldn't; the deploy would refuse it too.
    pub problem: Option<String>,
}

/// One thing a `floor.toml` deploys.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FloorTomlTarget {
    pub name: String,
    /// `backend`, `site` or `app`.
    pub kind: String,
    /// Where it answers: `lights.example.com`, or with a path (`lights.example.com/api`).
    pub hostname: Option<String>,
    /// The built files, for a site or an app.
    pub dir: Option<String>,
    pub memory_mb: Option<i64>,
}

/// A branch of a repository and the environment it deploys to.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GithubRepoLink {
    pub branch: String,
    /// The project it deploys to: a project itself, or one of its environments (`sac-staging`).
    pub project: String,
    /// `production`, or the environment's name (`staging`).
    pub environment: String,
    /// The project the environment belongs to (`sac`); `project` itself for production.
    pub root: String,
}

/// Trade a GitHub Actions OIDC token for a short Floor deploy token.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GithubTokenExchange {
    pub project: String,
    /// From `ACTIONS_ID_TOKEN_REQUEST_URL` with the audience floord expects.
    pub token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeployToken {
    pub token: String,
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
    pub repository: String,
    /// What it may deploy: `production` (the production branch) or `preview`.
    pub environment: DeployEnvironment,
    /// The project it deploys to: the environment its branch is linked to (`sac-staging` for
    /// `staging`), which may differ from the project the run asked for (`sac`).
    #[serde(default)]
    pub project: String,
}

// --- Packages (the floor CLI's releases) ---------------------------------------------------

/// Which kind of package. Floor keeps binaries only; its crates and npm packages are on
/// crates.io and npmjs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PackageRegistry {
    /// Programs as built binaries, one file per platform (the floor CLI). Downloads are public.
    Binaries,
}

/// A program Floor serves (`GET /v1/admin/packages`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Package {
    pub registry: PackageRegistry,
    /// `floor`.
    pub name: String,
    pub description: String,
    /// The newest version that isn't yanked.
    pub latest: Option<String>,
    pub versions: i64,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

/// One published version.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PackageVersion {
    pub version: String,
    pub size: i64,
    pub sha256: String,
    pub yanked: bool,
    pub published_by: String,
    #[serde(with = "time::serde::rfc3339")]
    pub published_at: OffsetDateTime,
    /// Binaries: the version's files, one per platform.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<PackageFile>,
}

/// One of a binaries version's files, downloadable at
/// `/packages/binaries/{name}/{version}/{file}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PackageFile {
    pub name: String,
    pub size: i64,
    pub sha256: String,
}

/// A package with every version, newest first (`GET /v1/admin/packages/{registry}/{name}`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PackageDetail {
    pub package: Package,
    pub versions: Vec<PackageVersion>,
    /// How to install it.
    pub install: String,
}

/// `POST /v1/admin/packages/{registry}/{name}/versions/{version}/yank`: yanked versions stay
/// downloadable by name, but the installers no longer pick them.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetYanked {
    pub yanked: bool,
}

// --- auth: a project's own users and how they sign in ---------------------------------------

/// Email and password.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmailPasswordMethod {
    #[serde(default)]
    pub on: bool,
    /// A new account confirms its email (with a link) before it can sign in.
    #[serde(default)]
    pub confirm_email: bool,
    #[serde(default = "ten")]
    pub min_length: u32,
}

impl Default for EmailPasswordMethod {
    fn default() -> Self {
        Self {
            on: false,
            confirm_email: true,
            min_length: 10,
        }
    }
}

fn ten() -> u32 {
    10
}

/// A username unique in the project, and a password; no email.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsernamePasswordMethod {
    #[serde(default)]
    pub on: bool,
}

/// What an email code sends: a 6-digit code, a link to tap, or both in one email.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CodeSend {
    #[default]
    Code,
    Link,
    Both,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmailCodeMethod {
    #[serde(default)]
    pub on: bool,
    #[serde(default)]
    pub send: CodeSend,
}

/// How a phone code goes out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhoneChannel {
    /// Through the project's SMS provider. (Settings saved when WhatsApp was the other choice
    /// read as SMS.)
    #[default]
    #[serde(alias = "whatsapp")]
    Sms,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PhoneCodeMethod {
    #[serde(default)]
    pub on: bool,
    #[serde(default)]
    pub channel: PhoneChannel,
}

/// A project's sign-in methods; each is off until the product turns it on.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthMethods {
    #[serde(default)]
    pub email_password: EmailPasswordMethod,
    #[serde(default)]
    pub username_password: UsernamePasswordMethod,
    #[serde(default)]
    pub email_code: EmailCodeMethod,
    #[serde(default)]
    pub phone_code: PhoneCodeMethod,
}

/// Who may make an account.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignupMode {
    /// Only people an admin (or the backend) invites.
    #[default]
    Invite,
    /// Anyone.
    Open,
    /// Anyone with an email at one of `signup_domains`.
    Domains,
}

/// A project's Auth settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthSettings {
    pub methods: AuthMethods,
    pub signup: SignupMode,
    #[serde(default)]
    pub signup_domains: Vec<String>,
    /// The role a sign-up gets; none until the product gives one.
    #[serde(default)]
    pub signup_role: Option<String>,
    pub session_days: i32,
    /// Sign out after this long without use; `None`: never.
    #[serde(default)]
    pub idle_minutes: Option<i32>,
    pub access_minutes: i32,
    #[serde(default)]
    pub single_session: bool,
    pub invite_days: i32,
    /// Organizations: on or off, what they're called, roles for new members.
    #[serde(default)]
    pub orgs: AuthOrgSettings,
}

impl Default for AuthSettings {
    fn default() -> Self {
        Self {
            methods: AuthMethods::default(),
            signup: SignupMode::Invite,
            signup_domains: Vec::new(),
            signup_role: None,
            session_days: 30,
            idle_minutes: None,
            access_minutes: 60,
            single_session: false,
            invite_days: 7,
            orgs: AuthOrgSettings::default(),
        }
    }
}

/// What a product's sign-in page may know about its Auth (no secrets): the methods that are on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicAuthSettings {
    pub methods: AuthMethods,
    pub signup: SignupMode,
    /// Whether organizations are on, what they're called, and whether people may make them.
    #[serde(default)]
    pub orgs: Option<PublicAuthOrgSettings>,
}

/// What an app's pages need to know about organizations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicAuthOrgSettings {
    pub noun: AuthOrgNoun,
    pub allow_create: bool,
    pub required: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthUserStatus {
    Invited,
    Active,
    Disabled,
}

/// One of a project's users.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthUser {
    pub id: Uuid,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub phone: Option<String>,
    pub name: String,
    #[serde(default)]
    pub org: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
    pub status: AuthUserStatus,
    /// They showed the email is theirs, by a code or a link sent there.
    pub email_confirmed: bool,
    /// The same for the phone number.
    #[serde(default)]
    pub phone_confirmed: bool,
    pub has_password: bool,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub last_sign_in_at: Option<OffsetDateTime>,
    /// `email_password`, `username_password`, `email_code` or `phone_code`.
    #[serde(default)]
    pub last_method: Option<String>,
    /// Read by the app; written by the backend and the console.
    #[serde(default)]
    pub public_metadata: serde_json::Value,
    /// The person writes it themselves from the app (`PATCH user`): never trust it.
    #[serde(default)]
    pub unsafe_metadata: serde_json::Value,
    /// Only for the backend and the console; absent in the app's answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub private_metadata: Option<serde_json::Value>,
    /// The console's list of users only: the organizations they belong to, with their role in each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub orgs: Vec<AuthUserOrg>,
}

/// One of a user's organizations, in the console's list of users.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthUserOrg {
    pub id: Uuid,
    pub slug: String,
    pub name: String,
    pub role: String,
}

/// A signed-in session: an access token for the product's API and a refresh token for the next.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthSession {
    pub access_token: String,
    pub token_type: String,
    /// Seconds.
    pub expires_in: i64,
    /// Unix seconds.
    pub expires_at: i64,
    pub refresh_token: String,
    pub user: AuthUser,
}

/// `POST /auth/v1/{project}/signup`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SignUp {
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub phone: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
    /// Where a confirm link returns to; one of the project's redirect URLs.
    #[serde(default)]
    pub redirect_to: Option<String>,
}

/// What a sign-up did: signed them in, or sent a confirm link or a code first.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignedUp {
    pub user: AuthUser,
    #[serde(default)]
    pub session: Option<AuthSession>,
    /// `email` when a confirm link was sent, `code` when a code was sent.
    #[serde(default)]
    pub next: Option<String>,
}

/// `POST /auth/v1/{project}/token`: a password, or a refresh token.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "grant_type", rename_all = "snake_case")]
pub enum TokenRequest {
    Password {
        #[serde(default)]
        email: Option<String>,
        #[serde(default)]
        username: Option<String>,
        password: String,
    },
    RefreshToken {
        refresh_token: String,
    },
}

/// `POST /auth/v1/{project}/code`: send a sign-in code (or link) to an email or a phone.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SendCode {
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub phone: Option<String>,
    /// Make the account if there's none (when the project's sign-ups allow it).
    #[serde(default)]
    pub create_user: bool,
    /// Where an emailed link returns to.
    #[serde(default)]
    pub redirect_to: Option<String>,
}

/// `POST /auth/v1/{project}/verify`: a code with its email or phone, or a link's token.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VerifyCode {
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub phone: Option<String>,
    #[serde(default)]
    pub code: Option<String>,
    /// From a link (`#token=…`): a magic link, or a confirm link.
    #[serde(default)]
    pub token: Option<String>,
}

/// `POST /auth/v1/{project}/recover`: email a reset link.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Recover {
    pub email: String,
    #[serde(default)]
    pub redirect_to: Option<String>,
}

/// `POST /auth/v1/{project}/reset`: a reset link's token and the new password.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResetPassword {
    pub token: String,
    pub password: String,
}

/// `POST /auth/v1/{project}/invite/accept`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AcceptInvite {
    pub token: String,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
}

/// `PATCH /auth/v1/{project}/user`: the signed-in person changes their own name or password.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateMe {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
    /// Needed to change a password that's set.
    #[serde(default)]
    pub current_password: Option<String>,
    /// Replaces the person's unsafe metadata (at most 8 KB).
    #[serde(default)]
    pub unsafe_metadata: Option<serde_json::Value>,
}

/// `POST /auth/v1/{project}/logout`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LogoutScope {
    /// This session.
    #[default]
    This,
    /// Every session of this person.
    All,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Logout {
    #[serde(default)]
    pub scope: LogoutScope,
}

/// The console's: make a user, or invite one (an email goes to them).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CreateAuthUser {
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub phone: Option<String>,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub org: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
    /// Set now (a username account on a shared device); otherwise they're invited.
    #[serde(default)]
    pub password: Option<String>,
    /// Send the invite (email or SMS). Off: the answer's `invite_url` is for the caller.
    #[serde(default = "yes")]
    pub send_invite: bool,
    #[serde(default)]
    pub redirect_to: Option<String>,
}

fn yes() -> bool {
    true
}

/// A user just made: the invite link when one was made.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreatedAuthUser {
    pub user: AuthUser,
    #[serde(default)]
    pub invite_url: Option<String>,
}

/// The console's: change a user.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateAuthUser {
    #[serde(default)]
    pub name: Option<String>,
    /// `Some(None)` takes the role away.
    #[serde(
        default,
        with = "double_option",
        skip_serializing_if = "Option::is_none"
    )]
    pub role: Option<Option<String>>,
    #[serde(
        default,
        with = "double_option",
        skip_serializing_if = "Option::is_none"
    )]
    pub org: Option<Option<String>>,
    /// `active` or `disabled`; disabling ends their sessions.
    #[serde(default)]
    pub status: Option<AuthUserStatus>,
    #[serde(default)]
    pub password: Option<String>,
    /// Each replaces what was there.
    #[serde(default)]
    pub public_metadata: Option<serde_json::Value>,
    #[serde(default)]
    pub private_metadata: Option<serde_json::Value>,
    #[serde(default)]
    pub unsafe_metadata: Option<serde_json::Value>,
}

/// A page of a project's users.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthUsers {
    pub users: Vec<AuthUser>,
    #[serde(default)]
    pub next: Option<String>,
    /// Everyone the filters match, on this page or not.
    #[serde(default)]
    pub total: i64,
}

/// The Users page's numbers.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AuthStats {
    pub users: i64,
    pub signed_in_week: i64,
    pub invited: i64,
    pub failed_today: i64,
}

/// A project's publishable key and where people may be sent back to.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthKeys {
    /// `https://<project>.<domain>/auth/v1/<project>` when the project has an address on Floor's
    /// domain, else the same path at Floor's own address, which goes on answering either way.
    pub auth_url: String,
    pub publishable_key: String,
    pub redirect_urls: Vec<RedirectUrl>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RedirectUrl {
    pub url: String,
    #[serde(default)]
    pub note: String,
}

/// Replaces a project's redirect URLs.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetRedirectUrls {
    pub urls: Vec<RedirectUrl>,
}

/// Something that happened to a project's user.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthEvent {
    pub id: Uuid,
    #[serde(default)]
    pub user_id: Option<Uuid>,
    pub kind: String,
    pub detail: String,
    #[serde(default)]
    pub ip: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
}

// --- auth organizations: people belong to many, with a role in each ----------------------------

/// What a project calls its organizations, in its own pages and in Floor's messages. The API
/// always says `orgs`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthOrgNoun {
    #[default]
    Organization,
    Team,
    Workspace,
    Company,
}

impl AuthOrgNoun {
    pub fn word(self) -> &'static str {
        match self {
            Self::Organization => "organization",
            Self::Team => "team",
            Self::Workspace => "workspace",
            Self::Company => "company",
        }
    }
}

/// How organizations work in a project (part of its Auth settings).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthOrgSettings {
    /// Off hides organizations from the auth API and its tokens; nothing is deleted.
    #[serde(default)]
    pub on: bool,
    #[serde(default)]
    pub noun: AuthOrgNoun,
    /// Signed-in people may make organizations from the app. Off: only the backend and the
    /// console do.
    #[serde(default = "yes")]
    pub allow_create: bool,
    /// How many one person may make (`None`: no limit).
    #[serde(default = "five")]
    pub max_created: Option<i32>,
    /// Members an organization may have (`None`: no limit). An organization's own
    /// `max_members` wins.
    #[serde(default)]
    pub max_members: Option<i32>,
    /// The role whoever makes an organization gets. It must manage members and delete the
    /// organization.
    #[serde(default = "admin_role")]
    pub creator_role: String,
    /// The role invitations start with, and that people joining through a domain get.
    #[serde(default = "member_role")]
    pub default_role: String,
    /// A signed-in person with no active organization must make or choose one: their token
    /// says `"pending": "choose_org"`.
    #[serde(default)]
    pub required: bool,
    /// Organizations may verify email domains (and invite sign-ups at them).
    #[serde(default = "yes")]
    pub domains: bool,
    /// Who says what organization roles may do, once the app's code names them. `None` until
    /// then: the first deploy that does chooses the code, unless they have other permissions
    /// from the console, which stay.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions_from: Option<AuthPermissionsFrom>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthPermissionsFrom {
    Code,
    Console,
}

fn five() -> Option<i32> {
    Some(5)
}

fn admin_role() -> String {
    "admin".into()
}

fn member_role() -> String {
    "member".into()
}

impl Default for AuthOrgSettings {
    fn default() -> Self {
        Self {
            on: false,
            noun: AuthOrgNoun::Organization,
            allow_create: true,
            max_created: five(),
            max_members: None,
            creator_role: admin_role(),
            default_role: member_role(),
            required: false,
            domains: true,
            permissions_from: None,
        }
    }
}

/// One of a project's organizations.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuthOrg {
    pub id: Uuid,
    pub slug: String,
    pub name: String,
    #[serde(default)]
    pub image_url: Option<String>,
    /// Read by the app; written by the backend and the console.
    #[serde(default)]
    pub public_metadata: serde_json::Value,
    /// Only for the backend and the console; absent in the app's answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub private_metadata: Option<serde_json::Value>,
    #[serde(default)]
    pub max_members: Option<i32>,
    pub members: i64,
    #[serde(default)]
    pub created_by: Option<Uuid>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

/// A page of organizations, for the console.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthOrgs {
    pub orgs: Vec<AuthOrgSummary>,
    #[serde(default)]
    pub next: Option<String>,
    pub total: i64,
}

/// An organization in the console's list: its counts beside it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuthOrgSummary {
    #[serde(flatten)]
    pub org: AuthOrg,
    /// Up to three of its members who may manage members.
    pub admins: Vec<AuthMemberUser>,
    pub domains: Vec<AuthOrgDomain>,
    pub pending_invitations: i64,
}

/// The Organizations page's numbers.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AuthOrgStats {
    pub orgs: i64,
    pub made_this_week: i64,
    pub memberships: i64,
    /// People in more than one organization.
    pub in_several: i64,
    pub pending_invitations: i64,
    pub verified_domains: i64,
    /// Members holding each role.
    pub roles: Vec<AuthRoleCount>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthRoleCount {
    pub role: String,
    pub members: i64,
}

/// `POST …/orgs`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CreateAuthOrg {
    pub name: String,
    /// Made from the name when left out.
    #[serde(default)]
    pub slug: Option<String>,
    #[serde(default)]
    pub image_url: Option<String>,
    /// The console's and the backend's: who gets the creator role (none: nobody yet).
    #[serde(default)]
    pub owner: Option<Uuid>,
    #[serde(default)]
    pub public_metadata: Option<serde_json::Value>,
    #[serde(default)]
    pub private_metadata: Option<serde_json::Value>,
    #[serde(default)]
    pub max_members: Option<i32>,
}

/// `PATCH …/orgs/{id}`. Metadata replaces what was there.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateAuthOrg {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub slug: Option<String>,
    #[serde(
        default,
        with = "double_option",
        skip_serializing_if = "Option::is_none"
    )]
    pub image_url: Option<Option<String>>,
    #[serde(default)]
    pub public_metadata: Option<serde_json::Value>,
    #[serde(default)]
    pub private_metadata: Option<serde_json::Value>,
    #[serde(
        default,
        with = "double_option",
        skip_serializing_if = "Option::is_none"
    )]
    pub max_members: Option<Option<i32>>,
}

/// A person, as an organization's member list shows them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthMemberUser {
    pub id: Uuid,
    pub name: String,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub username: Option<String>,
}

/// A member of an organization.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuthMember {
    pub user: AuthMemberUser,
    pub role: String,
    #[serde(default)]
    pub public_metadata: serde_json::Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub private_metadata: Option<serde_json::Value>,
    /// How they joined: `created` (made it), `invited`, `domain`, `added`.
    pub joined_by: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub last_sign_in_at: Option<OffsetDateTime>,
    /// The console's: the other organizations they belong to (slugs).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub other_orgs: Vec<String>,
}

/// One of a person's organizations, with their role and what it allows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuthMembership {
    pub org: AuthOrg,
    pub role: String,
    pub permissions: Vec<String>,
    #[serde(default)]
    pub public_metadata: serde_json::Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub private_metadata: Option<serde_json::Value>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

/// `POST …/orgs/{id}/members`: add someone who already has an account.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AddAuthMember {
    pub user_id: Uuid,
    /// The default role when left out.
    #[serde(default)]
    pub role: Option<String>,
}

/// `PATCH …/orgs/{id}/members/{user}`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateAuthMember {
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub public_metadata: Option<serde_json::Value>,
    #[serde(default)]
    pub private_metadata: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthInvitationStatus {
    Pending,
    Accepted,
    Revoked,
    Expired,
}

/// An invitation to an organization.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuthOrgInvitation {
    pub id: Uuid,
    pub org_id: Uuid,
    /// The organization's name and slug, for a person's list of invitations.
    pub org_name: String,
    pub org_slug: String,
    pub email: String,
    pub role: String,
    pub status: AuthInvitationStatus,
    /// Who sent it: a user's name, `domain` for an automatic one, or an operator.
    pub invited_by: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
}

/// `POST …/orgs/{id}/invitations`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InviteAuthMember {
    pub email: String,
    #[serde(default)]
    pub role: Option<String>,
    /// Where the emailed link goes; one of the project's redirect URLs.
    #[serde(default)]
    pub redirect_to: Option<String>,
    /// Send the email. Off: the answer's `url` is for the caller to pass on.
    #[serde(default = "yes")]
    pub send: bool,
}

/// An invitation just made, with its link (once).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InvitedAuthMember {
    pub invitation: AuthOrgInvitation,
    #[serde(default)]
    pub url: Option<String>,
}

/// `POST /auth/v1/{project}/invitations/accept`: an invitation link's token. Signed in, the
/// caller's email must be the invited one; otherwise the link signs them in (making the account
/// when there's none, with `password` and `name`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AcceptAuthInvitation {
    pub token: String,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub name: Option<String>,
}

/// What accepting did: the membership, and a session when the link signed them in.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AcceptedAuthInvitation {
    pub membership: AuthMembership,
    #[serde(default)]
    pub session: Option<AuthSession>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AuthDomainEnrollment {
    /// Verified only: nothing happens on its own.
    #[default]
    Manual,
    /// People with a confirmed email at the domain get an invitation with the default role.
    AutoInvite,
}

/// An organization's email domain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthOrgDomain {
    pub id: Uuid,
    pub domain: String,
    pub enrollment: AuthDomainEnrollment,
    pub verified: bool,
    #[serde(default, with = "time::serde::rfc3339::option")]
    pub verified_at: Option<OffsetDateTime>,
    #[serde(default)]
    pub verified_by: Option<String>,
}

/// `POST …/orgs/{id}/domains`. From the app, a domain matching the caller's confirmed email
/// is verified at once; another needs `…/domains/{id}/verify`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AddAuthOrgDomain {
    pub domain: String,
    #[serde(default)]
    pub enrollment: AuthDomainEnrollment,
    /// The console's: verified by the operator, now.
    #[serde(default)]
    pub verified: bool,
}

/// `PATCH …/orgs/{id}/domains/{domain}`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateAuthOrgDomain {
    #[serde(default)]
    pub enrollment: Option<AuthDomainEnrollment>,
    /// The console's: mark it verified.
    #[serde(default)]
    pub verified: Option<bool>,
}

/// `POST /auth/v1/{project}/orgs/{id}/domains/{domain}/verify`: first an `email` at the
/// domain (a code goes there), then that `email` with the `code`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VerifyAuthOrgDomain {
    pub email: String,
    #[serde(default)]
    pub code: Option<String>,
}

/// `POST /auth/v1/{project}/session/org`: the session's active organization (`null`: none).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SetActiveAuthOrg {
    /// An organization's id or slug.
    #[serde(default)]
    pub org: Option<String>,
}

/// A fresh access token for the same session; the refresh token stays as it was.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthAccessToken {
    pub access_token: String,
    pub token_type: String,
    pub expires_in: i64,
    pub expires_at: i64,
    #[serde(default)]
    pub org: Option<AuthMembership>,
}

/// A role members hold in an organization.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthRole {
    /// `admin`, `technician`: lower-case, unchangeable.
    pub key: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub permissions: Vec<String>,
    /// Members holding it, across organizations.
    #[serde(default)]
    pub members: i64,
    #[serde(default)]
    pub orgs: i64,
}

/// `POST …/roles`, `PATCH …/roles/{key}` (`key` ignored there). `permissions` replaces the
/// role's.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SaveAuthRole {
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub permissions: Option<Vec<String>>,
}

/// A permission: `feature:action` the project defines, or one of Floor's own `sys:…`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthPermission {
    pub key: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
    /// Floor's own (`sys:members:manage`): fixed, can't be removed.
    pub system: bool,
}

/// `POST …/permissions`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CreateAuthPermission {
    pub key: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: String,
}

/// What a change gave one role and took from it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthRoleDiff {
    pub role: String,
    pub gained: Vec<String>,
    pub lost: Vec<String>,
    /// Members who held the role then.
    pub people: i64,
    /// In how many organizations (an organization role).
    #[serde(default)]
    pub orgs: i64,
}

/// `POST …/auth/role-changes`: what each named role may do from now on, saved as one change.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SaveAuthRolePermissions {
    pub roles: std::collections::BTreeMap<String, Vec<String>>,
}

/// A change to what roles may do (`GET …/auth/role-changes`, newest first), which
/// `POST …/auth/role-changes/{id}/undo` takes back.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthRoleChange {
    pub id: Uuid,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
    pub actor: String,
    pub roles: Vec<AuthRoleDiff>,
    /// The permission it deleted, or brought back.
    #[serde(default)]
    pub permission: Option<String>,
    /// It undid this earlier change.
    #[serde(default)]
    pub undo_of: Option<Uuid>,
    /// Undone since.
    pub undone: bool,
    /// The app's code made it, as this release went live.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release: Option<AuthRolesRelease>,
}

/// A release whose code says what organization roles may do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthRolesRelease {
    pub deployment: Uuid,
    pub target: String,
    /// `sac-1.4.2+3f2c1ab`.
    pub release: String,
    pub commit: String,
    /// Where its code says it: `permissions.rs` or `permissions.ts`.
    pub file: String,
    /// When it went live.
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
}

/// What the app's code in production says about organization roles.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthRolesCode {
    /// The code decides. Otherwise the console does (`orgs.permissions_from`).
    pub decides: bool,
    /// The permissions it gives organization roles, or could.
    pub permissions: Vec<String>,
    /// Roles it names and the project doesn't have.
    pub unknown: Vec<UnknownRole>,
    pub releases: Vec<AuthRolesRelease>,
}

/// The roles and permissions, for drawing a role picker (`GET /auth/v1/{project}/roles`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthRoles {
    pub roles: Vec<AuthRole>,
    pub permissions: Vec<AuthPermission>,
    pub creator_role: String,
    pub default_role: String,
    /// The console's: what the code says, when the app's code names organization roles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<AuthRolesCode>,
    /// The console's: what checks each permission in the app that serves production, like
    /// `POST /api/gates/{lane}/open`. `None` when nothing there says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checks: Option<std::collections::BTreeMap<String, Vec<String>>>,
}

// --- SQL editor (Data > SQL editor) ---------------------------------------------------------

/// One statement to run in a project's database, as its own role.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SqlRun {
    pub sql: String,
    /// `false` (the default): a read-only transaction, rolled back. `true`: a transaction that
    /// waits for [`SqlPending`] to be committed or rolled back.
    #[serde(default)]
    pub write: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SqlColumn {
    pub name: String,
    /// The Postgres type, e.g. `int4`, `text`, `timestamptz`.
    #[serde(rename = "type")]
    pub type_name: String,
}

/// What a statement gave back. Values are Postgres's own text for them; `null` is SQL NULL.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SqlResult {
    pub columns: Vec<SqlColumn>,
    pub rows: Vec<Vec<Option<String>>>,
    /// Rows the statement returned, beyond those in `rows` when `truncated`.
    pub row_count: u64,
    pub truncated: bool,
    /// The answer was cut at 32 MB: there are more rows than `row_count`.
    #[serde(default)]
    pub more: bool,
    /// Rows an INSERT, UPDATE or DELETE touched.
    pub rows_affected: u64,
    pub ms: u64,
    /// Postgres refused it: nothing changed.
    pub error: Option<SqlError>,
    /// A write waiting for a commit.
    pub pending: Option<SqlPending>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SqlError {
    pub message: String,
    /// The SQLSTATE, e.g. `42P01` (no such table), `57014` (stopped by the time limit).
    pub code: Option<String>,
    /// Where in the statement, 1-based, when Postgres says.
    pub line: Option<u32>,
    pub column: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SqlPending {
    pub id: uuid::Uuid,
    /// It rolls back by itself then.
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
}

/// What finishing a write did.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SqlFinished {
    /// `committed` or `rolled_back`.
    pub outcome: String,
    pub rows_affected: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SqlTable {
    pub schema: String,
    pub name: String,
    /// `table`, `view`, `materialized view`, `foreign table` or `partitioned table`.
    pub kind: String,
    /// Postgres's estimate (`reltuples`); `null` before the table was ever analyzed.
    pub rows_estimate: Option<i64>,
    /// On disk, with its indexes and long values: Postgres's estimate too, so `null` before the
    /// table was ever analyzed, and for what stores nothing (a view).
    #[serde(default)]
    pub size_bytes: Option<i64>,
    pub columns: Vec<SqlTableColumn>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SqlTableColumn {
    pub name: String,
    #[serde(rename = "type")]
    pub type_name: String,
    pub nullable: bool,
    pub primary_key: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedQuery {
    pub id: uuid::Uuid,
    pub name: String,
    pub sql: String,
    pub created_by: String,
    pub updated_by: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub updated_at: OffsetDateTime,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PutSavedQuery {
    pub name: String,
    pub sql: String,
}

/// One run, for the editor's history (kept 30 days).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SqlRunRecord {
    pub id: i64,
    pub actor: String,
    pub sql: String,
    /// `read`, `write` or `explain`.
    pub mode: String,
    /// `ok`, `error`, `pending`, `committed`, `rolled_back` or `expired`.
    pub outcome: String,
    pub rows: i64,
    pub ms: i32,
    pub error: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub at: OffsetDateTime,
}

// --- Floor Connect ---------------------------------------------------------------------------

/// What Floor Connect can do on a device now.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectInfo {
    pub online: bool,
    /// The device's own program answers Floor Connect.
    pub answers: bool,
    /// It shows its screen.
    #[serde(default)]
    pub screen: bool,
    /// AI tools may control it, not only read its logs and its health check.
    pub ai_tools: bool,
    /// Sessions open on it now.
    pub open: usize,
}

/// How a command went on a device.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectOutput {
    pub session: uuid::Uuid,
    /// None when it was stopped before it finished (`stopped` says why).
    pub exit_code: Option<i32>,
    pub stopped: Option<String>,
    pub stdout: String,
    pub stderr: String,
    /// The middle of a long output is left out, and says so.
    pub cut: bool,
    pub duration_ms: u64,
}

/// A picture of a device's screen.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectPicture {
    pub session: uuid::Uuid,
    /// `image/jpeg`.
    pub media_type: String,
    pub width: u16,
    pub height: u16,
    /// Of the picture, in bytes.
    pub size: u64,
    /// The picture, in base64.
    pub data: String,
}

/// A text file on a device.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectFile {
    pub session: uuid::Uuid,
    pub path: String,
    pub size: u64,
    pub content: String,
}

/// What a shell that Floor holds open on a device printed since the last request.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectShell {
    pub session: uuid::Uuid,
    pub output: String,
    /// Bytes from before that nobody read in time.
    pub left_out: u64,
    /// Why it's over, once it is.
    pub ended: Option<String>,
}

/// What `floor dev` says to floord on `/v1/functions/dev`, a WebSocket of JSON messages: it runs
/// a project's functions on somebody's machine (docs/functions.md, "While you write them").
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FromDev {
    /// The first message.
    Hello {
        /// A link token of the project's.
        token: String,
        /// Whose machine this is, for the others on the project.
        name: String,
        manifest: serde_json::Value,
        /// Take the project's events even though its deployed functions would get them.
        take_events: bool,
    },
    /// It was built again.
    Manifest { manifest: serde_json::Value },
    /// The function's answer to an event.
    Answer {
        id: u64,
        status: u16,
        /// Its start is enough.
        body: String,
    },
    /// The event didn't reach the function: the event waits.
    NotRunning { id: u64, why: String },
}

/// What floord says to `floor dev`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToDev {
    /// The hello's answer.
    Welcome {
        /// Its calls to Floor go to `/v1/functions/dev/<session>/v1/…`, with the link token.
        session: String,
        /// What the function checks tokens with (`FLOOR_JWKS`, `FLOOR_ISSUER`).
        jwks: serde_json::Value,
        issuer: String,
        /// The project has deployed functions.
        deployed: bool,
    },
    /// It can't go on: the reason. floord closes the connection after it.
    Refused { why: String },
    /// This manifest isn't right: the one before it stays.
    BadManifest { why: String },
    /// Whether the project's events come here now; said after the welcome, and when it changes.
    Events { here: bool },
    /// One event, to be signed and posted to the function.
    Event {
        /// For its answer.
        id: u64,
        handler: String,
        event: String,
        kind: String,
        attempt: u32,
        /// JSON.
        body: String,
    },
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
            ..Default::default()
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
            color: None,
            parent: None,
            environment: "production".into(),
            org: None,
            timezone: "UTC".into(),
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: OffsetDateTime::UNIX_EPOCH,
        };
        let json = serde_json::to_value(&project).unwrap();
        assert_eq!(json["created_at"], "1970-01-01T00:00:00Z");
    }
}
