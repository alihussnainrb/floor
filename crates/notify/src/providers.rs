//! A project's providers: the services its email, SMS, push and WhatsApp go out through.
//!
//! Email and SMS go through the channel's main provider and, when it can't be reached, its
//! backup. Push sends each device's token through the provider for its service (Expo, Firebase,
//! Apple). WhatsApp goes out on the main number, then the backup, each a `whatsapp_cloud`
//! provider on Meta's Cloud API (see [`crate::whatsapp`]). A project without an email provider
//! gets Floor's built-in email, a small monthly allowance for getting started; without an Expo
//! provider, Floor's own Expo access.
//!
//! Settings that aren't secret (addresses, hosts, account ids) are stored as JSON and shown;
//! secrets are sealed under the master key and never returned.

use std::collections::HashMap;

use floor::api::{
    BuiltinEmail, Channel, Message, MessageProvider, MessagingOverview, ProviderKind, ProviderRole,
    PushKind, PutProvider,
};
use floor_core::crypto::Sealed;
use floor_core::{Error, Result, projects};
use serde_json::{Map, Value};
use sqlx::types::Json;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{NotifyState, drivers, email, templates, whatsapp};

/// One setting of a provider kind.
pub(crate) struct Field {
    pub name: &'static str,
    pub secret: bool,
    pub required: bool,
    /// The values it may take, when it's a choice.
    pub choices: &'static [&'static str],
}

const fn f(name: &'static str, secret: bool, required: bool) -> Field {
    Field {
        name,
        secret,
        required,
        choices: &[],
    }
}

const SMTP: &[Field] = &[
    f("host", false, true),
    f("port", false, true),
    Field {
        name: "security",
        secret: false,
        required: true,
        choices: &["tls", "starttls", "none"],
    },
    f("username", false, false),
    f("password", true, false),
    f("from_email", false, true),
    f("from_name", false, false),
    f("reply_to", false, false),
];
const RESEND: &[Field] = &[
    f("api_key", true, true),
    f("from_email", false, true),
    f("from_name", false, false),
    f("reply_to", false, false),
];
const SES: &[Field] = &[
    f("region", false, true),
    f("access_key_id", false, true),
    f("secret_access_key", true, true),
    f("from_email", false, true),
    f("from_name", false, false),
    f("reply_to", false, false),
    f("configuration_set", false, false),
];
const POSTMARK: &[Field] = &[
    f("server_token", true, true),
    f("from_email", false, true),
    f("from_name", false, false),
    f("reply_to", false, false),
    f("message_stream", false, false),
];
const TWILIO: &[Field] = &[
    f("account_sid", false, true),
    f("auth_token", true, true),
    f("from", false, false),
    f("messaging_service_sid", false, false),
];
const VONAGE: &[Field] = &[
    f("api_key", false, true),
    f("api_secret", true, true),
    f("from", false, true),
];
const WEBHOOK: &[Field] = &[f("url", false, true), f("signing_secret", true, false)];
const EXPO: &[Field] = &[f("access_token", true, false)];
const FCM: &[Field] = &[
    f("service_account", true, true),
    // Read from the service account when it's saved.
    f("project_id", false, false),
    f("client_email", false, false),
];
/// A WhatsApp number on Meta's Cloud API: Meta's ids for it and its business account, the
/// token Floor calls Graph with (a system user's permanent token), the Meta app's secret (it
/// signs the webhooks), and the token Meta's webhook check sends back (Floor makes one when
/// it's left out).
const WHATSAPP_CLOUD: &[Field] = &[
    f("phone_number_id", false, true),
    f("waba_id", false, true),
    f("verify_token", false, false),
    f("purpose", false, false),
    f("access_token", true, true),
    f("app_secret", true, true),
];
const APNS: &[Field] = &[
    f("team_id", false, true),
    f("key_id", false, true),
    f("bundle_id", false, true),
    Field {
        name: "environment",
        secret: false,
        required: true,
        choices: &["production", "sandbox"],
    },
    f("private_key", true, true),
];

pub(crate) fn fields(kind: ProviderKind) -> &'static [Field] {
    match kind {
        ProviderKind::Smtp => SMTP,
        ProviderKind::Resend => RESEND,
        ProviderKind::Ses => SES,
        ProviderKind::Postmark => POSTMARK,
        ProviderKind::Twilio => TWILIO,
        ProviderKind::Vonage => VONAGE,
        ProviderKind::Webhook => WEBHOOK,
        ProviderKind::Expo => EXPO,
        ProviderKind::Fcm => FCM,
        ProviderKind::Apns => APNS,
        ProviderKind::WhatsappCloud => WHATSAPP_CLOUD,
    }
}

