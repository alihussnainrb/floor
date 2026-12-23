//! Just enough WebAuthn for passkeys (Level 3, `attestation: "none"`, ES256), on the p256 crate
//! Floor already uses, so floord needs no OpenSSL.
//!
//! - **Registration** reads the new credential's id and public key out of the authenticator
//!   data. Attestation statements are not checked: Floor trusts the signed-in operator who adds
//!   the passkey, not the authenticator's maker.
//! - **Authentication** checks the client data (type, challenge, origin), the relying party,
//!   that the operator was present and verified (PIN or biometrics), and the signature over
//!   `authenticatorData || SHA-256(clientDataJSON)`.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use p256::ecdsa::signature::Verifier;
use p256::ecdsa::{Signature, VerifyingKey};
use sha2::{Digest, Sha256};

/// COSE algorithm ES256 (ECDSA with P-256 and SHA-256): the only one Floor asks for.
pub const ES256: i64 = -7;

const UP: u8 = 0x01;
const UV: u8 = 0x04;
const BE: u8 = 0x08;
const BS: u8 = 0x10;
const AT: u8 = 0x40;

/// A passkey the operator just made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registered {
    pub credential_id: Vec<u8>,
    /// The P-256 public key, SEC1 uncompressed (65 bytes).
    pub public_key: Vec<u8>,
    pub sign_count: u32,
    /// The passkey may be synced to the operator's other devices (iCloud Keychain, Google
    /// Password Manager, a password manager).
    pub backup_eligible: bool,
    pub backed_up: bool,
}

/// What the browser's assertion says, checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asserted {
    pub sign_count: u32,
    pub backed_up: bool,
}

/// What a relying party expects: its id (the hostname, e.g. `usefloor.dev`) and the
/// origins its pages run on (e.g. `https://usefloor.dev`).
#[derive(Debug, Clone)]
pub struct Party<'a> {
    pub rp_id: &'a str,
    pub origins: &'a [String],
}

pub fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn unb64(s: &str) -> Result<Vec<u8>, String> {
    URL_SAFE_NO_PAD
        .decode(s.trim_end_matches('='))
        .map_err(|_| "not base64url".to_owned())
}

// --- CBOR, the part WebAuthn uses ------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum Cbor {
    Int(i128),
    Bytes(Vec<u8>),
    Text(String),
    Array(Vec<Cbor>),
    Map(Vec<(Cbor, Cbor)>),
    Simple(u8),
}

