use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use p256::ecdsa::signature::Verifier;
use p256::ecdsa::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::connection::Publisher;
use crate::{Error, Result, download};

/// A command from Floor (on `<project>/<device>/cmd`). Answer it with [`Command::ack`] or
/// [`Command::fail`]; Floor marks it timed out if no answer comes in time.
pub struct Command {
    pub id: String,
    /// e.g. `relay.set`, `reboot`.
    pub name: String,
    /// Its arguments (`null` when none).
    pub args: Value,
    pub sent_at: i64,
    /// Commands past this are dropped before you see them.
    pub expires_at: i64,
    pub(crate) publisher: Publisher,
}

impl std::fmt::Debug for Command {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Command")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("args", &self.args)
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

#[derive(Deserialize)]
pub(crate) struct CommandWire {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    args: Value,
    #[serde(default)]
    sent_at: i64,
    #[serde(default)]
    expires_at: i64,
}

impl Command {
    pub(crate) fn parse(payload: &[u8], publisher: Publisher) -> serde_json::Result<Self> {
        let w: CommandWire = serde_json::from_slice(payload)?;
        Ok(Self {
            id: w.id,
            name: w.name,
            args: w.args,
            sent_at: w.sent_at,
            expires_at: w.expires_at,
            publisher,
        })
    }

    /// Answer that it worked, with any JSON as its result.
    pub async fn ack(&self, result: impl Serialize) -> Result<()> {
        self.publisher.ack(&self.id, result).await
    }

    /// Answer that it failed, with a short reason.
    pub async fn fail(&self, error: impl Into<String>) -> Result<()> {
        self.publisher.fail(&self.id, error).await
    }
}

/// The desired settings (retained on `<project>/<device>/config`, so they come on every
/// connect; the connection hands each version over once).
pub struct Desired {
    pub version: i64,
    pub config: Map<String, Value>,
    pub(crate) publisher: Publisher,
}

impl std::fmt::Debug for Desired {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Desired")
            .field("version", &self.version)
            .field("config", &self.config)
            .finish()
    }
}

#[derive(Deserialize)]
pub(crate) struct DesiredWire {
    #[serde(default)]
    version: i64,
    config: Map<String, Value>,
}

impl Desired {
    pub(crate) fn parse(payload: &[u8], publisher: Publisher) -> serde_json::Result<Self> {
        let w: DesiredWire = serde_json::from_slice(payload)?;
        Ok(Self {
            version: w.version,
            config: w.config,
            publisher,
        })
    }

    /// Report what the device now runs: the settings it applied (all of these, or fewer).
    pub async fn report(&self, running: &Map<String, Value>) -> Result<()> {
        self.publisher.report_state(self.version, running).await
    }

    /// Report that it runs all of the desired settings.
    pub async fn report_applied(&self) -> Result<()> {
        self.publisher
            .report_state(self.version, &self.config)
            .await
    }
}

/// A firmware or model release offered to the device (retained on `<project>/<device>/ota`).
///
/// Download it, check its signature, install it with your A/B mechanism and
/// report each step with [`OtaOffer::report`]. Floor clears the offer when you report
/// `Installed` or `Failed`.
pub struct OtaOffer {
    pub release: String,
    pub target: String,
    /// `firmware` or `model`.
    pub kind: String,
    pub version: String,
    /// A signed download link, valid 7 days. Floor isn't in the download path.
    pub url: String,
    /// Hex.
    pub sha256: String,
    pub size: u64,
    /// Base64 ECDSA P-256 signature over the file's SHA-256 (DER), by the key named `key`.
    pub signature: String,
    pub key: String,
    pub offered_at: i64,
    pub(crate) publisher: Publisher,
}

impl std::fmt::Debug for OtaOffer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OtaOffer")
            .field("release", &self.release)
            .field("target", &self.target)
            .field("kind", &self.kind)
            .field("version", &self.version)
            .field("size", &self.size)
            .field("key", &self.key)
            .finish_non_exhaustive()
    }
}

#[derive(Deserialize)]
pub(crate) struct OfferWire {
    release: String,
    #[serde(default)]
    target: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    version: String,
    url: String,
    #[serde(default)]
    sha256: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    signature: String,
    #[serde(default)]
    key: String,
    #[serde(default)]
    offered_at: i64,
}

/// A step of an update, reported on `ota/status`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OtaState {
    /// 0-100, if known.
    Downloading(Option<u8>),
    Installing,
    /// The version it now runs.
    Installed(String),
    Failed(String),
    /// It booted the new image and went back to the old one.
    RolledBack(String),
}

