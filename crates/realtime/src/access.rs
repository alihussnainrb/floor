//! Who hears what: a project's signed-in users are scoped by their active organization and by
//! the access each `app:` channel declares. Operators, service tokens and backends hear
//! everything of their project.
//!
//! - `devices` and `mqtt:` channels follow the project's `device_channels` setting: everything
//!   (`all`, projects from before organizations), only their organization's devices (`org`), or
//!   nothing (`none`).
//! - A declared `app:` channel names the roles (or the organization permission) that may listen,
//!   and whether its messages are published into one organization.
//! - Undeclared `app:` channels are open to every signed-in user, or refused (`declared`).
//! - Any message published into an organization reaches only that organization's members.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use floor_core::{Error, Result};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::RealtimeState;
use crate::hub::{Access, ChannelRule, DeviceChannels, Msg, Pattern, parse_pattern};

/// How often every device's organization is read again (moves made through Floor's own routes
/// and the engine are heard at once).
const DEVICE_ORGS_EVERY: Duration = Duration::from_secs(15);

/// A project's realtime settings, as the API shows and takes them.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RealtimeSettings {
    /// `all`, `org` or `none`.
    pub device_channels: String,
    /// `open` or `declared`.
    pub app_channels: String,
    /// The declared `app:` channels, by the live backend or here, with who may listen.
    #[serde(default)]
    pub channels: Vec<ChannelAccess>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChannelAccess {
    pub name: String,
    #[serde(default)]
    pub roles: Vec<String>,
    #[serde(default)]
    pub permission: Option<String>,
    #[serde(default)]
    pub org: bool,
    /// Declared in these settings, not by the project's live backend. Only shown: what the API
    /// takes is always declared here.
    #[serde(default, skip_deserializing)]
    pub from_settings: bool,
}

/// The most `app:` channels a project may declare in its settings.
const MAX_CHANNELS: usize = 100;

/// The project's access, loaded once and kept until it changes.
pub async fn access(s: &RealtimeState, project: &str) -> Result<Arc<Access>> {
    if let Some(a) = s.hub.access(project) {
        return Ok(a);
    }
    let a = load(s, project).await?;
    s.hub.set_access(project, a);
    Ok(s.hub.access(project).unwrap_or_default())
}

#[derive(sqlx::FromRow)]
struct ChannelRow {
    name: String,
    roles: Vec<String>,
    permission: Option<String>,
    org_scoped: bool,
    from_settings: bool,
}

async fn load(s: &RealtimeState, project: &str) -> Result<Access> {
    let row: Option<(Uuid, String, String)> = sqlx::query_as(
        "SELECT id, realtime_device_channels, realtime_app_channels FROM core.projects WHERE slug = $1",
    )
    .bind(project)
    .fetch_optional(&s.identity.db)
    .await?;
    let Some((id, device, app)) = row else {
        return Err(Error::not_found(format!("no project {project:?}")));
    };
    let rules: Vec<ChannelRow> = sqlx::query_as(
        "SELECT name, roles, permission, org_scoped, from_settings
         FROM core.realtime_channels WHERE project_id = $1",
    )
    .bind(id)
    .fetch_all(&s.identity.db)
    .await?;
    Ok(Access {
        device_channels: DeviceChannels::parse(&device).unwrap_or_default(),
        declared_only: app == "declared",
        channels: rules
            .into_iter()
            .map(|r| {
                (
                    r.name,
                    ChannelRule {
                        roles: r.roles,
                        permission: r.permission,
                        org: r.org_scoped,
                        from_settings: r.from_settings,
                    },
                )
            })
            .collect(),
    })
}

/// The project's settings and declared channels.
pub async fn settings(s: &RealtimeState, project: &str) -> Result<RealtimeSettings> {
    let a = access(s, project).await?;
    let mut channels: Vec<ChannelAccess> = a
        .channels
        .iter()
        .map(|(name, r)| ChannelAccess {
            name: name.clone(),
            roles: r.roles.clone(),
            permission: r.permission.clone(),
            org: r.org,
            from_settings: r.from_settings,
        })
        .collect();
    channels.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(RealtimeSettings {
        device_channels: a.device_channels.as_str().into(),
        app_channels: if a.declared_only { "declared" } else { "open" }.into(),
        channels,
    })
}