pub(crate) fn display(kind: ProviderKind) -> &'static str {
    match kind {
        ProviderKind::Smtp => "SMTP",
        ProviderKind::Resend => "Resend",
        ProviderKind::Ses => "Amazon SES",
        ProviderKind::Postmark => "Postmark",
        ProviderKind::Twilio => "Twilio",
        ProviderKind::Vonage => "Vonage",
        ProviderKind::Webhook => "Your own endpoint",
        ProviderKind::Expo => "Expo",
        ProviderKind::Fcm => "Firebase Cloud Messaging",
        ProviderKind::Apns => "Apple Push Notification service",
        ProviderKind::WhatsappCloud => "WhatsApp number",
    }
}

fn kind(s: &str) -> ProviderKind {
    ProviderKind::ALL
        .into_iter()
        .find(|k| k.as_str() == s)
        .unwrap_or(ProviderKind::Webhook)
}

fn role(s: &str) -> ProviderRole {
    match s {
        "main" => ProviderRole::Main,
        "backup" => ProviderRole::Backup,
        _ => ProviderRole::Off,
    }
}

fn role_str(r: ProviderRole) -> &'static str {
    match r {
        ProviderRole::Main => "main",
        ProviderRole::Backup => "backup",
        ProviderRole::Off => "off",
    }
}

fn seal_name(id: Uuid) -> String {
    format!("provider:{id}")
}

/// A provider ready to send through, its secrets open.
#[derive(Clone)]
pub(crate) struct Provider {
    pub id: Uuid,
    pub project_id: Uuid,
    pub kind: ProviderKind,
    pub name: String,
    pub settings: Map<String, Value>,
    pub secrets: Map<String, Value>,
}

impl Provider {
    /// A setting as text ("" when unset).
    pub fn s(&self, key: &str) -> String {
        text(self.settings.get(key))
    }

    pub fn secret(&self, key: &str) -> String {
        text(self.secrets.get(key))
    }
}

fn text(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    project_id: Uuid,
    project: String,
    kind: String,
    name: String,
    role: String,
    settings: Json<Map<String, Value>>,
    secret_key_id: Option<i16>,
    secret: Option<Vec<u8>>,
    checked_at: Option<OffsetDateTime>,
    check_error: Option<String>,
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
}

/// Providers of kinds Floor no longer has (`openwa`, before WhatsApp moved to Meta's Cloud API)
/// stay in the table, switched off, but aren't listed or used.
const SELECT: &str = "SELECT r.id, r.project_id, p.slug AS project, r.kind, r.name, r.role,
        r.settings, r.secret_key_id, r.secret, r.checked_at, r.check_error, r.created_at,
        r.updated_at
     FROM notify.providers r JOIN core.projects p ON p.id = r.project_id AND r.kind <> 'openwa'";

impl Row {
    fn secrets(&self, s: &NotifyState) -> Result<Map<String, Value>> {
        let (Some(key_id), Some(bytes)) = (self.secret_key_id, &self.secret) else {
            return Ok(Map::new());
        };
        let plain = s.secrets.open(
            self.project_id,
            &seal_name(self.id),
            &Sealed {
                key_id,
                bytes: bytes.clone(),
            },
        )?;
        serde_json::from_slice(&plain)
            .map_err(|e| Error::Internal(anyhow::anyhow!("a provider's secrets: {e}")))
    }

    fn public(
        &self,
        s: &NotifyState,
        numbers: &HashMap<Uuid, floor::api::WhatsappNumber>,
    ) -> MessageProvider {
        let k = kind(&self.kind);
        let mut secrets: Vec<String> = self
            .secrets(s)
            .map(|m| {
                m.iter()
                    .filter(|(_, v)| !text(Some(v)).is_empty())
                    .map(|(k, _)| k.clone())
                    .collect()
            })
            .unwrap_or_default();
        secrets.sort();
        MessageProvider {
            id: self.id,
            project: self.project.clone(),
            channel: k.channel(),
            kind: k,
            name: self.name.clone(),
            role: role(&self.role),
            settings: self.settings.0.clone(),
            secrets,
            checked_at: self.checked_at,
            check_error: self.check_error.clone(),
            whatsapp: numbers.get(&self.id).cloned(),
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }

    fn provider(&self, s: &NotifyState) -> Result<Provider> {
        Ok(Provider {
            id: self.id,
            project_id: self.project_id,
            kind: kind(&self.kind),
            name: self.name.clone(),
            settings: self.settings.0.clone(),
            secrets: self.secrets(s)?,
        })
    }
}

/// A provider as the API shows it, with its number's state when it's a WhatsApp number.
async fn public(s: &NotifyState, r: &Row) -> Result<MessageProvider> {
    let numbers = if r.kind == "whatsapp_cloud" {
        whatsapp::numbers(s, r.project_id).await?
    } else {
        HashMap::new()
    };
    Ok(r.public(s, &numbers))
}

async fn row(s: &NotifyState, slug: &str, id: Uuid) -> Result<Row> {
    sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT} WHERE r.id = $1 AND p.slug = $2"
    )))
    .bind(id)
    .bind(slug)
    .fetch_optional(&s.db)
    .await?
    .ok_or_else(|| Error::not_found("no such provider in this project"))
}