impl OtaOffer {
    pub(crate) fn parse(payload: &[u8], publisher: Publisher) -> serde_json::Result<Self> {
        let w: OfferWire = serde_json::from_slice(payload)?;
        Ok(Self {
            release: w.release,
            target: w.target,
            kind: w.kind,
            version: w.version,
            url: w.url,
            sha256: w.sha256,
            size: w.size,
            signature: w.signature,
            key: w.key,
            offered_at: w.offered_at,
            publisher,
        })
    }

    pub async fn report(&self, state: OtaState) -> Result<()> {
        self.publisher.ota_status(&self.release, state).await
    }

    /// Download the file into memory and check its size and SHA-256 (not the signature: see
    /// [`OtaOffer::verify`]). For big images use [`OtaOffer::download_file`] or
    /// [`OtaOffer::download_to`].
    pub async fn download(&self) -> Result<Vec<u8>> {
        let mut body = Vec::new();
        self.download_to(&mut body, |_, _| {}).await?;
        Ok(body)
    }

    /// Stream the file into `out` (the spare partition, a file), checking its size and
    /// SHA-256 as it comes, and report progress (bytes so far, size) after each chunk. Returns
    /// the SHA-256, for [`OtaOffer::verify_digest`]. Nothing is held in memory but a chunk.
    ///
    /// When the connection breaks or stops moving it goes on from where it was, for as long as
    /// some of the file arrives every 10 minutes. It fails at once when the link has expired or
    /// the file isn't the one offered. After a restart it begins anew:
    /// [`OtaOffer::download_file`] doesn't.
    pub async fn download_to<W>(
        &self,
        out: &mut W,
        progress: impl FnMut(u64, u64),
    ) -> Result<[u8; 32]>
    where
        W: tokio::io::AsyncWrite + Unpin,
    {
        let digest = self.fetch(out, 0, Sha256::new(), progress).await?;
        self.check_digest(&digest)?;
        Ok(digest)
    }

    /// [`OtaOffer::download_to`] a file at `path`, going on after a restart or a power cut with
    /// what was already there. It downloads beside it (`<path>.<start of the SHA-256>.part`)
    /// and puts the file in place once it's whole and its SHA-256 matches. Returns the SHA-256,
    /// for [`OtaOffer::verify_digest`]: check it before you install.
    pub async fn download_file(
        &self,
        path: impl AsRef<std::path::Path>,
        mut progress: impl FnMut(u64, u64),
    ) -> Result<[u8; 32]> {
        let path = path.as_ref();
        let mut part = download::Part::open(path, &self.sha256, self.size).await?;
        let resumed = part.len > 0;
        let done = self
            .fetch(&mut part.file, part.len, part.hash.clone(), &mut progress)
            .await?;
        let digest = match self.check_digest(&done) {
            Ok(()) => done,
            // What was there may have been damaged by the power cut: once more, from nothing.
            Err(_) if resumed => {
                part.clear().await?;
                let done = self
                    .fetch(&mut part.file, 0, Sha256::new(), &mut progress)
                    .await?;
                if let Err(e) = self.check_digest(&done) {
                    part.remove().await;
                    return Err(e);
                }
                done
            }
            Err(e) => {
                part.remove().await;
                return Err(e);
            }
        };
        part.finish(path).await?;
        Ok(digest)
    }

    async fn fetch<W>(
        &self,
        out: &mut W,
        have: u64,
        hash: Sha256,
        progress: impl FnMut(u64, u64),
    ) -> Result<[u8; 32]>
    where
        W: tokio::io::AsyncWrite + Unpin,
    {
        download::fetch(
            self.publisher.http(),
            &self.url,
            self.size,
            have,
            hash,
            out,
            progress,
            download::Patience::default(),
        )
        .await
    }

    fn check_digest(&self, digest: &[u8; 32]) -> Result<()> {
        let got: String = digest.iter().map(|b| format!("{b:02x}")).collect();
        if !got.eq_ignore_ascii_case(&self.sha256) {
            return Err(Error::Update("SHA-256 mismatch".into()));
        }
        Ok(())
    }

    /// [`OtaOffer::verify`] for a file you streamed: check its SHA-256 (from
    /// [`OtaOffer::download_to`]) against the offer and the signature over it.
    pub fn verify_digest(&self, digest: &[u8; 32], signing_key: &VerifyingKey) -> Result<()> {
        use p256::ecdsa::signature::hazmat::PrehashVerifier;
        self.check_digest(digest)?;
        let sig = self.signature()?;
        signing_key
            .verify_prehash(digest, &sig)
            .map_err(|_| Error::Update("the signature doesn't match".into()))
    }

