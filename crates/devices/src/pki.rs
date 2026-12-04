//! Device certificates: reading a CA's certificate, and checking a device's chain against the
//! CAs a project has.
//!
//! A device's chain is PEM, its own certificate first (its key, its hardware ID as the common
//! name), then any intermediates. It's trusted when each certificate is signed by the next and
//! the last is signed by one of the project's CAs. Possession of the key is proved later, by the
//! assertions that get the device its tokens.

use floor_core::{Error, Result};
use sha2::{Digest, Sha256};
use time::OffsetDateTime;
use uuid::Uuid;
use x509_parser::certificate::X509Certificate;
use x509_parser::oid_registry::OID_KEY_TYPE_EC_PUBLIC_KEY;
use x509_parser::pem::Pem;
use x509_parser::prelude::FromDer;

/// Chains longer than this aren't followed.
const MAX_CHAIN: usize = 5;

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// `4F:1C:8A:…` from lowercase hex.
pub fn colon_hex(hex: &str) -> String {
    hex.as_bytes()
        .chunks(2)
        .map(|c| String::from_utf8_lossy(c).to_ascii_uppercase())
        .collect::<Vec<_>>()
        .join(":")
}

fn pems(text: &str) -> Result<Vec<Vec<u8>>> {
    let mut out = Vec::new();
    for pem in Pem::iter_from_buffer(text.as_bytes()) {
        let pem: Pem = pem.map_err(|e| Error::invalid(format!("reading the PEM: {e}")))?;
        if pem.label == "CERTIFICATE" {
            out.push(pem.contents);
        }
    }
    if out.is_empty() {
        return Err(Error::invalid(
            "no certificate found: paste PEM, starting with -----BEGIN CERTIFICATE-----",
        ));
    }
    Ok(out)
}

fn parse(der: &[u8]) -> Result<X509Certificate<'_>> {
    let (rest, cert) = X509Certificate::from_der(der)
        .map_err(|e| Error::invalid(format!("reading the certificate: {e}")))?;
    if !rest.is_empty() {
        return Err(Error::invalid("trailing bytes after the certificate"));
    }
    Ok(cert)
}

fn common_name(cert: &X509Certificate<'_>) -> Option<String> {
    cert.subject()
        .iter_common_name()
        .next()
        .and_then(|cn| cn.as_str().ok())
        .map(str::to_owned)
}

/// A CA's certificate as Floor stores it.
#[derive(Debug, Clone)]
pub struct CaCert {
    pub der: Vec<u8>,
    pub fingerprint: String,
    pub subject: String,
    pub not_after: OffsetDateTime,
}

/// Read the first certificate in `pem`, which must be a CA's.
pub fn read_ca(pem: &str) -> Result<CaCert> {
    let der = pems(pem)?.swap_remove(0);
    let cert = parse(&der)?;
    if !cert.is_ca() {
        return Err(Error::invalid(
            "that certificate isn't a CA's (its basic constraints don't say CA:TRUE)",
        ));
    }
    let not_after = OffsetDateTime::from_unix_timestamp(cert.validity().not_after.timestamp())
        .map_err(|_| Error::invalid("the certificate's expiry is out of range"))?;
    let subject = cert.subject().to_string();
    drop(cert);
    Ok(CaCert {
        fingerprint: sha256_hex(&der),
        subject,
        not_after,
        der,
    })
}

/// A CA of the project, as the chain check needs it.
pub struct Anchor {
    pub id: Uuid,
    pub name: String,
    pub blocked: bool,
    pub der: Vec<u8>,
}

/// What a device's chain says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    /// SHA-256 of the device's certificate, hex.
    pub fingerprint: String,
    pub subject: String,
    pub issuer: String,
    /// The project's CA the chain reached: id, name, whether it's blocked.
    pub ca: Option<(Uuid, String, bool)>,
    /// Why it isn't trusted, when it isn't.
    pub problem: Option<String>,
}