pub async fn list(s: &NotifyState, slug: &str) -> Result<Vec<MessageProvider>> {
    let project_id = projects::id_for_slug(&s.db, slug).await?;
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT} WHERE p.slug = $1
         ORDER BY r.channel, CASE r.role WHEN 'main' THEN 0 WHEN 'backup' THEN 1 ELSE 2 END,
                  r.created_at"
    )))
    .bind(slug)
    .fetch_all(&s.db)
    .await?;
    let numbers = if rows.iter().any(|r| r.kind == "whatsapp_cloud") {
        whatsapp::numbers(s, project_id).await?
    } else {
        HashMap::new()
    };
    Ok(rows.iter().map(|r| r.public(s, &numbers)).collect())
}

/// This month's sends through Floor's built-in email.
async fn builtin_used(s: &NotifyState, project_id: Uuid) -> Result<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM notify.messages
         WHERE project_id = $1 AND builtin AND created_at >= date_trunc('month', now())",
    )
    .bind(project_id)
    .fetch_one(&s.db)
    .await?)
}

pub async fn overview(s: &NotifyState, slug: &str) -> Result<MessagingOverview> {
    let project_id = projects::id_for_slug(&s.db, slug).await?;
    let from = if s.mailer.is_some() {
        email::pick_sender(s, Some(project_id), None)
            .await
            .ok()
            .map(|(a, _)| a)
    } else {
        None
    };
    Ok(MessagingOverview {
        providers: list(s, slug).await?,
        builtin_email: BuiltinEmail {
            available: from.is_some() && s.email.builtin_monthly > 0,
            from,
            used_this_month: builtin_used(s, project_id).await?,
            monthly_limit: s.email.builtin_monthly,
        },
        builtin_push: s.push.is_some(),
        whatsapp: s.whatsapp_on(),
    })
}

/// Whether a project may send one more email through Floor's built-in email.
pub(crate) async fn builtin_allowance(s: &NotifyState, project_id: Uuid) -> Result<()> {
    if s.email.builtin_monthly <= 0 {
        return Err(Error::invalid(
            "this project has no email provider: add one under Messages → Providers",
        ));
    }
    if builtin_used(s, project_id).await? >= s.email.builtin_monthly {
        return Err(Error::invalid(format!(
            "Floor's built-in email is for getting started, {} a month, and this project has used \
             it up: add an email provider under Messages → Providers",
            s.email.builtin_monthly
        )));
    }
    Ok(())
}

/// The providers a channel's message tries, in order: the main one, then the backup.
pub(crate) async fn route(
    s: &NotifyState,
    project_id: Uuid,
    channel: Channel,
) -> Result<Vec<Provider>> {
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT} WHERE r.project_id = $1 AND r.channel = $2 AND r.role IN ('main', 'backup')
         ORDER BY r.role = 'backup'"
    )))
    .bind(project_id)
    .bind(templates::channel_str(channel))
    .fetch_all(&s.db)
    .await?;
    rows.iter().map(|r| r.provider(s)).collect()
}

/// A project's push providers that are on, by the tokens they send to.
pub(crate) async fn push_routes(
    s: &NotifyState,
    project_id: Uuid,
) -> Result<HashMap<PushKind, Provider>> {
    let rows: Vec<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{SELECT} WHERE r.project_id = $1 AND r.channel = 'push' AND r.role = 'main'"
    )))
    .bind(project_id)
    .fetch_all(&s.db)
    .await?;
    let mut out = HashMap::new();
    for r in &rows {
        let p = r.provider(s)?;
        if let Some(k) = p.kind.push_kind() {
            out.insert(k, p);
        }
    }
    Ok(out)
}

pub(crate) async fn by_id(s: &NotifyState, id: Uuid) -> Result<Option<Provider>> {
    let r: Option<Row> = sqlx::query_as(sqlx::AssertSqlSafe(format!("{SELECT} WHERE r.id = $1")))
        .bind(id)
        .fetch_optional(&s.db)
        .await?;
    r.map(|r| r.provider(s)).transpose()
}

