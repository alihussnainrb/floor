//! The messages auth sends: a sign-in code or link, a confirm link, a reset link, an invite, an
//! invitation to an organization, a code that proves an organization's email domain.
//!
//! Each goes through Floor's messages in the project's name. A project that has a template
//! named `auth_<kind>` (`auth_email_code`, `auth_confirm`, `auth_reset`, `auth_invite`,
//! `auth_org_invite`, `auth_domain_code`, and `auth_phone_code` by SMS) gets it, filled with
//! `code`, `link`, `name`, `product` and `org`; otherwise Floor's own wording is sent.

use std::sync::{Arc, Mutex};

use floor::api::{Channel, SendMessage};
use floor_core::{Error, Result};
use serde_json::{Map, Value, json};

use crate::{AuthState, Project};

/// What was "sent" in tests.
pub type Outbox = Arc<Mutex<Vec<Sent>>>;

#[derive(Debug, Clone)]
pub struct Sent {
    pub kind: Kind,
    pub channel: Channel,
    pub to: String,
    pub code: Option<String>,
    pub link: Option<String>,
}

#[derive(Clone)]
pub(crate) enum Sender {
    Notify(Box<floor_notify::NotifyState>),
    /// No messages module (development without one): logged.
    Log,
    Memory(Outbox),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    EmailCode,
    PhoneCode,
    Confirm,
    Reset,
    Invite,
    /// An invitation to an organization (`org` names it).
    OrgInvite,
    /// A code that proves an organization's email domain.
    DomainCode,
}

impl Kind {
    fn template(self) -> &'static str {
        match self {
            Self::EmailCode => "auth_email_code",
            Self::PhoneCode => "auth_phone_code",
            Self::Confirm => "auth_confirm",
            Self::Reset => "auth_reset",
            Self::Invite => "auth_invite",
            Self::OrgInvite => "auth_org_invite",
            Self::DomainCode => "auth_domain_code",
        }
    }
}

/// Floor's own wording: (subject, text).
fn default_text(
    kind: Kind,
    product: &str,
    name: &str,
    org: &str,
    code: Option<&str>,
    link: Option<&str>,
) -> (String, String) {
    let hello = if name.is_empty() {
        "Hello,".to_owned()
    } else {
        format!("Hello {name},")
    };
    let code = code.unwrap_or_default();
    let link = link.unwrap_or_default();
    match kind {
        Kind::EmailCode if !code.is_empty() && !link.is_empty() => (
            format!("Your sign-in code: {code}"),
            format!(
                "{hello}\n\nYour code for {product} is {code}. It works for 10 minutes.\n\nOr sign in with this link:\n{link}\n\nIf you didn't ask for it, you can ignore this email."
            ),
        ),
        Kind::EmailCode if !link.is_empty() => (
            format!("Sign in to {product}"),
            format!(
                "{hello}\n\nSign in to {product} with this link. It works for 10 minutes.\n{link}\n\nIf you didn't ask for it, you can ignore this email."
            ),
        ),
        Kind::EmailCode => (
            format!("Your sign-in code: {code}"),
            format!(
                "{hello}\n\nYour code for {product} is {code}. It works for 10 minutes.\n\nIf you didn't ask for it, you can ignore this email."
            ),
        ),
        Kind::PhoneCode => (
            String::new(),
            format!(
                "{code} is your {product} code. It works for 10 minutes. Don't share it with anyone."
            ),
        ),
        Kind::Confirm => (
            format!("Confirm your email for {product}"),
            format!(
                "{hello}\n\nConfirm your email to finish making your {product} account:\n{link}\n\nIf you didn't make one, you can ignore this email."
            ),
        ),
        Kind::Reset => (
            format!("Reset your {product} password"),
            format!(
                "{hello}\n\nSet a new password for {product} here. The link works for an hour.\n{link}\n\nIf you didn't ask for it, you can ignore this email; your password stays as it is."
            ),
        ),
        Kind::Invite => (
            format!("You're invited to {product}"),
            format!("{hello}\n\nYou've been invited to {product}. Start here:\n{link}"),
        ),
        Kind::OrgInvite if link.is_empty() => (
            format!("You're invited to join {org} on {product}"),
            format!(
                "{hello}\n\nYou've been invited to join {org} on {product}. Sign in to {product} to accept."
            ),
        ),
        Kind::OrgInvite => (
            format!("You're invited to join {org} on {product}"),
            format!(
                "{hello}\n\nYou've been invited to join {org} on {product}. Accept here:\n{link}\n\nIf you weren't expecting it, you can ignore this email."
            ),
        ),
        Kind::DomainCode => (
            format!("Your code to verify {org}'s domain: {code}"),
            format!(
                "{hello}\n\nYour code to verify this email domain for {org} on {product} is {code}. It works for 10 minutes.\n\nIf you didn't ask for it, you can ignore this email."
            ),
        ),
    }
}

