//! Checking webhooks from Floor: `Floor-Signature: t=<unix seconds>,v1=<hex HMAC-SHA256>` over
//! `"<t>.<raw body>"`, keyed with the endpoint's secret (`whsec_…`).

use hmac::{Hmac, KeyInit, Mac};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use sha2::Sha256;
use subtle::ConstantTimeEq;

/// What Floor posts to a product's endpoint.
#[derive(Debug, Clone, Deserialize)]
pub struct WebhookEvent<D = serde_json::Value> {
    pub id: String,
    /// e.g. `device.offline`, `message.received`.
    #[serde(rename = "type")]
    pub kind: String,
    pub project: String,
    pub created_at: String,
    pub data: D,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum WebhookError {
    #[error("no Floor-Signature header")]
    Missing,
    #[error("the signature has no timestamp")]
    NoTimestamp,
    #[error("the signature is too old (or the clocks disagree): refusing a possible replay")]
    Stale,
    #[error("the signature doesn't match: wrong secret, or the body was changed")]
    Mismatch,
    #[error("the body isn't the JSON expected: {0}")]
    Body(String),
}

/// `Floor-Signature`'s value for `body` at time `t`.
pub fn sign(secret: &str, t: i64, body: &[u8]) -> String {
    format!("t={t},v1={}", hex::encode(mac(secret, t, body)))
}

fn mac(secret: &str, t: i64, body: &[u8]) -> Vec<u8> {
    let mut m = <Hmac<Sha256> as KeyInit>::new_from_slice(secret.as_bytes())
        .expect("HMAC takes any key length");
    m.update(format!("{t}.").as_bytes());
    m.update(body);
    m.finalize().into_bytes().to_vec()
}

/// Check the signature over the raw body (as received, before parsing) and parse the event.
/// `now` is unix seconds; signatures more than `tolerance_secs` (300 is usual) away are
/// refused.
pub fn verify<D: DeserializeOwned>(
    secret: &str,
    header: Option<&str>,
    body: &[u8],
    now: i64,
    tolerance_secs: i64,
) -> Result<WebhookEvent<D>, WebhookError> {
    let header = header.ok_or(WebhookError::Missing)?;
    let mut t = None;
    let mut sigs = Vec::new();
    for part in header.split(',') {
        match part.trim().split_once('=') {
            Some(("t", v)) => t = v.parse::<i64>().ok(),
            // Floor sends one; any that matches is accepted.
            Some(("v1", v)) => sigs.push(v.to_owned()),
            _ => {}
        }
    }
    let t = t.ok_or(WebhookError::NoTimestamp)?;
    if now.abs_diff(t) > tolerance_secs.unsigned_abs() {
        return Err(WebhookError::Stale);
    }
    let expected = mac(secret, t, body);
    let ok = sigs.iter().any(|s| {
        hex::decode(s)
            .map(|given| given.len() == expected.len() && bool::from(given.ct_eq(&expected)))
            .unwrap_or(false)
    });
    if !ok {
        return Err(WebhookError::Mismatch);
    }
    serde_json::from_slice(body).map_err(|e| WebhookError::Body(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signs_like_floord() {
        // The same vector as floor-webhooks' own test.
        assert_eq!(
            sign("key", 1_700_000_000, b"{}"),
            "t=1700000000,v1=9d713ed406bb7076d4123f0dc2c39d2df5c654ed4b0cd56b52c8b4c940bd63ae"
        );
    }

    #[test]
    fn verifies_and_refuses() {
        let body = br#"{"id":"e1","type":"device.offline","project":"sl","created_at":"x","data":{"device":"SL-GW-1"}}"#;
        let now = 1_800_000_000;
        let h = sign("whsec_t", now, body);
        let ev: WebhookEvent = verify("whsec_t", Some(&h), body, now, 300).unwrap();
        assert_eq!(ev.kind, "device.offline");
        assert_eq!(ev.data["device"], "SL-GW-1");
        // Any matching signature in the header is enough.
        let rotated = format!("{h},v1=00");
        assert!(verify::<serde_json::Value>("whsec_t", Some(&rotated), body, now, 300).is_ok());
        assert_eq!(
            verify::<serde_json::Value>("whsec_x", Some(&h), body, now, 300).unwrap_err(),
            WebhookError::Mismatch
        );
        assert_eq!(
            verify::<serde_json::Value>("whsec_t", Some(&h), body, now + 301, 300).unwrap_err(),
            WebhookError::Stale
        );
        assert_eq!(
            verify::<serde_json::Value>("whsec_t", None, body, now, 300).unwrap_err(),
            WebhookError::Missing
        );
    }
}