// --- adding and changing ---------------------------------------------------------------------

/// Settings and secrets for `kind`, from what was sent over what was there.
fn merge(
    kind: ProviderKind,
    settings_in: Option<&Map<String, Value>>,
    old_settings: &Map<String, Value>,
    secrets_in: &Map<String, Value>,
    old_secrets: &Map<String, Value>,
) -> Result<(Map<String, Value>, Map<String, Value>)> {
    let spec = fields(kind);
    let known = |k: &str, secret: bool| spec.iter().any(|f| f.name == k && f.secret == secret);
    if let Some(m) = settings_in
        && let Some(k) = m.keys().find(|k| !known(k, false))
    {
        return Err(Error::invalid(format!(
            "{} has no setting {k:?} (secrets go in `secrets`)",
            display(kind)
        )));
    }
    if let Some(k) = secrets_in.keys().find(|k| !known(k, true)) {
        return Err(Error::invalid(format!(
            "{} has no secret {k:?}",
            display(kind)
        )));
    }
    let mut settings = Map::new();
    let mut secrets = old_secrets.clone();
    for field in spec {
        let value = if field.secret {
            secrets_in
                .get(field.name)
                .map(|v| text(Some(v)).trim().to_owned())
        } else {
            let src = settings_in.unwrap_or(old_settings);
            Some(text(src.get(field.name)).trim().to_owned())
        };
        if field.secret {
            if let Some(v) = value {
                if v.is_empty() {
                    secrets.remove(field.name);
                } else {
                    secrets.insert(field.name.into(), Value::String(v));
                }
            }
            continue;
        }
        let v = value.unwrap_or_default();
        if v.chars().count() > 500 {
            return Err(Error::invalid(format!("{} is too long", field.name)));
        }
        if !field.choices.is_empty() && !v.is_empty() && !field.choices.contains(&v.as_str()) {
            return Err(Error::invalid(format!(
                "{} is one of {}",
                field.name,
                field.choices.join(", ")
            )));
        }
        if !v.is_empty() {
            settings.insert(field.name.into(), Value::String(v));
        }
    }
    for field in spec {
        let set = if field.secret {
            secrets.contains_key(field.name)
        } else {
            settings.contains_key(field.name)
        };
        if field.required && !set {
            return Err(Error::invalid(format!(
                "{} needs {}",
                display(kind),
                field.name
            )));
        }
    }
    Ok((settings, secrets))
}

