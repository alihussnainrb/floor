//! `floor providers whatsapp`: a WhatsApp number's state at Meta, its webhook, and a check with
//! Meta now. The number itself is a provider on Meta's Cloud API: add it with
//! `floor providers add <project> whatsapp_cloud --set phone_number_id=… --set waba_id=…
//! --secret access_token --secret app_secret`.

use clap::Subcommand;
use floor::api::WhatsappNumber;

use crate::client::Client;
use crate::print_json;

#[derive(Subcommand)]
pub enum WhatsappCmd {
    /// The number as Meta describes it, its webhook URL and verify token, and the week's sends.
    Show { project: String, id: String },
    /// Ask Meta about the number now (and subscribe the app to its business account again).
    Check { project: String, id: String },
}

pub(crate) fn word<T: serde::Serialize>(v: &T) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
        .replace('_', " ")
}

fn show(n: &WhatsappNumber) {
    println!(
        "{} · {}{}",
        n.display_phone_number
            .as_deref()
            .unwrap_or("number not read yet"),
        word(&n.status),
        n.verified_name
            .as_deref()
            .map(|v| format!(" · {v}"))
            .unwrap_or_default()
    );
    println!(
        "  phone number id {}, business account {}",
        n.phone_number_id, n.waba_id
    );
    if let Some(q) = &n.quality_rating {
        println!("  quality {q}");
    }
    println!("  webhook URL   {}", n.webhook_url);
    println!("  verify token  {}", n.verify_token);
    println!(
        "  webhook {}, app {}",
        if n.webhook_verified_at.is_some() {
            "verified by Meta"
        } else {
            "not verified by Meta yet"
        },
        if n.subscribed_at.is_some() {
            "subscribed to the business account"
        } else {
            "not subscribed yet"
        }
    );
    println!(
        "  7 days: {} sent, {} delivered, {} replies, {} failed",
        n.sent_7d, n.delivered_7d, n.replies_7d, n.failed_7d
    );
    if let Some(e) = &n.last_error {
        println!("  last error: {e}");
    }
}

pub async fn whatsapp(client: &Client, cmd: WhatsappCmd, json: bool) -> anyhow::Result<()> {
    let path = |p: &str, id: &str| format!("/v1/projects/{p}/messaging/providers/{id}/whatsapp");
    let n: WhatsappNumber = match cmd {
        WhatsappCmd::Show { project, id } => client.get(&path(&project, &id)).await?,
        WhatsappCmd::Check { project, id } => {
            client
                .post_empty(&format!("{}/check", path(&project, &id)))
                .await?
        }
    };
    if json {
        return print_json(&n);
    }
    show(&n);
    Ok(())
}
