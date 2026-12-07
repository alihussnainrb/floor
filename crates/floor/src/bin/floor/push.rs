//! `floor push`: the push tokens (Expo, Firebase, Apple) a project's app registered, per person.

use clap::Subcommand;
use floor::api::{PushKind, PushToken, RegisterPushToken};
use reqwest::Method;
use time::format_description::well_known::Rfc3339;

use crate::client::Client;
use crate::{print_json, print_table};

#[derive(Subcommand)]
pub enum PushCmd {
    /// A project's registered devices (or one person's).
    Tokens {
        project: String,
        #[arg(long)]
        user: Option<String>,
    },
    /// Register a device by hand (products do this from their backend).
    Register {
        project: String,
        /// The device's push token: `ExponentPushToken[…]`, a Firebase registration token or
        /// an APNs device token. (Named push_token: `token` would clash with the CLI's own
        /// --token for signing in.)
        #[arg(value_name = "PUSH_TOKEN")]
        push_token: String,
        /// expo, fcm or apns; guessed from the token when left out.
        #[arg(long)]
        kind: Option<String>,
        #[arg(long)]
        user: String,
        /// `ios`, `android` or `web`.
        #[arg(long)]
        platform: Option<String>,
        #[arg(long, default_value = "")]
        device: String,
    },
    /// Forget a device.
    Unregister {
        project: String,
        #[arg(value_name = "PUSH_TOKEN")]
        push_token: String,
    },
}

pub async fn push(client: &Client, cmd: PushCmd, json: bool) -> anyhow::Result<()> {
    match cmd {
        PushCmd::Tokens { project, user } => {
            let mut path = format!("/v1/projects/{project}/push/tokens");
            if let Some(u) = &user {
                path.push_str(&format!("?user={u}"));
            }
            let list: Vec<PushToken> = client.get(&path).await?;
            if json {
                return print_json(&list);
            }
            let rows: Vec<[String; 6]> = list
                .iter()
                .map(|t| {
                    [
                        t.user.clone(),
                        serde_json::to_value(t.kind)
                            .ok()
                            .and_then(|v| v.as_str().map(str::to_owned))
                            .unwrap_or_default(),
                        t.token.clone(),
                        format!(
                            "{}{}",
                            t.device,
                            t.platform
                                .as_ref()
                                .map(|p| format!(" ({p})"))
                                .unwrap_or_default()
                        ),
                        t.last_seen_at.format(&Rfc3339).unwrap_or_default(),
                        match &t.disabled_reason {
                            Some(r) => format!("off · {r}"),
                            None => "active".into(),
                        },
                    ]
                })
                .collect();
            print_table(
                ["USER", "KIND", "TOKEN", "DEVICE", "LAST SEEN", "STATE"],
                &rows,
            );
        }
        PushCmd::Register {
            project,
            push_token: token,
            kind,
            user,
            platform,
            device,
        } => {
            let kind = kind
                .map(|k| {
                    serde_json::from_value::<PushKind>(serde_json::Value::String(k.clone()))
                        .map_err(|_| anyhow::anyhow!("--kind is expo, fcm or apns, not {k:?}"))
                })
                .transpose()?;
            let t: PushToken = client
                .call(
                    Method::PUT,
                    &format!("/v1/projects/{project}/push/tokens"),
                    &RegisterPushToken {
                        token,
                        kind,
                        user,
                        platform,
                        device,
                    },
                )
                .await?;
            if json {
                return print_json(&t);
            }
            println!("Registered {} for user {}", t.token, t.user);
        }
        PushCmd::Unregister {
            project,
            push_token: token,
        } => {
            client
                .no_content::<()>(
                    Method::DELETE,
                    &format!("/v1/projects/{project}/push/tokens/{token}"),
                    None,
                )
                .await?;
            println!("Removed {token}");
        }
    }
    Ok(())
}