/// Changes who may hear `devices`/`mqtt:` and undeclared `app:` channels. Connections open now
/// follow the new rules from the next message on.
pub async fn set_settings(
    s: &RealtimeState,
    project: &str,
    device_channels: Option<&str>,
    app_channels: Option<&str>,
) -> Result<RealtimeSettings> {
    if let Some(d) = device_channels
        && DeviceChannels::parse(d).is_none()
    {
        return Err(Error::invalid("device_channels is all, org or none"));
    }
    if let Some(a) = app_channels
        && !matches!(a, "open" | "declared")
    {
        return Err(Error::invalid("app_channels is open or declared"));
    }
    let done = sqlx::query(
        "UPDATE core.projects
            SET realtime_device_channels = COALESCE($2, realtime_device_channels),
                realtime_app_channels = COALESCE($3, realtime_app_channels)
          WHERE slug = $1",
    )
    .bind(project)
    .bind(device_channels)
    .bind(app_channels)
    .execute(&s.identity.db)
    .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found(format!("no project {project:?}")));
    }
    let a = load(s, project).await?;
    s.hub.set_access(project, a);
    settings(s, project).await
}

/// Checks channels someone declares in the settings: names Floor takes on `app:<name>`, each
/// once, and permissions written as `feature:action`.
pub fn check_channels(channels: &[ChannelAccess]) -> Result<()> {
    if channels.len() > MAX_CHANNELS {
        return Err(Error::invalid(format!(
            "a project declares at most {MAX_CHANNELS} channels"
        )));
    }
    let mut seen = std::collections::HashSet::new();
    for c in channels {
        let name = &c.name;
        if name.starts_with("app:") {
            return Err(Error::invalid(format!(
                "name the channel without app:, as {:?}",
                name.trim_start_matches("app:")
            )));
        }
        let channel = format!("app:{name}");
        if parse_pattern("", &channel)? != Pattern::Exact(channel) {
            return Err(Error::invalid(format!("{name:?} has spaces around it")));
        }
        if !seen.insert(name) {
            return Err(Error::invalid(format!("app:{name} is declared twice")));
        }
        if c.roles.len() > 50 || c.roles.iter().any(|r| r.is_empty() || r.len() > 64) {
            return Err(Error::invalid(format!(
                "app:{name}: at most 50 roles, each named in at most 64 characters"
            )));
        }
        if let Some(p) = &c.permission
            && (p.len() > 100
                || p.split(':').count() != 2
                || p.split(':').any(str::is_empty)
                || p.contains(char::is_whitespace))
        {
            return Err(Error::invalid(format!(
                "app:{name}: a permission looks like tickets:read"
            )));
        }
    }
    Ok(())
}

/// Makes the channels declared in the project's settings exactly `channels`, for a project
/// whose backend isn't on the framework. One the live backend declares stays the backend's
/// (409).
pub async fn declare_channels(
    s: &RealtimeState,
    project: &str,
    channels: &[ChannelAccess],
) -> Result<RealtimeSettings> {
    check_channels(channels)?;
    let mut tx = s.identity.db.begin().await?;
    // One change at a time: two at once would mix their lists.
    let project_id: Uuid =
        sqlx::query_scalar("SELECT id FROM core.projects WHERE slug = $1 FOR UPDATE")
            .bind(project)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(|| Error::not_found(format!("no project {project:?}")))?;
    sqlx::query("DELETE FROM core.realtime_channels WHERE project_id = $1 AND from_settings")
        .bind(project_id)
        .execute(&mut *tx)
        .await?;
    for c in channels {
        let done = sqlx::query(
            "INSERT INTO core.realtime_channels
                 (project_id, name, roles, permission, org_scoped, from_settings)
             VALUES ($1, $2, $3, $4, $5, true)
             ON CONFLICT (project_id, name) DO NOTHING",
        )
        .bind(project_id)
        .bind(&c.name)
        .bind(&c.roles)
        .bind(&c.permission)
        .bind(c.org)
        .execute(&mut *tx)
        .await?;
        if done.rows_affected() == 0 {
            return Err(Error::conflict(format!(
                "the project's backend declares app:{} itself; change it there",
                c.name
            )));
        }
    }
    tx.commit().await?;
    let a = load(s, project).await?;
    s.hub.set_access(project, a);
    settings(s, project).await
}

