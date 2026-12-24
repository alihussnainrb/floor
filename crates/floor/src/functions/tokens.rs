//! Callers' tokens, checked here: Floor signs them with ES256, and the instance starts with the
//! public keys. No call to Floor per request; the keys are read again when a token names one that
//! isn't known (they were rotated), and every ten minutes (one was withdrawn).

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use p256::ecdsa::signature::Verifier as _;
use p256::ecdsa::{Signature, VerifyingKey};
use serde_json::Value;

use crate::link::User;

/// For clocks that disagree a little.
const LEEWAY: i64 = 30;
/// Anyone can send a token that names a key nobody has, so those make it read again at most this
/// often.
const REREAD_EVERY: Duration = Duration::from_secs(10);
const REFRESH_EVERY: Duration = Duration::from_secs(600);

type Keys = HashMap<String, VerifyingKey>;

pub(super) struct Tokens {
    project: String,
    issuer: String,
    keys: Mutex<Known>,
}

struct Known {
    keys: Keys,
    /// When Floor last gave them, and when it was last asked.
    read: Instant,
    asked: Option<Instant>,
}

/// A token's parts, not checked yet.
pub(super) struct Token<'a> {
    signed: &'a str,
    signature: Signature,
    claims: Value,
    pub kid: String,
}

/// A JWKS document's P-256 keys, by `kid`.
fn keys(jwks: &Value) -> Keys {
    let coordinate = |k: &Value, name: &str| -> Option<Vec<u8>> {
        let c = URL_SAFE_NO_PAD.decode(k[name].as_str()?).ok()?;
        (c.len() == 32).then_some(c)
    };
    let list = jwks["keys"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    list.iter()
        .filter(|k| k["kty"] == "EC" && k["crv"] == "P-256")
        .filter_map(|k| {
            let point = [vec![4], coordinate(k, "x")?, coordinate(k, "y")?].concat();
            let key = VerifyingKey::from_sec1_bytes(&point).ok()?;
            Some((k["kid"].as_str()?.to_owned(), key))
        })
        .collect()
}

impl<'a> Token<'a> {
    pub fn parse(token: &'a str) -> Result<Self, &'static str> {
        let (signed, signature) = token.rsplit_once('.').ok_or("not a JWT")?;
        let (header, claims) = signed.split_once('.').ok_or("not a JWT")?;
        let part = |s: &str| URL_SAFE_NO_PAD.decode(s).map_err(|_| "not a JWT");
        let json = |b: Vec<u8>| serde_json::from_slice::<Value>(&b).map_err(|_| "not a JWT");
        let header = json(part(header)?)?;
        if header["alg"] != "ES256" {
            return Err("not a Floor token (ES256)");
        }
        Ok(Self {
            signed,
            signature: Signature::from_slice(&part(signature)?).map_err(|_| "bad signature")?,
            claims: json(part(claims)?)?,
            kid: header["kid"]
                .as_str()
                .ok_or("the token names no key")?
                .to_owned(),
        })
    }
}

impl Tokens {
    pub fn new(project: &str, issuer: &str, jwks: &str) -> Self {
        let known = serde_json::from_str(jwks).map(|j| keys(&j));
        Self {
            project: project.to_owned(),
            issuer: issuer.to_owned(),
            keys: Mutex::new(Known {
                keys: known.unwrap_or_default(),
                read: Instant::now(),
                asked: None,
            }),
        }
    }

    pub fn key(&self, kid: &str) -> Option<VerifyingKey> {
        self.keys.lock().expect("keys").keys.get(kid).copied()
    }

    /// Whether the keys should be read again: a token names one that isn't there, or they're old.
    /// Saying yes counts as asking.
    pub fn should_read(&self, unknown: bool) -> bool {
        let mut k = self.keys.lock().expect("keys");
        let waited = k.asked.is_none_or(|a| a.elapsed() >= REREAD_EVERY);
        let due = waited && (unknown || k.read.elapsed() >= REFRESH_EVERY);
        if due {
            k.asked = Some(Instant::now());
        }
        due
    }

    /// The keys as Floor has them now. An answer without any changes nothing.
    pub fn replace(&self, jwks: &Value) {
        let new = keys(jwks);
        if !new.is_empty() {
            let mut k = self.keys.lock().expect("keys");
            k.keys = new;
            k.read = Instant::now();
        }
    }

    /// Who a token says is calling, once `key` shows that Floor signed it, for this project, and
    /// it hasn't ended. A device's organization isn't in it.
    pub fn check(&self, t: &Token<'_>, key: &VerifyingKey, now: i64) -> Result<User, &'static str> {
        key.verify(t.signed.as_bytes(), &t.signature)
            .map_err(|_| "bad signature")?;
        let c = &t.claims;
        let text = |k: &str| c[k].as_str().map(str::to_owned);
        let list = |k: &str| -> Vec<String> {
            let all = c[k].as_array().map(Vec::as_slice).unwrap_or_default();
            all.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        };
        let expires_at = c["exp"].as_i64().ok_or("the token has no end")?;
        if expires_at.saturating_add(LEEWAY) < now {
            return Err("expired");
        }
        // Floor signs every project's tokens with the same keys: these two tell them apart.
        if self.issuer.is_empty() || c["iss"].as_str() != Some(&self.issuer) {
            return Err("another issuer's");
        }
        if self.project.is_empty() || c["project"].as_str() != Some(&self.project) {
            return Err("for another project");
        }
        let kind = match c["token_use"].as_str() {
            Some("access") => "user",
            Some("service") => "service",
            Some("device") => "device",
            _ => return Err("not a token for calling with"),
        };
        let device = kind == "device";
        Ok(User {
            sub: text("sub").ok_or("the token has no sub")?,
            kind: kind.into(),
            org: text("org").filter(|_| !device),
            roles: list("roles"),
            device: match device {
                true => Some(text("hardware_id").ok_or("the token names no device")?),
                false => None,
            },
            email: text("email"),
            name: text("name"),
            expires_at,
            org_id: text("org_id").filter(|_| !device),
            org_role: text("org_role"),
            org_permissions: list("org_permissions"),
            email_verified: c["email_verified"].as_bool().unwrap_or_default(),
        })
    }
}