/// What each kind's settings must look like, past being present.
fn check_values(
    kind: ProviderKind,
    settings: &mut Map<String, Value>,
    secrets: &mut Map<String, Value>,
) -> Result<()> {
    let get = |m: &Map<String, Value>, k: &str| text(m.get(k));
    for key in ["from_email", "reply_to"] {
        let v = get(settings, key);
        if !v.is_empty() {
            let (address, _) = email::parse_address(&v)?;
            settings.insert(key.into(), Value::String(address));
        }
    }
    match kind {
        ProviderKind::Smtp => {
            let port = get(settings, "port");
            if !port.parse::<u16>().is_ok_and(|p| p > 0) {
                return Err(Error::invalid("port is a number, like 465 or 587"));
            }
            let host = get(settings, "host");
            if host.contains('/') || host.contains(':') || host.contains(char::is_whitespace) {
                return Err(Error::invalid(
                    "host is the server's name, like smtp.resend.com",
                ));
            }
        }
        ProviderKind::Ses => {
            let region = get(settings, "region");
            if !region
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
            {
                return Err(Error::invalid("region is an AWS region, like eu-west-1"));
            }
        }
        ProviderKind::Twilio => {
            if !get(settings, "account_sid").starts_with("AC") {
                return Err(Error::invalid(
                    "account_sid is your Twilio account's SID, starting AC",
                ));
            }
            let from = get(settings, "from");
            let service = get(settings, "messaging_service_sid");
            if from.is_empty() && service.is_empty() {
                return Err(Error::invalid(
                    "Twilio needs a from number (+…) or a messaging_service_sid (MG…)",
                ));
            }
            if !from.is_empty() {
                settings.insert("from".into(), Value::String(drivers::phone(&from)?));
            }
        }
        ProviderKind::Vonage => {
            let from = get(settings, "from");
            if from.starts_with('+') {
                settings.insert("from".into(), Value::String(drivers::phone(&from)?));
            }
        }
        ProviderKind::Webhook => {
            let url = get(settings, "url");
            let parsed = reqwest::Url::parse(&url)
                .map_err(|_| Error::invalid("url is your endpoint's https:// address"))?;
            let local = matches!(parsed.host_str(), Some("localhost" | "127.0.0.1"));
            if parsed.scheme() != "https" && !(local && s_dev(parsed.scheme())) {
                return Err(Error::invalid("url is your endpoint's https:// address"));
            }
            if !secrets.contains_key("signing_secret") {
                secrets.insert(
                    "signing_secret".into(),
                    Value::String(format!("whsec_{}", drivers::random_hex(24))),
                );
            }
        }
        ProviderKind::Fcm => {
            let raw = get(secrets, "service_account");
            let account: Value = serde_json::from_str(&raw).map_err(|_| {
                Error::invalid("service_account is the JSON key file of a Firebase service account")
            })?;
            let (Some(project), Some(client), Some(_)) = (
                account["project_id"].as_str(),
                account["client_email"].as_str(),
                account["private_key"].as_str(),
            ) else {
                return Err(Error::invalid(
                    "the service account JSON has no project_id, client_email or private_key",
                ));
            };
            settings.insert("project_id".into(), Value::String(project.into()));
            settings.insert("client_email".into(), Value::String(client.into()));
        }
        ProviderKind::Apns => {
            let key = get(secrets, "private_key");
            drivers::apns_key(&key)?;
        }
        ProviderKind::WhatsappCloud => {
            if get(settings, "purpose").chars().count() > 200 {
                return Err(Error::invalid("purpose is up to 200 characters"));
            }
            for (key, what) in [
                (
                    "phone_number_id",
                    "the Phone number ID WhatsApp Manager shows",
                ),
                ("waba_id", "the WhatsApp Business Account ID"),
            ] {
                let v = get(settings, key);
                if !(5..=32).contains(&v.len()) || !v.chars().all(|c| c.is_ascii_digit()) {
                    return Err(Error::invalid(format!("{key} is {what}: digits only")));
                }
            }
            let verify = get(settings, "verify_token");
            if verify.is_empty() {
                settings.insert(
                    "verify_token".into(),
                    Value::String(format!("floor_{}", drivers::random_hex(16))),
                );
            } else if verify.len() < 8
                || verify.len() > 100
                || !verify.chars().all(|c| c.is_ascii_graphic())
            {
                return Err(Error::invalid(
                    "verify_token is 8 to 100 characters without spaces",
                ));
            }
            for key in ["access_token", "app_secret"] {
                let v = get(secrets, key);
                if v.chars().any(char::is_whitespace) || v.len() > 1000 {
                    return Err(Error::invalid(format!(
                        "{key} is the value Meta shows, without spaces"
                    )));
                }
            }
        }
        _ => {}
    }
    Ok(())
}

/// Plain http is for an endpoint on this machine in development only.
fn s_dev(scheme: &str) -> bool {
    scheme == "http" && cfg!(debug_assertions)
}

fn seal(
    s: &NotifyState,
    project_id: Uuid,
    id: Uuid,
    secrets: &Map<String, Value>,
) -> Result<(Option<i16>, Option<Vec<u8>>)> {
    if secrets.is_empty() {
        return Ok((None, None));
    }
    let plain = serde_json::to_vec(secrets).map_err(|e| Error::Internal(e.into()))?;
    let sealed = s.secrets.seal(project_id, &seal_name(id), &plain)?;
    Ok((Some(sealed.key_id), Some(sealed.bytes)))
}

/// Make room for `id` to take `role`: the channel's main becomes the backup, and the backup is
/// switched off.
async fn make_room(
    tx: &mut sqlx::PgConnection,
    project_id: Uuid,
    id: Uuid,
    kind: ProviderKind,
    role: ProviderRole,
) -> Result<()> {
    let channel = templates::channel_str(kind.channel());
    // Out of the way first, so a backup becoming the main never meets the old main on its way
    // to backup.
    sqlx::query("UPDATE notify.providers SET role = 'off' WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    match (kind.channel(), role) {
        (_, ProviderRole::Off) => {}
        (Channel::Push, _) => {
            sqlx::query(
                "UPDATE notify.providers SET role = 'off', updated_at = now()
                 WHERE project_id = $1 AND kind = $2 AND role = 'main' AND id <> $3",
            )
            .bind(project_id)
            .bind(kind.as_str())
            .bind(id)
            .execute(&mut *tx)
            .await?;
        }
        (_, ProviderRole::Backup) => {
            sqlx::query(
                "UPDATE notify.providers SET role = 'off', updated_at = now()
                 WHERE project_id = $1 AND channel = $2 AND role = 'backup' AND id <> $3",
            )
            .bind(project_id)
            .bind(channel)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        }
        (_, ProviderRole::Main) => {
            sqlx::query(
                "UPDATE notify.providers SET role = 'off', updated_at = now()
                 WHERE project_id = $1 AND channel = $2 AND role = 'backup' AND id <> $3",
            )
            .bind(project_id)
            .bind(channel)
            .bind(id)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "UPDATE notify.providers SET role = 'backup', updated_at = now()
                 WHERE project_id = $1 AND channel = $2 AND role = 'main' AND id <> $3",
            )
            .bind(project_id)
            .bind(channel)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        }
    }
    Ok(())
}