impl Cbor {
    fn get(&self, key: &Cbor) -> Option<&Cbor> {
        match self {
            Cbor::Map(m) => m.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    fn int(&self) -> Option<i128> {
        match self {
            Cbor::Int(i) => Some(*i),
            _ => None,
        }
    }
    fn bytes(&self) -> Option<&[u8]> {
        match self {
            Cbor::Bytes(b) => Some(b),
            _ => None,
        }
    }
}

/// One CBOR item from the front of `b`, and how many bytes it took.
fn cbor(b: &[u8], depth: u8) -> Result<(Cbor, usize), String> {
    let bad = || "malformed CBOR".to_owned();
    if depth > 16 {
        return Err(bad());
    }
    let first = *b.first().ok_or_else(bad)?;
    let (major, info) = (first >> 5, first & 0x1f);
    let (arg, mut at): (u64, usize) = match info {
        0..=23 => (u64::from(info), 1),
        24 => (u64::from(*b.get(1).ok_or_else(bad)?), 2),
        25 => (
            u64::from(u16::from_be_bytes(
                b.get(1..3).ok_or_else(bad)?.try_into().map_err(|_| bad())?,
            )),
            3,
        ),
        26 => (
            u64::from(u32::from_be_bytes(
                b.get(1..5).ok_or_else(bad)?.try_into().map_err(|_| bad())?,
            )),
            5,
        ),
        27 => (
            u64::from_be_bytes(b.get(1..9).ok_or_else(bad)?.try_into().map_err(|_| bad())?),
            9,
        ),
        _ => return Err(bad()),
    };
    let len = usize::try_from(arg).map_err(|_| bad())?;
    let item = match major {
        0 => Cbor::Int(i128::from(arg)),
        1 => Cbor::Int(-1 - i128::from(arg)),
        2 | 3 => {
            let end = at.checked_add(len).ok_or_else(bad)?;
            let raw = b.get(at..end).ok_or_else(bad)?.to_vec();
            at = end;
            if major == 2 {
                Cbor::Bytes(raw)
            } else {
                Cbor::Text(String::from_utf8(raw).map_err(|_| bad())?)
            }
        }
        4 => {
            let mut items = Vec::with_capacity(len.min(64));
            for _ in 0..len {
                let (v, n) = cbor(b.get(at..).ok_or_else(bad)?, depth + 1)?;
                items.push(v);
                at += n;
            }
            Cbor::Array(items)
        }
        5 => {
            let mut entries = Vec::with_capacity(len.min(64));
            for _ in 0..len {
                let (k, n) = cbor(b.get(at..).ok_or_else(bad)?, depth + 1)?;
                at += n;
                let (v, n) = cbor(b.get(at..).ok_or_else(bad)?, depth + 1)?;
                at += n;
                entries.push((k, v));
            }
            Cbor::Map(entries)
        }
        // Tags: the tagged item stands for itself here.
        6 => {
            let (v, n) = cbor(b.get(at..).ok_or_else(bad)?, depth + 1)?;
            at += n;
            v
        }
        7 if info < 24 => Cbor::Simple(info),
        _ => return Err(bad()),
    };
    Ok((item, at))
}

/// The challenge the browser signed, to find what Floor asked for before checking the rest.
pub fn challenge_of(client_data_json: &[u8]) -> Result<Vec<u8>, String> {
    #[derive(serde::Deserialize)]
    struct ClientData {
        challenge: String,
    }
    let c: ClientData =
        serde_json::from_slice(client_data_json).map_err(|_| "unreadable client data")?;
    unb64(&c.challenge)
}

// --- the pieces ------------------------------------------------------------------------------

/// The client data the browser signed over, checked against what Floor asked for.
fn client_data(json: &[u8], kind: &str, challenge: &[u8], party: &Party<'_>) -> Result<(), String> {
    #[derive(serde::Deserialize)]
    struct ClientData {
        #[serde(rename = "type")]
        kind: String,
        challenge: String,
        origin: String,
        #[serde(default, rename = "crossOrigin")]
        cross_origin: bool,
    }
    let c: ClientData = serde_json::from_slice(json).map_err(|_| "unreadable client data")?;
    if c.kind != kind {
        return Err(format!("expected {kind}, got {}", c.kind));
    }
    if unb64(&c.challenge)? != challenge {
        return Err("the challenge doesn't match (it may have expired); try again".into());
    }
    if c.cross_origin || !party.origins.iter().any(|o| o == &c.origin) {
        return Err(format!(
            "passkeys for this Floor don't work from {}",
            c.origin
        ));
    }
    Ok(())
}

struct AuthData<'a> {
    flags: u8,
    sign_count: u32,
    /// Attested credential data: id and COSE key, when the AT flag is set.
    credential: Option<(Vec<u8>, Cbor)>,
    #[allow(dead_code)]
    raw: &'a [u8],
}

fn auth_data<'a>(raw: &'a [u8], party: &Party<'_>) -> Result<AuthData<'a>, String> {
    let bad = || "malformed authenticator data".to_owned();
    if raw.len() < 37 {
        return Err(bad());
    }
    if raw[..32] != Sha256::digest(party.rp_id.as_bytes())[..] {
        return Err("the passkey is for another site".into());
    }
    let flags = raw[32];
    if flags & UP == 0 {
        return Err("the authenticator didn't confirm you were there".into());
    }
    if flags & UV == 0 {
        return Err("the authenticator didn't verify you (PIN or biometrics)".into());
    }
    let sign_count = u32::from_be_bytes(raw[33..37].try_into().map_err(|_| bad())?);
    let credential = if flags & AT != 0 {
        // AAGUID (16), id length (2), id, then the COSE key.
        let len = usize::from(u16::from_be_bytes(
            raw.get(53..55)
                .ok_or_else(bad)?
                .try_into()
                .map_err(|_| bad())?,
        ));
        let id = raw.get(55..55 + len).ok_or_else(bad)?.to_vec();
        let (key, _) = cbor(raw.get(55 + len..).ok_or_else(bad)?, 0)?;
        Some((id, key))
    } else {
        None
    };
    Ok(AuthData {
        flags,
        sign_count,
        credential,
        raw,
    })
}

/// A COSE EC2 P-256 key as SEC1 uncompressed bytes.
fn es256_key(key: &Cbor) -> Result<Vec<u8>, String> {
    let int = |k: i128| key.get(&Cbor::Int(k));
    if int(1).and_then(Cbor::int) != Some(2) || int(-1).and_then(Cbor::int) != Some(1) {
        return Err("only P-256 passkeys are supported".into());
    }
    if int(3).and_then(Cbor::int) != Some(i128::from(ES256)) {
        return Err("only ES256 passkeys are supported".into());
    }
    let (x, y) = (int(-2).and_then(Cbor::bytes), int(-3).and_then(Cbor::bytes));
    match (x, y) {
        (Some(x), Some(y)) if x.len() == 32 && y.len() == 32 => {
            let mut sec1 = Vec::with_capacity(65);
            sec1.push(0x04);
            sec1.extend_from_slice(x);
            sec1.extend_from_slice(y);
            VerifyingKey::from_sec1_bytes(&sec1)
                .map_err(|_| "the passkey's public key isn't on P-256")?;
            Ok(sec1)
        }
        _ => Err("malformed passkey public key".into()),
    }
}

/// An ASN.1 DER ECDSA signature (`SEQUENCE { r INTEGER, s INTEGER }`) as a P-256 signature.
fn der_signature(der: &[u8]) -> Result<Signature, String> {
    let bad = || "malformed signature".to_owned();
    fn int<'a>(b: &'a [u8], bad: &dyn Fn() -> String) -> Result<(&'a [u8], &'a [u8]), String> {
        if b.first() != Some(&0x02) {
            return Err(bad());
        }
        let len = usize::from(*b.get(1).ok_or_else(bad)?);
        let v = b.get(2..2 + len).ok_or_else(bad)?;
        Ok((v, &b[2 + len..]))
    }
    if der.first() != Some(&0x30) || der.len() < 8 {
        return Err(bad());
    }
    let body = der.get(2..).ok_or_else(bad)?;
    let (r, rest) = int(body, &bad)?;
    let (s, _) = int(rest, &bad)?;
    let field = |v: &[u8]| -> Result<[u8; 32], String> {
        let v = match v.iter().position(|&b| b != 0) {
            Some(i) => &v[i..],
            None => &[],
        };
        if v.len() > 32 {
            return Err(bad());
        }
        let mut out = [0u8; 32];
        out[32 - v.len()..].copy_from_slice(v);
        Ok(out)
    };
    let mut rs = [0u8; 64];
    rs[..32].copy_from_slice(&field(r)?);
    rs[32..].copy_from_slice(&field(s)?);
    let sig = Signature::from_slice(&rs).map_err(|_| bad())?;
    // (r, s) and (r, n - s) are equally valid; authenticators may send either.
    Ok(sig.normalize_s())
}

