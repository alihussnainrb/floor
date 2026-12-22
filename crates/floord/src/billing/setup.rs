//! `floord paddle-setup`: makes what Floor needs in a Paddle account, sandbox or live, and
//! writes the settings for it. Everything is looked up first, so running it again changes
//! nothing that's right already. Products carry `custom_data.floor`, so renaming one in Paddle's
//! dashboard doesn't make a second.
//!
//! Two things have no API and stay to do by hand, in Paddle's dashboard: approving the console's
//! domain, and the default payment link.

use std::path::Path;

use anyhow::{Context, bail};
use serde_json::{Value, json};

use super::paddle::{Api, Failure};
use super::prices::Prices;

/// The webhook events Floor reads.
const EVENTS: [&str; 14] = [
    "subscription.created",
    "subscription.activated",
    "subscription.updated",
    "subscription.past_due",
    "subscription.paused",
    "subscription.resumed",
    "subscription.canceled",
    "transaction.billed",
    "transaction.paid",
    "transaction.completed",
    "transaction.past_due",
    "transaction.payment_failed",
    "transaction.updated",
    "transaction.canceled",
];

/// What `[billing.paddle]` needs besides the API key.
#[derive(Debug, PartialEq, Eq)]
pub struct Made {
    pub base_price_id: String,
    pub usage_product_id: String,
    pub client_token: String,
    pub webhook_secret: String,
}

pub async fn run(
    key: &str,
    url: &str,
    prices: &Prices,
    tax_category: &str,
    env_file: Option<&Path>,
) -> anyhow::Result<()> {
    // Keys say which environment they're for (since May 2025; older ones have to be replaced).
    let environment = if key.starts_with("pdl_sdbx_") {
        "sandbox"
    } else if key.starts_with("pdl_live_") {
        "production"
    } else {
        bail!("PADDLE_API_KEY starts with pdl_sdbx_ (sandbox) or pdl_live_ (production)");
    };
    println!("Paddle, {environment}:");
    let api = Api::new(environment == "sandbox", key);
    let made = set_up(&api, url, prices, tax_category).await?;
    let lines = [
        ("ENVIRONMENT", environment),
        ("API_KEY", key),
        ("CLIENT_TOKEN", &made.client_token),
        ("WEBHOOK_SECRET", &made.webhook_secret),
        ("BASE_PRICE_ID", &made.base_price_id),
        ("USAGE_PRODUCT_ID", &made.usage_product_id),
    ];
    match env_file {
        Some(path) => {
            write_env(path, &lines)?;
            println!(
                "\nWrote the settings to {}. Restart floord to use them.",
                path.display()
            );
        }
        None => {
            println!(
                "\nPut these in floord's environment (/etc/floor/floord.env), then restart it:\n"
            );
            for (name, value) in lines {
                let value = if name == "API_KEY" {
                    "<the key in PADDLE_API_KEY>"
                } else {
                    value
                };
                println!("{PREFIX}{name}={value}");
            }
        }
    }
    let (vendors, approval) = if environment == "sandbox" {
        ("https://sandbox-vendors.paddle.com", "")
    } else {
        (
            "https://vendors.paddle.com",
            "\n  - Checkout > Website approval: add this domain, and wait for Paddle to approve it.",
        )
    };
    println!(
        "\nTo do by hand in {vendors}:{approval}\n  - Checkout > Checkout settings > Default payment link: {}/billing\n    (only if it has none: when another product in this account set it, leave it)",
        url.trim_end_matches('/')
    );
    Ok(())
}

pub async fn set_up(
    api: &Api,
    url: &str,
    prices: &Prices,
    tax_category: &str,
) -> anyhow::Result<Made> {
    let destination = format!("{}/v1/billing/paddle", url.trim_end_matches('/'));
    if !destination.starts_with("https://") {
        bail!("Paddle only sends webhooks to https URLs, not {destination}: pass --url");
    }
    let paid = product(
        api,
        "paid",
        "Floor Paid",
        "The base of Floor's Paid plan. Usage past its allowances is charged on top.",
        tax_category,
    )
    .await?;
    let base_price_id = base_price(api, &paid, prices).await?;
    let usage_product_id = product(
        api,
        "usage",
        "Floor usage",
        "Usage past the Paid plan's allowances, charged once a period.",
        tax_category,
    )
    .await?;
    let client_token = client_token(api).await?;
    let webhook_secret = webhook(api, &destination).await?;
    look(api).await?;
    Ok(Made {
        base_price_id,
        usage_product_id,
        client_token,
        webhook_secret,
    })
}