/// Makes the channels the project's backend declares exactly `channels` (a backend version went
/// live). Those declared in the settings stay, unless the backend now declares the same name.
pub async fn set_channels(
    s: &RealtimeState,
    project: &str,
    channels: Vec<ChannelAccess>,
) -> Result<()> {
    let project_id: Uuid = sqlx::query_scalar("SELECT id FROM core.projects WHERE slug = $1")
        .bind(project)
        .fetch_optional(&s.identity.db)
        .await?
        .ok_or_else(|| Error::not_found(format!("no project {project:?}")))?;
    let mut tx = s.identity.db.begin().await?;
    sqlx::query("DELETE FROM core.realtime_channels WHERE project_id = $1 AND NOT from_settings")
        .bind(project_id)
        .execute(&mut *tx)
        .await?;
    for c in &channels {
        sqlx::query(
            "INSERT INTO core.realtime_channels (project_id, name, roles, permission, org_scoped)
             VALUES ($1, $2, $3, $4, $5)
             ON CONFLICT (project_id, name) DO UPDATE
                SET roles = EXCLUDED.roles, permission = EXCLUDED.permission,
                    org_scoped = EXCLUDED.org_scoped, from_settings = false, updated_at = now()",
        )
        .bind(project_id)
        .bind(&c.name)
        .bind(&c.roles)
        .bind(&c.permission)
        .bind(c.org)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    let a = load(s, project).await?;
    s.hub.set_access(project, a);
    Ok(())
}

/// Reads every device's organization now and then, so the hub can tag device messages.
pub fn spawn_device_orgs(s: RealtimeState) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(DEVICE_ORGS_EVERY);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            match floor_devices::registry::all_orgs(&s.identity.db).await {
                Ok(rows) => {
                    let mut all: HashMap<String, HashMap<String, Arc<str>>> = HashMap::new();
                    for (project, hw, org) in rows {
                        all.entry(project)
                            .or_default()
                            .insert(hw, Arc::from(org.to_string()));
                    }
                    s.hub.set_device_orgs(all);
                }
                Err(e) => tracing::warn!(error = %e, "reading devices' organizations failed"),
            }
        }
    });
}

/// One listening connection's scope. The project's own rules aren't kept here: they are asked for
/// with each message, so a change reaches the connections that are open.
#[derive(Debug, Clone)]
pub enum Listener {
    /// Operators, service tokens, backends: everything of the project.
    All,
    /// A signed-in user of the project.
    User {
        roles: Vec<String>,
        /// Their active organization's id.
        org: Option<String>,
        org_permissions: Vec<String>,
    },
}

impl Listener {
    /// A signed-in user, from their access token's claims.
    pub fn user(claims: &serde_json::Value) -> Self {
        let list = |k: &str| -> Vec<String> {
            claims[k]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default()
        };
        Self::User {
            roles: list("roles"),
            org: claims["org_id"].as_str().map(str::to_owned),
            org_permissions: list("org_permissions"),
        }
    }

    /// Whether this listener may subscribe to `p`; the refusal says why.
    pub fn check(&self, p: &Pattern, access: &Access) -> Result<()> {
        self.may_hear(
            match p {
                Pattern::Exact(c) => c,
                Pattern::Mqtt(_) => "mqtt:",
            },
            access,
        )
    }

    fn may_hear(&self, channel: &str, access: &Access) -> Result<()> {
        let Self::User {
            roles,
            org,
            org_permissions,
        } = self
        else {
            return Ok(());
        };
        if is_device_channel(channel) {
            return match access.device_channels {
                DeviceChannels::All => Ok(()),
                DeviceChannels::Org if org.is_some() => Ok(()),
                DeviceChannels::Org => Err(Error::forbidden(
                    "choose an organization first: this project shows each organization only its own devices",
                )),
                DeviceChannels::None => Err(Error::forbidden(
                    "this project doesn't share device channels with signed-in users",
                )),
            };
        }
        let Some(name) = channel.strip_prefix("app:") else {
            return Ok(());
        };
        match access.channels.get(name) {
            Some(rule) => {
                let by_role = rule.roles.is_empty() && rule.permission.is_none()
                    || roles.iter().any(|r| rule.roles.contains(r));
                let by_org_role = rule
                    .permission
                    .as_ref()
                    .is_some_and(|p| org_permissions.contains(p));
                if !by_role && !by_org_role {
                    return Err(Error::forbidden(format!(
                        "you may not listen on app:{name}"
                    )));
                }
                if rule.org && org.is_none() {
                    return Err(Error::forbidden(format!(
                        "app:{name} is per organization: choose one first"
                    )));
                }
                Ok(())
            }
            None if access.declared_only => Err(Error::forbidden(format!(
                "app:{name} isn't a channel this project's backend declares"
            ))),
            None => Ok(()),
        }
    }