// --- the two ceremonies ----------------------------------------------------------------------

/// Check a new passkey (`navigator.credentials.create`'s response) against `challenge`.
pub fn register(
    client_data_json: &[u8],
    attestation_object: &[u8],
    challenge: &[u8],
    party: &Party<'_>,
) -> Result<Registered, String> {
    client_data(client_data_json, "webauthn.create", challenge, party)?;
    let (att, _) = cbor(attestation_object, 0)?;
    let raw = att
        .get(&Cbor::Text("authData".into()))
        .and_then(Cbor::bytes)
        .ok_or("the attestation has no authenticator data")?;
    let data = auth_data(raw, party)?;
    let (credential_id, key) = data
        .credential
        .ok_or("the authenticator sent no new credential")?;
    if credential_id.is_empty() || credential_id.len() > 1023 {
        return Err("malformed credential id".into());
    }
    Ok(Registered {
        credential_id,
        public_key: es256_key(&key)?,
        sign_count: data.sign_count,
        backup_eligible: data.flags & BE != 0,
        backed_up: data.flags & BS != 0,
    })
}

/// Check a sign-in (`navigator.credentials.get`'s response) with the passkey's stored key and
/// signature counter.
pub fn authenticate(
    client_data_json: &[u8],
    authenticator_data: &[u8],
    signature: &[u8],
    public_key: &[u8],
    stored_count: u32,
    challenge: &[u8],
    party: &Party<'_>,
) -> Result<Asserted, String> {
    client_data(client_data_json, "webauthn.get", challenge, party)?;
    let data = auth_data(authenticator_data, party)?;
    let key =
        VerifyingKey::from_sec1_bytes(public_key).map_err(|_| "the stored key is unreadable")?;
    let mut signed = authenticator_data.to_vec();
    signed.extend_from_slice(&Sha256::digest(client_data_json));
    key.verify(&signed, &der_signature(signature)?)
        .map_err(|_| "the passkey's signature doesn't check out")?;
    // A counter that doesn't grow may mean a cloned authenticator; synced passkeys send 0.
    if (data.sign_count != 0 || stored_count != 0) && data.sign_count <= stored_count {
        return Err("this passkey's counter went backwards; it may have been copied".into());
    }
    Ok(Asserted {
        sign_count: data.sign_count,
        backed_up: data.flags & BS != 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::ecdsa::SigningKey;
    use p256::ecdsa::signature::Signer;

    const ORIGIN: &str = "https://floor.test";

    fn party(origins: &[String]) -> Party<'_> {
        Party {
            rp_id: "floor.test",
            origins,
        }
    }

    fn key() -> SigningKey {
        SigningKey::from_slice(&[7u8; 32]).unwrap()
    }

    fn cbor_bytes(tag: u8, b: &[u8]) -> Vec<u8> {
        let mut out = vec![tag | 24, b.len() as u8];
        out.extend_from_slice(b);
        out
    }

    /// A COSE EC2 key for `k`, as an authenticator encodes it.
    fn cose(k: &SigningKey) -> Vec<u8> {
        let point = k.verifying_key().to_sec1_point(false);
        let raw = point.as_bytes();
        let mut out = vec![0xa5, 0x01, 0x02, 0x03, 0x26, 0x20, 0x01];
        out.push(0x21);
        out.extend(cbor_bytes(0x40, &raw[1..33]));
        out.push(0x22);
        out.extend(cbor_bytes(0x40, &raw[33..65]));
        out
    }

    fn auth(flags: u8, count: u32, cred: Option<(&[u8], &SigningKey)>) -> Vec<u8> {
        let mut out = Sha256::digest(b"floor.test").to_vec();
        out.push(flags);
        out.extend_from_slice(&count.to_be_bytes());
        if let Some((id, k)) = cred {
            out.extend_from_slice(&[0u8; 16]);
            out.extend_from_slice(&(id.len() as u16).to_be_bytes());
            out.extend_from_slice(id);
            out.extend(cose(k));
        }
        out
    }

    fn client(kind: &str, challenge: &[u8], origin: &str) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({
            "type": kind, "challenge": b64(challenge), "origin": origin, "crossOrigin": false
        }))
        .unwrap()
    }

    #[test]
    fn registers_and_signs_in() {
        let origins = vec![ORIGIN.to_owned()];
        let p = party(&origins);
        let k = key();
        let challenge = b"register-challenge-0123456789abc";
        let data = auth(UP | UV | AT | BE, 0, Some((b"cred-1", &k)));
        // {"fmt": "none", "attStmt": {}, "authData": <bytes>}
        let mut att = vec![0xa3, 0x63];
        att.extend_from_slice(b"fmt");
        att.push(0x64);
        att.extend_from_slice(b"none");
        att.push(0x67);
        att.extend_from_slice(b"attStmt");
        att.push(0xa0);
        att.push(0x68);
        att.extend_from_slice(b"authData");
        att.extend_from_slice(&[0x58, data.len() as u8]);
        att.extend_from_slice(&data);
        let reg = register(
            &client("webauthn.create", challenge, ORIGIN),
            &att,
            challenge,
            &p,
        )
        .unwrap();
        assert_eq!(reg.credential_id, b"cred-1");
        assert!(reg.backup_eligible && !reg.backed_up);
        assert_eq!(reg.public_key.len(), 65);

        // Signing in.
        let challenge = b"sign-in-challenge-0123456789abcd";
        let cd = client("webauthn.get", challenge, ORIGIN);
        let ad = auth(UP | UV, 5, None);
        let mut signed = ad.clone();
        signed.extend_from_slice(&Sha256::digest(&cd));
        let sig: p256::ecdsa::DerSignature = k.sign(&signed);
        let ok = authenticate(&cd, &ad, sig.as_bytes(), &reg.public_key, 0, challenge, &p).unwrap();
        assert_eq!(ok.sign_count, 5);

        // The counter must grow; the challenge, origin and signature must match.
        assert!(authenticate(&cd, &ad, sig.as_bytes(), &reg.public_key, 5, challenge, &p).is_err());
        assert!(authenticate(&cd, &ad, sig.as_bytes(), &reg.public_key, 0, b"other", &p).is_err());
        let other = vec!["https://evil.test".to_owned()];
        assert!(
            authenticate(
                &cd,
                &ad,
                sig.as_bytes(),
                &reg.public_key,
                0,
                challenge,
                &party(&other)
            )
            .is_err()
        );
        // A page under Floor's hostname may ask the browser for its passkeys, so a real answer can
        // come from a project's address (docs/deploys.md, Sharing Floor's domain): refused.
        let theirs = client("webauthn.get", challenge, "https://gate.floor.test");
        let mut signed = ad.clone();
        signed.extend_from_slice(&Sha256::digest(&theirs));
        let real: p256::ecdsa::DerSignature = k.sign(&signed);
        let key = &reg.public_key;
        let why = authenticate(&theirs, &ad, real.as_bytes(), key, 0, challenge, &p).unwrap_err();
        assert!(why.contains("https://gate.floor.test"), "{why}");
        let mut tampered = ad.clone();
        tampered[36] = 9;
        assert!(
            authenticate(
                &cd,
                &tampered,
                sig.as_bytes(),
                &reg.public_key,
                0,
                challenge,
                &p
            )
            .is_err()
        );
        // Without user verification it's refused.
        let ad = auth(UP, 6, None);
        assert!(authenticate(&cd, &ad, sig.as_bytes(), &reg.public_key, 0, challenge, &p).is_err());
    }
}