/// Every entity of a list, page by page.
async fn all(api: &Api, path: &str) -> anyhow::Result<Vec<Value>> {
    let mut out = Vec::new();
    let mut next = path.to_owned();
    loop {
        let v = api.get(&next).await.map_err(|e| explain(path, e))?;
        out.extend(v["data"].as_array().into_iter().flatten().cloned());
        let page = &v["meta"]["pagination"];
        if page["has_more"] != true {
            return Ok(out);
        }
        // A full URL of the same list; only its query is taken, so the key goes nowhere else.
        let Some((_, query)) = page["next"].as_str().and_then(|n| n.split_once('?')) else {
            return Ok(out);
        };
        let list = path.split('?').next().unwrap_or(path);
        next = format!("{list}?{query}");
    }
}

fn explain(what: &str, e: Failure) -> anyhow::Error {
    let hint = match &e {
        Failure::Refused { code, .. } if code == "forbidden" => {
            " (the API key needs more permissions: docs/billing.md lists them)"
        }
        Failure::Refused {
            status: 401 | 403, ..
        } => " (check PADDLE_API_KEY: the whole key, not expired or revoked)",
        Failure::Refused { code, .. } if code.contains("tax_category") => {
            " (enable the tax category in Paddle, or pass another with --tax-category)"
        }
        _ => "",
    };
    anyhow::anyhow!("{what}: {e}{hint}")
}

fn text(v: &Value, field: &str) -> anyhow::Result<String> {
    v[field]
        .as_str()
        .map(str::to_owned)
        .with_context(|| format!("Paddle sent no {field}"))
}

async fn product(
    api: &Api,
    role: &str,
    name: &str,
    description: &str,
    tax_category: &str,
) -> anyhow::Result<String> {
    let found = all(api, "/products?status=active&per_page=200")
        .await?
        .into_iter()
        .find(|p| p["custom_data"]["floor"] == role);
    if let Some(p) = found {
        let id = text(&p, "id")?;
        println!("  {name}: {id} (there already)");
        return Ok(id);
    }
    let v = api
        .post(
            "/products",
            json!({
                "name": name,
                "description": description,
                "tax_category": tax_category,
                "custom_data": { "floor": role },
            }),
        )
        .await
        .map_err(|e| explain(name, e))?;
    let id = text(&v["data"], "id")?;
    println!("  {name}: {id} (made)");
    Ok(id)
}

/// The monthly base. A price that changed in the prices file gets a new one in Paddle: teams
/// keep the price they subscribed at until they're moved.
async fn base_price(api: &Api, product: &str, prices: &Prices) -> anyhow::Result<String> {
    let amount = prices.base_cents().to_string();
    let found = all(
        api,
        &format!("/prices?product_id={product}&status=active&recurring=true&per_page=200"),
    )
    .await?
    .into_iter()
    .find(|p| {
        p["unit_price"]["amount"] == amount.as_str()
            && p["unit_price"]["currency_code"] == prices.currency.as_str()
            && p["billing_cycle"]["interval"] == "month"
            && p["billing_cycle"]["frequency"] == 1
            && p["trial_period"].is_null()
    });
    let label = format!("{} a month", super::dollars(prices.base_cents()));
    if let Some(p) = found {
        let id = text(&p, "id")?;
        println!("  {label}: {id} (there already)");
        return Ok(id);
    }
    let v = api
        .post(
            "/prices",
            json!({
                "product_id": product,
                "name": "Monthly",
                "description": format!("Floor Paid base, {label}"),
                "unit_price": { "amount": amount, "currency_code": prices.currency },
                "billing_cycle": { "interval": "month", "frequency": 1 },
                "quantity": { "minimum": 1, "maximum": 1 },
            }),
        )
        .await
        .map_err(|e| explain(&label, e))?;
    let id = text(&v["data"], "id")?;
    println!("  {label}: {id} (made)");
    Ok(id)
}

const TOKEN_NAME: &str = "Floor console";

async fn client_token(api: &Api) -> anyhow::Result<String> {
    let found = all(api, "/client-tokens?status=active&per_page=200")
        .await?
        .into_iter()
        .find(|t| t["name"] == TOKEN_NAME);
    let (t, how) = match found {
        Some(t) => (t, "there already"),
        None => {
            let v = api
                .post(
                    "/client-tokens",
                    json!({
                        "name": TOKEN_NAME,
                        "description": "Opens checkout on the Billing page of Floor's console.",
                    }),
                )
                .await
                .map_err(|e| explain("client token", e))?;
            (v["data"].clone(), "made")
        }
    };
    println!("  Client token: {} ({how})", text(&t, "id")?);
    text(&t, "token")
}