    fn signature(&self) -> Result<Signature> {
        let der = STANDARD
            .decode(self.signature.trim())
            .map_err(|_| Error::Update("the signature isn't base64".into()))?;
        Signature::from_der(&der).map_err(|_| Error::Update("the signature isn't DER ECDSA".into()))
    }

    fn check_sha256(&self, data: &[u8]) -> Result<()> {
        let got: String = Sha256::digest(data)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        if !got.eq_ignore_ascii_case(&self.sha256) {
            return Err(Error::Update("SHA-256 mismatch".into()));
        }
        Ok(())
    }

    /// Check the file's SHA-256 and its signature with the public key the firmware was built
    /// with (the release's signing key, `floor releases keys add`).
    pub fn verify(&self, data: &[u8], signing_key: &VerifyingKey) -> Result<()> {
        self.check_sha256(data)?;
        let sig = self.signature()?;
        signing_key
            .verify(data, &sig)
            .map_err(|_| Error::Update("the signature doesn't match".into()))
    }
}

pub(crate) fn ota_status_body(release: &str, state: &OtaState) -> Value {
    match state {
        OtaState::Downloading(p) => match p {
            Some(p) => {
                json!({ "release": release, "state": "downloading", "progress": (*p).min(100) })
            }
            None => json!({ "release": release, "state": "downloading" }),
        },
        OtaState::Installing => json!({ "release": release, "state": "installing" }),
        OtaState::Installed(v) => {
            json!({ "release": release, "state": "installed", "version": v })
        }
        OtaState::Failed(e) => json!({ "release": release, "state": "failed", "error": e }),
        OtaState::RolledBack(e) => {
            json!({ "release": release, "state": "rolled_back", "error": e })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::ecdsa::SigningKey;
    use p256::ecdsa::signature::Signer;

    #[test]
    fn status_bodies() {
        assert_eq!(
            ota_status_body("r", &OtaState::Downloading(Some(140))),
            json!({ "release": "r", "state": "downloading", "progress": 100 })
        );
        assert_eq!(
            ota_status_body("r", &OtaState::Installed("3.0.12".into())),
            json!({ "release": "r", "state": "installed", "version": "3.0.12" })
        );
        assert_eq!(
            ota_status_body("r", &OtaState::RolledBack("watchdog".into()))["state"],
            "rolled_back"
        );
    }

    #[test]
    fn verify_checks_hash_and_signature() {
        let signer = SigningKey::from_slice(&[7u8; 32]).unwrap();
        let data = b"firmware image".to_vec();
        let sig: Signature = signer.sign(&data);
        let offer_json = json!({
            "release": "01r", "target": "sl-gateway", "kind": "firmware", "version": "3.0.12",
            "url": "https://blob.test/x", "size": data.len(),
            "sha256": Sha256::digest(&data).iter().map(|b| format!("{b:02x}")).collect::<String>(),
            "signature": STANDARD.encode(sig.to_der().as_bytes()), "key": "sl-fw-2026",
            "offered_at": 1794479000,
        });
        let offer =
            OtaOffer::parse(offer_json.to_string().as_bytes(), Publisher::detached()).unwrap();
        assert_eq!(offer.size, data.len() as u64);
        offer.verify(&data, signer.verifying_key()).unwrap();
        assert!(offer.verify(b"other", signer.verifying_key()).is_err());
        let other = SigningKey::from_slice(&[9u8; 32]).unwrap();
        assert!(offer.verify(&data, other.verifying_key()).is_err());
        // The same check over a streamed file's digest.
        let digest: [u8; 32] = Sha256::digest(&data).into();
        offer
            .verify_digest(&digest, signer.verifying_key())
            .unwrap();
        assert!(offer.verify_digest(&digest, other.verifying_key()).is_err());
        assert!(
            offer
                .verify_digest(&[0u8; 32], signer.verifying_key())
                .is_err()
        );
    }

    #[test]
    fn parse_commands_and_config() {
        let c = Command::parse(
            br#"{"id":"01a1","name":"relay.set","args":{"switch":3},"sent_at":1,"expires_at":2}"#,
            Publisher::detached(),
        )
        .unwrap();
        assert_eq!((c.id.as_str(), c.name.as_str()), ("01a1", "relay.set"));
        assert_eq!(c.args["switch"], 3);
        assert!(Command::parse(b"{}", Publisher::detached()).is_err());
        let d = Desired::parse(
            br#"{"version":14,"config":{"telemetry_interval_s":60}}"#,
            Publisher::detached(),
        )
        .unwrap();
        assert_eq!(d.version, 14);
        assert_eq!(d.config["telemetry_interval_s"], 60);
        assert!(Desired::parse(b"", Publisher::detached()).is_err());
    }
}