/// The role a new provider gets when none is asked for: main if the channel has none, else the
/// backup if it has none, else off.
async fn free_role(s: &NotifyState, project_id: Uuid, kind: ProviderKind) -> Result<ProviderRole> {
    let taken: Vec<String> = sqlx::query_scalar(
        "SELECT role FROM notify.providers
         WHERE project_id = $1 AND role <> 'off'
           AND (CASE WHEN channel = 'push' THEN kind = $3 ELSE channel = $2 END)",
    )
    .bind(project_id)
    .bind(templates::channel_str(kind.channel()))
    .bind(kind.as_str())
    .fetch_all(&s.db)
    .await?;
    Ok(if !taken.iter().any(|r| r == "main") {
        ProviderRole::Main
    } else if kind.channel() != Channel::Push && !taken.iter().any(|r| r == "backup") {
        ProviderRole::Backup
    } else {
        ProviderRole::Off
    })
}

fn check_name(name: &str) -> Result<String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 80 {
        return Err(Error::invalid("name is 1 to 80 characters"));
    }
    Ok(name.to_owned())
}

/// Look at whether Floor can use the provider, and note the answer on it.
async fn note_check(s: &NotifyState, p: &Provider) -> Result<()> {
    let error = drivers::check(s, p).await.err();
    sqlx::query("UPDATE notify.providers SET checked_at = now(), check_error = $2 WHERE id = $1")
        .bind(p.id)
        .bind(error.map(|e| e.chars().take(500).collect::<String>()))
        .execute(&s.db)
        .await?;
    Ok(())
}

pub async fn create(
    s: &NotifyState,
    slug: &str,
    input: PutProvider,
    actor: &str,
) -> Result<MessageProvider> {
    let project_id = projects::id_for_slug(&s.db, slug).await?;
    let Some(kind) = input.kind else {
        return Err(Error::invalid(
            "kind is smtp, resend, ses, postmark, twilio, vonage, webhook, expo, fcm, apns or \
             whatsapp_cloud",
        ));
    };
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM notify.providers WHERE project_id = $1")
            .bind(project_id)
            .fetch_one(&s.db)
            .await?;
    if count >= 30 {
        return Err(Error::invalid("a project has 30 providers at most"));
    }
    let (mut settings, mut secrets) = merge(
        kind,
        Some(&input.settings.clone().unwrap_or_default()),
        &Map::new(),
        &input.secrets,
        &Map::new(),
    )?;
    check_values(kind, &mut settings, &mut secrets)?;
    let role = match input.role {
        Some(ProviderRole::Backup) if kind.channel() == Channel::Push => {
            return Err(Error::invalid(
                "push providers are main or off: each sends to its own service's devices",
            ));
        }
        Some(r) => r,
        None => free_role(s, project_id, kind).await?,
    };
    let name = check_name(input.name.as_deref().unwrap_or(display(kind)))?;
    let id = Uuid::now_v7();
    // A WhatsApp number: Meta must know it, with this token, before it's saved.
    let number = if kind == ProviderKind::WhatsappCloud {
        let (pnid, waba) = (
            text(settings.get("phone_number_id")),
            text(settings.get("waba_id")),
        );
        whatsapp::ensure_free(s, &pnid, None).await?;
        let info = whatsapp::verify(s, &pnid, &waba, &text(secrets.get("access_token"))).await?;
        Some((pnid, waba, info))
    } else {
        None
    };
    let (key_id, bytes) = seal(s, project_id, id, &secrets)?;
    store_new(
        s,
        NewProvider {
            id,
            project_id,
            kind,
            name: &name,
            role,
            settings: &settings,
            key_id,
            bytes,
            number: number.as_ref(),
            actor,
        },
    )
    .await
    .map_err(|e| match e {
        // Two adds of one number at once: the table's unique key caught the second.
        Error::Internal(ref err) if err.to_string().contains("wa_cloud_phone_number_id_key") => {
            Error::conflict("this WhatsApp number is already added on this Floor")
        }
        e => e,
    })?;
    if let Some(p) = by_id(s, id).await? {
        if kind == ProviderKind::WhatsappCloud {
            whatsapp::subscribe(s, &p).await;
        }
        note_check(s, &p).await?;
    }
    public(s, &row(s, slug, id).await?).await
}