async fn webhook(api: &Api, destination: &str) -> anyhow::Result<String> {
    let found = all(api, "/notification-settings?per_page=200")
        .await?
        .into_iter()
        .find(|n| n["type"] == "url" && n["destination"] == destination);
    let (n, how) = match found {
        Some(n) => {
            let has: Vec<&str> = n["subscribed_events"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|e| e["name"].as_str())
                .collect();
            if n["active"] == true && EVENTS.iter().all(|e| has.contains(e)) {
                (n, "there already")
            } else {
                // Keeps what else someone subscribed it to.
                let mut events = has;
                events.extend(
                    EVENTS
                        .iter()
                        .filter(|e| !events.contains(e))
                        .copied()
                        .collect::<Vec<_>>(),
                );
                let v = api
                    .patch(
                        &format!("/notification-settings/{}", text(&n, "id")?),
                        json!({ "active": true, "subscribed_events": events }),
                    )
                    .await
                    .map_err(|e| explain("webhook", e))?;
                (v["data"].clone(), "updated")
            }
        }
        None => {
            let v = api
                .post(
                    "/notification-settings",
                    json!({
                        "description": "Floor billing",
                        "type": "url",
                        "destination": destination,
                        "api_version": 1,
                        "subscribed_events": EVENTS,
                    }),
                )
                .await
                .map_err(|e| explain("webhook", e))?;
            (v["data"].clone(), "made")
        }
    };
    println!("  Webhook to {destination}: {} ({how})", text(&n, "id")?);
    text(&n, "endpoint_secret_key")
}

/// How Paddle's form looks inside the Billing page: the console's own fields and buttons
/// (console/src/index.css), in both themes. Paddle takes only solid colours, so the console's
/// see-through ones are written as they come out on a card. Its fonts are a fixed list without
/// Inter; Helvetica is the closest.
fn style() -> Value {
    let mode = |c: [&str; 14]| {
        let [
            primary,
            primary_hover,
            second,
            second_hover,
            second_text,
            focus,
            focus_ring,
            field,
            line,
            text,
            faint,
            link,
            link_hover,
            note,
        ] = c;
        json!({
            "buttons": {
                "payment_method": { "border_color": focus },
                "primary": {
                    "background_color": primary, "background_color_hover": primary_hover,
                    "border_color": primary, "border_color_hover": primary_hover,
                    "color": "#FFFFFF", "color_hover": "#FFFFFF",
                },
                "secondary": {
                    "background_color": second, "background_color_hover": second_hover,
                    "border_color": line, "border_color_hover": line,
                    "color": second_text, "color_hover": second_text,
                },
            },
            "globals": {
                "focus_border_color_active": focus,
                "focus_box_shadow_color_active": focus_ring,
            },
            "inputs": {
                "background_color": field, "border_color": line,
                "checkbox": { "background_color": field },
                "color": text, "text": { "placeholder_color": faint },
            },
            "labels": { "color": text },
            "links": { "color": link, "color_hover": link_hover },
            "notifications": { "container": { "background_color": note, "border_color": line } },
        })
    };
    json!({
        "shared": {
            "buttons": {
                "focus_enabled": true,
                "primary": {
                    "border_radius": "20px", "border_width": "0",
                    "font_size": "14px", "height": "40px",
                },
                "secondary": {
                    "border_radius": "18px", "border_width": "1px",
                    "font_size": "14px", "height": "36px",
                },
                "width": "100%",
            },
            "globals": {
                "font_family": "Helvetica Neue, HelveticaNeue, Helvetica, Arial, sans-serif",
                "use_container_padding": false,
            },
            "inputs": {
                "border_radius": "8px", "border_width": "1px", "box_shadow": false,
                "checkbox": { "border_radius": "4px" },
                "font_size": "14px", "height": "38px",
            },
            "labels": {
                "font_size": "13px", "font_weight": "normal",
                "position": "top-left", "visible": true,
            },
            "links": { "font_size": "13px" },
            "notifications": {
                "container": { "border_radius": "8px" }, "text": { "font_size": "13px" },
            },
        },
        "modes": {
            "dark": mode([
                "#2B6A3F", "#337A4A", "#1A1B1C", "#212223", "#E3E4E6", "#4F9E6A", "#1D2E24",
                "#17181A", "#28292A", "#F7F8F8", "#7A7F87", "#86C79B", "#6FB487", "#17181A",
            ]),
            "light": mode([
                "#2B6A3F", "#235A34", "#FFFFFF", "#ECECF0", "#2A2C31", "#2B6A3F", "#D5E1D9",
                "#FFFFFF", "#DCDDE2", "#16171A", "#6B6F76", "#245C36", "#2B6A3F", "#F7F7F9",
            ]),
        },
    })
}