    /// Whether this listener hears `m` (on a channel it subscribed to).
    pub fn allows(&self, m: &Msg, access: &Access) -> bool {
        let Self::User { org, .. } = self else {
            return true;
        };
        if self.may_hear(&m.channel, access).is_err() {
            return false;
        }
        if let Some(o) = &m.org {
            return org.as_deref() == Some(&**o);
        }
        if is_device_channel(&m.channel) {
            return access.device_channels == DeviceChannels::All;
        }
        // An org-scoped channel's message published without an organization (by an operator
        // or a service token over HTTP) goes to everyone allowed on the channel.
        true
    }
}

fn is_device_channel(channel: &str) -> bool {
    channel == "devices" || channel.starts_with("mqtt:")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use time::OffsetDateTime;

    fn msg(channel: &str, org: Option<&str>) -> Msg {
        Msg {
            channel: channel.into(),
            data: json!({}),
            at: OffsetDateTime::now_utc(),
            org: org.map(Arc::from),
        }
    }

    fn user(org: Option<&str>, roles: &[&str], perms: &[&str]) -> Listener {
        Listener::user(&json!({ "roles": roles, "org_id": org, "org_permissions": perms }))
    }

    #[test]
    fn org_messages_reach_only_their_org() {
        let a = Access {
            device_channels: DeviceChannels::Org,
            ..Default::default()
        };
        let alice = user(Some("org-a"), &[], &[]);
        let bob = user(Some("org-b"), &[], &[]);
        let m = msg("mqtt:sl/GW-1/telemetry", Some("org-a"));
        assert!(alice.allows(&m, &a));
        assert!(!bob.allows(&m, &a));
        // A device with no organization: nobody in org mode.
        assert!(!alice.allows(&msg("devices", None), &a));
        assert!(Listener::All.allows(&m, &a));
    }

    #[test]
    fn device_channels_follow_the_setting() {
        let mut a = Access::default();
        let p = Pattern::Exact("devices".into());
        assert!(user(None, &[], &[]).check(&p, &a).is_ok());
        a.device_channels = DeviceChannels::Org;
        assert!(user(None, &[], &[]).check(&p, &a).is_err());
        assert!(user(Some("o"), &[], &[]).check(&p, &a).is_ok());
        a.device_channels = DeviceChannels::None;
        assert!(user(Some("o"), &[], &[]).check(&p, &a).is_err());
    }

    #[test]
    fn a_changed_rule_counts_from_the_next_message() {
        let mut a = Access::default();
        let who = user(Some("o"), &["viewer"], &[]);
        let (device, lamp) = (msg("devices", Some("o")), msg("app:lamps", None));
        assert!(who.allows(&device, &a) && who.allows(&lamp, &a));
        a.device_channels = DeviceChannels::None;
        a.channels.insert(
            "lamps".into(),
            ChannelRule {
                roles: vec!["operator".into()],
                ..Default::default()
            },
        );
        assert!(!who.allows(&device, &a) && !who.allows(&lamp, &a));
    }

    #[test]
    fn declared_channels_check_roles_and_org_permissions() {
        let mut a = Access::default();
        a.channels.insert(
            "alerts".into(),
            ChannelRule {
                roles: vec!["operator".into()],
                permission: Some("alerts:read".into()),
                org: true,
                from_settings: false,
            },
        );
        let p = Pattern::Exact("app:alerts".into());
        assert!(user(Some("o"), &["operator"], &[]).check(&p, &a).is_ok());
        assert!(user(Some("o"), &[], &["alerts:read"]).check(&p, &a).is_ok());
        assert!(user(Some("o"), &["viewer"], &[]).check(&p, &a).is_err());
        // Per organization: none chosen, refused.
        assert!(user(None, &["operator"], &[]).check(&p, &a).is_err());
        // Undeclared: open unless the project says declared only.
        let q = Pattern::Exact("app:other".into());
        assert!(user(None, &[], &[]).check(&q, &a).is_ok());
        a.declared_only = true;
        assert!(user(None, &[], &[]).check(&q, &a).is_err());
    }
}
