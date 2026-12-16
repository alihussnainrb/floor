//! Link tokens: who a backend is, sealed under Floor's master key.
//!
//! `fl1_<base64url(key id, sealed {project, project id, deployment, issued})>`. Sealing (an AEAD)
//! makes them unforgeable without the master key, they survive floord restarts, and nothing is
//! stored. A deployment's token is handed to its app in the environment file only systemd reads.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use floor_core::SecretBox;
use floor_core::crypto::Sealed;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::Who;

const PREFIX: &str = "fl1_";
/// What the sealing binds the token to, so no other sealed value passes as one.
const PURPOSE: &str = "floor-link token";

#[derive(Serialize, Deserialize)]
struct Claims {
    p: String,
    i: Uuid,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    d: Option<String>,
    t: i64,
}

pub fn issue(
    sb: &SecretBox,
    project: &str,
    project_id: Uuid,
    deployment: Option<&str>,
) -> anyhow::Result<String> {
    let claims = Claims {
        p: project.to_owned(),
        i: project_id,
        d: deployment.map(str::to_owned),
        t: time::OffsetDateTime::now_utc().unix_timestamp(),
    };
    let sealed = sb.seal(Uuid::nil(), PURPOSE, &serde_json::to_vec(&claims)?)?;
    let mut raw = sealed.key_id.to_be_bytes().to_vec();
    raw.extend_from_slice(&sealed.bytes);
    Ok(format!("{PREFIX}{}", URL_SAFE_NO_PAD.encode(raw)))
}

pub fn verify(sb: &SecretBox, token: &str) -> Result<Who, String> {
    let bad = || "the link token isn't valid".to_string();
    let raw = token.strip_prefix(PREFIX).ok_or_else(bad)?;
    let raw = URL_SAFE_NO_PAD.decode(raw).map_err(|_| bad())?;
    if raw.len() < 3 {
        return Err(bad());
    }
    let sealed = Sealed {
        key_id: i16::from_be_bytes([raw[0], raw[1]]),
        bytes: raw[2..].to_vec(),
    };
    let plain = sb.open(Uuid::nil(), PURPOSE, &sealed).map_err(|_| bad())?;
    let c: Claims = serde_json::from_slice(&plain).map_err(|_| bad())?;
    Ok(Who {
        project: c.p,
        project_id: c.i,
        deployment: c.d,
        link: String::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sb(k: u8) -> SecretBox {
        SecretBox::from_base64(&base64::engine::general_purpose::STANDARD.encode([k; 32])).unwrap()
    }

    #[test]
    fn tokens_round_trip_and_resist_tampering() {
        let id = Uuid::now_v7();
        let t = issue(&sb(1), "sac", id, Some("dep-1")).unwrap();
        assert!(t.starts_with("fl1_"));
        let who = verify(&sb(1), &t).unwrap();
        assert_eq!(
            who,
            Who {
                project: "sac".into(),
                project_id: id,
                deployment: Some("dep-1".into()),
                link: String::new(),
            }
        );
        // Another master key, a flipped character, or garbage: refused.
        assert!(verify(&sb(2), &t).is_err());
        let mut chars: Vec<char> = t.chars().collect();
        let i = chars.len() - 5;
        chars[i] = if chars[i] == 'A' { 'B' } else { 'A' };
        assert!(verify(&sb(1), &chars.into_iter().collect::<String>()).is_err());
        assert!(verify(&sb(1), "fl1_").is_err());
        assert!(verify(&sb(1), "nope").is_err());
    }
}