struct NewProvider<'a> {
    id: Uuid,
    project_id: Uuid,
    kind: ProviderKind,
    name: &'a str,
    role: ProviderRole,
    settings: &'a Map<String, Value>,
    key_id: Option<i16>,
    bytes: Option<Vec<u8>>,
    /// A WhatsApp number's ids and what Meta said about it.
    number: Option<&'a (String, String, whatsapp::NumberInfo)>,
    actor: &'a str,
}

async fn store_new(s: &NotifyState, n: NewProvider<'_>) -> Result<()> {
    let NewProvider {
        id,
        project_id,
        kind,
        name,
        role,
        settings,
        key_id,
        bytes,
        number,
        actor,
    } = n;
    let mut tx = s.db.begin().await?;
    make_room(&mut tx, project_id, id, kind, role).await?;
    sqlx::query(
        "INSERT INTO notify.providers
            (id, project_id, channel, kind, name, role, settings, secret_key_id, secret, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
    )
    .bind(id)
    .bind(project_id)
    .bind(templates::channel_str(kind.channel()))
    .bind(kind.as_str())
    .bind(name)
    .bind(role_str(role))
    .bind(Json(settings))
    .bind(key_id)
    .bind(bytes)
    .bind(actor)
    .execute(&mut *tx)
    .await?;
    if let Some((pnid, waba, info)) = number {
        whatsapp::save(&mut tx, id, pnid, waba, info).await?;
    }
    tx.commit().await?;
    Ok(())
}

pub async fn update(
    s: &NotifyState,
    slug: &str,
    id: Uuid,
    input: PutProvider,
) -> Result<MessageProvider> {
    let r = row(s, slug, id).await?;
    let k = kind(&r.kind);
    if input.kind.is_some_and(|x| x != k) {
        return Err(Error::invalid(
            "a provider's kind can't change; add another instead",
        ));
    }
    let changes_config = input.settings.is_some() || !input.secrets.is_empty();
    let (mut settings, mut secrets) = merge(
        k,
        input.settings.as_ref(),
        &r.settings.0,
        &input.secrets,
        &r.secrets(s)?,
    )?;
    if k == ProviderKind::WhatsappCloud && text(settings.get("verify_token")).is_empty() {
        // A verify token Meta already has stays unless another is given.
        if let Some(old) = r.settings.0.get("verify_token") {
            settings.insert("verify_token".into(), old.clone());
        }
    }
    check_values(k, &mut settings, &mut secrets)?;
    // A WhatsApp number whose ids or token change is checked with Meta again before it's saved.
    let number = if k == ProviderKind::WhatsappCloud && changes_config {
        let (pnid, waba) = (
            text(settings.get("phone_number_id")),
            text(settings.get("waba_id")),
        );
        whatsapp::ensure_free(s, &pnid, Some(id)).await?;
        let info = whatsapp::verify(s, &pnid, &waba, &text(secrets.get("access_token"))).await?;
        Some((pnid, waba, info))
    } else {
        None
    };
    let role = input.role.unwrap_or_else(|| role(&r.role));
    if role == ProviderRole::Backup && k.channel() == Channel::Push {
        return Err(Error::invalid("push providers are main or off"));
    }
    let name = match &input.name {
        Some(n) => check_name(n)?,
        None => r.name.clone(),
    };
    let (key_id, bytes) = seal(s, r.project_id, id, &secrets)?;
    let mut tx = s.db.begin().await?;
    make_room(&mut tx, r.project_id, id, k, role).await?;
    sqlx::query(
        "UPDATE notify.providers SET name = $2, role = $3, settings = $4, secret_key_id = $5,
                secret = $6, updated_at = now()
         WHERE id = $1",
    )
    .bind(id)
    .bind(&name)
    .bind(role_str(role))
    .bind(Json(&settings))
    .bind(key_id)
    .bind(bytes)
    .execute(&mut *tx)
    .await?;
    if let Some((pnid, waba, info)) = &number {
        whatsapp::save(&mut tx, id, pnid, waba, info).await?;
    }
    tx.commit().await?;
    if changes_config && let Some(p) = by_id(s, id).await? {
        drivers::forget(s, id);
        if number.is_some() {
            whatsapp::subscribe(s, &p).await;
        }
        note_check(s, &p).await?;
    }
    public(s, &row(s, slug, id).await?).await
}

/// One of the project's providers.
pub async fn get(s: &NotifyState, slug: &str, id: Uuid) -> Result<MessageProvider> {
    public(s, &row(s, slug, id).await?).await
}

/// Remove a provider. When it was a channel's main, its backup becomes the main.
pub async fn delete(s: &NotifyState, slug: &str, id: Uuid) -> Result<()> {
    let r = row(s, slug, id).await?;
    let mut tx = s.db.begin().await?;
    sqlx::query("DELETE FROM notify.providers WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    let channel = match kind(&r.kind).channel() {
        Channel::Email => "email",
        Channel::Sms => "sms",
        Channel::Push => "push",
        Channel::Whatsapp => "whatsapp",
    };
    if r.role == "main" && channel != "push" {
        sqlx::query(
            "UPDATE notify.providers SET role = 'main', updated_at = now()
             WHERE project_id = $1 AND channel = $2 AND role = 'backup'",
        )
        .bind(r.project_id)
        .bind(channel)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    drivers::forget(s, id);
    Ok(())
}

/// Send one message through this provider now, whatever its role, and log it.
pub async fn test(s: &NotifyState, slug: &str, id: Uuid, to: &str, actor: &str) -> Result<Message> {
    let r = row(s, slug, id).await?;
    let p = r.provider(s)?;
    let message = crate::messages::send_test(s, slug, &p, to, actor).await?;
    // A send that went through says more than a look did.
    let worked = message.status != floor::api::MessageStatus::Failed;
    sqlx::query("UPDATE notify.providers SET checked_at = now(), check_error = $2 WHERE id = $1")
        .bind(id)
        .bind((!worked).then(|| message.error.clone().unwrap_or_default()))
        .execute(&s.db)
        .await?;
    Ok(message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn m(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn merges_settings_and_keeps_secrets() {
        let (settings, secrets) = merge(
            ProviderKind::Resend,
            Some(&m(json!({"from_email": "hi@acme.com"}))),
            &Map::new(),
            &m(json!({"api_key": "re_123"})),
            &Map::new(),
        )
        .unwrap();
        assert_eq!(settings["from_email"], "hi@acme.com");
        assert_eq!(secrets["api_key"], "re_123");

        // A change that leaves the key out keeps it; an empty one removes it.
        let (_, kept) = merge(
            ProviderKind::Resend,
            Some(&m(json!({"from_email": "hey@acme.com"}))),
            &settings,
            &Map::new(),
            &secrets,
        )
        .unwrap();
        assert_eq!(kept["api_key"], "re_123");
        let err = merge(
            ProviderKind::Resend,
            None,
            &settings,
            &m(json!({"api_key": ""})),
            &secrets,
        )
        .unwrap_err();
        assert!(err.to_string().contains("api_key"), "{err}");

        // Unknown settings, and secrets sent as settings, are refused.
        assert!(
            merge(
                ProviderKind::Resend,
                Some(&m(json!({"api_key": "x", "from_email": "a@b.co"}))),
                &Map::new(),
                &Map::new(),
                &Map::new(),
            )
            .is_err()
        );
        let err = merge(
            ProviderKind::Smtp,
            Some(&m(
                json!({"host": "h", "port": 465, "security": "ssl", "from_email": "a@b.co"}),
            )),
            &Map::new(),
            &Map::new(),
            &Map::new(),
        )
        .unwrap_err();
        assert!(err.to_string().contains("tls, starttls, none"), "{err}");
    }

    #[test]
    fn checks_values() {
        let mut settings = m(json!({"account_sid": "AC1", "from": "+1 (415) 555-0100"}));
        check_values(ProviderKind::Twilio, &mut settings, &mut Map::new()).unwrap();
        assert_eq!(settings["from"], "+14155550100");
        let mut no_from = m(json!({"account_sid": "AC1"}));
        assert!(check_values(ProviderKind::Twilio, &mut no_from, &mut Map::new()).is_err());

        let mut fcm = m(json!({"service_account": json!({
            "project_id": "acme", "client_email": "push@acme.iam.gserviceaccount.com",
            "private_key": "-----BEGIN PRIVATE KEY-----"}).to_string()}));
        let mut settings = Map::new();
        check_values(ProviderKind::Fcm, &mut settings, &mut fcm).unwrap();
        assert_eq!(settings["project_id"], "acme");

        let mut hook = m(json!({"url": "https://sms.acme.com/send"}));
        let mut secrets = Map::new();
        check_values(ProviderKind::Webhook, &mut hook, &mut secrets).unwrap();
        assert!(text(secrets.get("signing_secret")).starts_with("whsec_"));
        let mut plain = m(json!({"url": "http://sms.acme.com/send"}));
        assert!(check_values(ProviderKind::Webhook, &mut plain, &mut Map::new()).is_err());
    }
}