/// Check `chain` for the device `hardware_id` with the SEC1 public key `sec1`.
///
/// A chain that doesn't belong to this device (another key, another name, not a certificate)
/// is an error; one that's simply not trusted comes back with `problem` set.
pub fn check_chain(
    chain: &str,
    hardware_id: &str,
    sec1: &[u8],
    anchors: &[Anchor],
) -> Result<Checked> {
    let ders = pems(chain)?;
    if ders.len() > MAX_CHAIN {
        return Err(Error::invalid(format!(
            "the chain has {} certificates; at most {MAX_CHAIN}",
            ders.len()
        )));
    }
    let certs = ders.iter().map(|d| parse(d)).collect::<Result<Vec<_>>>()?;
    let leaf = &certs[0];

    let spki = leaf.public_key();
    if spki.algorithm.algorithm != OID_KEY_TYPE_EC_PUBLIC_KEY
        || spki.subject_public_key.data.as_ref() != sec1
    {
        return Err(Error::invalid(
            "the certificate is for a different key than public_key",
        ));
    }
    if common_name(leaf).as_deref() != Some(hardware_id) {
        return Err(Error::invalid(format!(
            "the certificate's common name must be the hardware_id {hardware_id:?}"
        )));
    }

    let mut out = Checked {
        fingerprint: sha256_hex(&ders[0]),
        subject: leaf.subject().to_string(),
        issuer: leaf.issuer().to_string(),
        ca: None,
        problem: None,
    };
    let anchors: Vec<(&Anchor, X509Certificate<'_>)> = anchors
        .iter()
        .filter_map(|a| parse(&a.der).ok().map(|c| (a, c)))
        .collect();

    for (i, cert) in certs.iter().enumerate() {
        let which = if i == 0 {
            "the device's certificate".to_owned()
        } else {
            format!("certificate {} in the chain", i + 1)
        };
        if !cert.validity().is_valid() {
            out.problem = Some(format!("{which} has expired or isn't valid yet"));
            return Ok(out);
        }
        if i > 0 && !cert.is_ca() {
            out.problem = Some(format!("{which} isn't a CA's"));
            return Ok(out);
        }
        // Signed by one of the project's CAs?
        let reached = anchors.iter().find(|(_, ca)| {
            ca.subject().as_raw() == cert.issuer().as_raw()
                && cert.verify_signature(Some(ca.public_key())).is_ok()
        });
        if let Some((a, ca)) = reached {
            out.ca = Some((a.id, a.name.clone(), a.blocked));
            if !a.blocked && !ca.validity().is_valid() {
                out.problem = Some(format!("the CA {} has expired", a.name));
            }
            return Ok(out);
        }
        let Some(next) = certs.get(i + 1) else { break };
        if next.subject().as_raw() != cert.issuer().as_raw()
            || cert.verify_signature(Some(next.public_key())).is_err()
        {
            out.problem = Some(format!("{which} isn't signed by the next one in the chain"));
            return Ok(out);
        }
    }
    let top = certs.last().unwrap_or(leaf);
    let self_signed = top.subject().as_raw() == top.issuer().as_raw();
    out.problem = Some(format!(
        "signed by {}, which isn't one of this project's certificate authorities{}",
        top.issuer(),
        if self_signed {
            " (a self-signed root)"
        } else {
            ""
        }
    ));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair};

    fn ca(name: &str) -> (rcgen::Certificate, Issuer<'static, KeyPair>) {
        let mut p = CertificateParams::new(vec![]).unwrap();
        p.distinguished_name.push(DnType::CommonName, name);
        p.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let key = KeyPair::generate().unwrap();
        let cert = p.self_signed(&key).unwrap();
        (cert, Issuer::new(p, key))
    }

    fn leaf(hw: &str, key: &KeyPair, issuer: &Issuer<'_, KeyPair>) -> rcgen::Certificate {
        let mut p = CertificateParams::new(vec![]).unwrap();
        p.distinguished_name.push(DnType::CommonName, hw);
        p.signed_by(key, issuer).unwrap()
    }

    fn anchor(cert: &rcgen::Certificate, blocked: bool) -> Anchor {
        Anchor {
            id: Uuid::nil(),
            name: "Factory CA".into(),
            blocked,
            der: cert.der().to_vec(),
        }
    }

    #[test]
    fn chains_reach_the_projects_ca_or_say_why_not() {
        let (root, root_issuer) = ca("Factory CA G2");
        let device = KeyPair::generate().unwrap();
        let sec1 = device.public_key_raw();
        let pem = leaf("INL-0031", &device, &root_issuer).pem();

        let ok = check_chain(&pem, "INL-0031", sec1, &[anchor(&root, false)]).unwrap();
        assert_eq!(ok.problem, None, "{ok:?}");
        assert!(ok.ca.is_some());
        assert!(ok.issuer.contains("Factory CA G2"));

        // Through an intermediate.
        let mut ip = CertificateParams::new(vec![]).unwrap();
        ip.distinguished_name.push(DnType::CommonName, "Line 3");
        ip.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let ikey = KeyPair::generate().unwrap();
        let icert = ip.signed_by(&ikey, &root_issuer).unwrap();
        let inter = Issuer::new(ip, ikey);
        let chain = format!("{}{}", leaf("INL-0032", &device, &inter).pem(), icert.pem());
        let ok = check_chain(&chain, "INL-0032", sec1, &[anchor(&root, false)]).unwrap();
        assert_eq!(ok.problem, None);
        // Without the intermediate it doesn't reach the CA.
        let alone = leaf("INL-0032", &device, &inter).pem();
        assert!(
            check_chain(&alone, "INL-0032", sec1, &[anchor(&root, false)])
                .unwrap()
                .problem
                .is_some()
        );

        // Another CA: untrusted, but read.
        let (_, other) = ca("SZL Test CA");
        let theirs = check_chain(
            &leaf("INL-0031", &device, &other).pem(),
            "INL-0031",
            sec1,
            &[anchor(&root, false)],
        )
        .unwrap();
        assert!(theirs.ca.is_none());
        assert!(theirs.problem.unwrap().contains("SZL Test CA"));

        // A blocked CA is reached, and says so.
        let blocked = check_chain(&pem, "INL-0031", sec1, &[anchor(&root, true)]).unwrap();
        assert!(blocked.ca.unwrap().2);

        // Someone else's key or name is an error.
        let other_key = KeyPair::generate().unwrap();
        assert!(check_chain(&pem, "INL-0031", other_key.public_key_raw(), &[]).is_err());
        assert!(check_chain(&pem, "INL-0099", sec1, &[]).is_err());
        assert!(check_chain("not pem", "INL-0031", sec1, &[]).is_err());
    }

    #[test]
    fn cas_must_be_cas() {
        let (root, root_issuer) = ca("Factory CA G2");
        let read = read_ca(&root.pem()).unwrap();
        assert_eq!(read.fingerprint.len(), 64);
        assert!(read.subject.contains("Factory CA G2"));
        let device = KeyPair::generate().unwrap();
        assert!(read_ca(&leaf("INL-1", &device, &root_issuer).pem()).is_err());
        assert_eq!(colon_hex("4f1c"), "4F:1C");
    }
}