pub(crate) struct Message<'a> {
    pub kind: Kind,
    pub channel: Channel,
    pub to: &'a str,
    pub name: &'a str,
    pub code: Option<&'a str>,
    pub link: Option<&'a str>,
    /// The organization's name, for invitations to one and domain codes.
    pub org: Option<&'a str>,
}

pub(crate) async fn send(s: &AuthState, project: &Project, m: Message<'_>) -> Result<()> {
    match &s.send {
        Sender::Memory(outbox) => {
            outbox.lock().expect("outbox lock").push(Sent {
                kind: m.kind,
                channel: m.channel,
                to: m.to.to_owned(),
                code: m.code.map(str::to_owned),
                link: m.link.map(str::to_owned),
            });
            Ok(())
        }
        Sender::Log => {
            tracing::info!(project = %project.slug, to = %m.to, kind = ?m.kind,
                "no messages module: an auth message was not sent");
            Ok(())
        }
        Sender::Notify(notify) => {
            let template = m.kind.template();
            let channel_name = match m.channel {
                Channel::Email => "email",
                Channel::Sms => "sms",
                Channel::Push | Channel::Whatsapp => {
                    return Err(Error::invalid(
                        "sign-in messages go by email or SMS, not push or WhatsApp",
                    ));
                }
            };
            let has_template: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM notify.templates WHERE project_id = $1 AND name = $2 AND channel = $3)",
            )
            .bind(project.id)
            .bind(template)
            .bind(channel_name)
            .fetch_one(&s.db)
            .await?;
            let mut vars = Map::new();
            vars.insert("product".into(), json!(project.name));
            vars.insert("name".into(), json!(m.name));
            vars.insert("code".into(), m.code.map_or(Value::Null, |c| json!(c)));
            vars.insert("link".into(), m.link.map_or(Value::Null, |l| json!(l)));
            vars.insert("org".into(), m.org.map_or(Value::Null, |o| json!(o)));
            let input = if has_template {
                SendMessage {
                    channel: Some(m.channel),
                    to: m.to.to_owned(),
                    template: Some(template.to_owned()),
                    vars,
                    ..SendMessage::default()
                }
            } else {
                let (subject, text) = default_text(
                    m.kind,
                    &project.name,
                    m.name,
                    m.org.unwrap_or_default(),
                    m.code,
                    m.link,
                );
                SendMessage {
                    channel: Some(m.channel),
                    to: m.to.to_owned(),
                    subject: (!subject.is_empty()).then_some(subject),
                    text: Some(text),
                    ..SendMessage::default()
                }
            };
            floor_notify::messages::send(notify, &project.slug, input, "auth")
                .await
                .map(|_| ())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floors_wording_names_the_product_and_the_code() {
        let (subject, text) = default_text(
            Kind::EmailCode,
            "Smart Access Control",
            "Imran",
            "",
            Some("482913"),
            None,
        );
        assert_eq!(subject, "Your sign-in code: 482913");
        assert!(text.contains("Smart Access Control is 482913"));
        let (_, text) = default_text(
            Kind::Reset,
            "SAC",
            "",
            "",
            None,
            Some("https://sac.test/reset#token=x"),
        );
        assert!(text.starts_with("Hello,"));
        assert!(text.contains("https://sac.test/reset#token=x"));
        let (subject, text) = default_text(
            Kind::OrgInvite,
            "SAC",
            "",
            "Gulberg Residency",
            None,
            Some("https://sac.test/join#type=org_invite&token=x"),
        );
        assert_eq!(subject, "You're invited to join Gulberg Residency on SAC");
        assert!(text.contains("Accept here:"));
    }
}