/// Whether everything in `want` is in `has` already. Paddle may send colours in either case.
fn holds(has: &Value, want: &Value) -> bool {
    match (has, want) {
        (Value::Object(h), Value::Object(w)) => w
            .iter()
            .all(|(k, v)| h.get(k).is_some_and(|has| holds(has, v))),
        (Value::String(h), Value::String(w)) => h.eq_ignore_ascii_case(w),
        _ => has == want,
    }
}

/// Gives Paddle's inline checkout Floor's look. It's one look for the whole account, so an
/// account that sells something else too keeps its own. Billing works without it: a key that
/// can't set it isn't an error.
async fn look(api: &Api) -> anyhow::Result<()> {
    let what = "Checkout's look";
    let others = all(api, "/products?status=active&per_page=200")
        .await?
        .iter()
        .any(|p| p["custom_data"]["floor"].is_null());
    if others {
        println!("  {what}: left as it is, this account sells other products too");
        return Ok(());
    }
    let done = async {
        let has = api.get("/checkout-styles").await?;
        if holds(&has["data"], &style()) {
            return Ok("there already");
        }
        api.patch("/checkout-styles", style()).await?;
        Ok("set")
    };
    match done.await {
        Ok(how) => println!("  {what}: Floor's ({how})"),
        Err(Failure::Refused { code, .. }) if code == "forbidden" => println!(
            "  {what}: not checked, the API key can't read and write checkout settings (docs/billing.md)"
        ),
        Err(e) => return Err(explain(what, e)),
    }
    Ok(())
}

const PREFIX: &str = "FLOORD_BILLING__PADDLE__";

/// Puts the settings in an env file in place of the ones there, leaving the rest as it is.
fn write_env(path: &Path, lines: &[(&str, &str)]) -> anyhow::Result<()> {
    let old = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
    };
    let text = merge_env(&old, lines);
    // Written next to it and renamed over it: floord.env also holds the master key, and a write
    // cut short would lose it. Same mode and owner as the file it replaces, else private.
    let next = path.with_extension("env.new");
    let write = || -> std::io::Result<()> {
        use std::io::Write;
        let mut open = std::fs::OpenOptions::new();
        open.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut open, 0o600);
        let mut f = open.open(&next)?;
        #[cfg(unix)]
        if let Ok(m) = std::fs::metadata(path) {
            use std::os::unix::fs::MetadataExt;
            f.set_permissions(m.permissions())?;
            std::os::unix::fs::fchown(&f, Some(m.uid()), Some(m.gid()))?;
        }
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        std::fs::rename(&next, path)
    };
    write().with_context(|| format!("writing {}", path.display()))
}

fn merge_env(old: &str, lines: &[(&str, &str)]) -> String {
    let mut out: String = old
        .lines()
        .filter(|l| !l.trim_start().starts_with(PREFIX))
        .flat_map(|l| [l, "\n"])
        .collect();
    for (name, value) in lines {
        out.push_str(&format!("{PREFIX}{name}={value}\n"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_settings_are_replaced_and_the_rest_stays() {
        let old = "# secrets\nFLOORD_SECURITY__MASTER_KEY=abc=\nFLOORD_BILLING__PADDLE__API_KEY=old\nLAST=1";
        assert_eq!(
            merge_env(old, &[("API_KEY", "new"), ("ENVIRONMENT", "sandbox")]),
            "# secrets\nFLOORD_SECURITY__MASTER_KEY=abc=\nLAST=1\nFLOORD_BILLING__PADDLE__API_KEY=new\nFLOORD_BILLING__PADDLE__ENVIRONMENT=sandbox\n"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_new_env_file_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let path = std::env::temp_dir().join(format!("floor-env-{}.env", uuid::Uuid::now_v7()));
        write_env(&path, &[("API_KEY", "k")]).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(mode & 0o777, 0o600);
    }
}
