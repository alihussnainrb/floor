//! Password hashing with Argon2id (PHC strings). Hashing is deliberately slow, so callers run
//! these on a blocking thread (`tokio::task::spawn_blocking`).

use std::sync::LazyLock;

use anyhow::anyhow;
use argon2::Argon2;
use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};

pub fn hash(password: &str) -> anyhow::Result<String> {
    Ok(Argon2::default()
        .hash_password(password.as_bytes())
        .map_err(|e| anyhow!("hashing password: {e}"))?
        .to_string())
}

pub fn verify(password: &str, phc: &str) -> bool {
    match PasswordHash::new(phc) {
        Ok(parsed) => Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok(),
        Err(_) => false,
    }
}

/// Spend about as long as a real check, so response time doesn't reveal whether an email has
/// an account.
pub fn verify_dummy(password: &str) {
    static DUMMY: LazyLock<String> =
        LazyLock::new(|| hash("floor-dummy-password").expect("hashing works"));
    let _ = verify(password, &DUMMY);
}

/// Argon2 takes about 19 MiB and a core for ~50 ms. Only this many run at once; the rest wait
/// briefly and are then told to try again, so a burst of sign-ins (anyone can send them) can't
/// take floord's memory or CPU.
fn slots() -> &'static tokio::sync::Semaphore {
    static SLOTS: LazyLock<tokio::sync::Semaphore> = LazyLock::new(|| {
        let n = std::thread::available_parallelism().map_or(2, |n| n.get());
        tokio::sync::Semaphore::new(n.clamp(2, 8))
    });
    &SLOTS
}

async fn slot() -> floor_core::Result<tokio::sync::SemaphorePermit<'static>> {
    match tokio::time::timeout(std::time::Duration::from_secs(5), slots().acquire()).await {
        Ok(Ok(p)) => Ok(p),
        _ => Err(floor_core::Error::TooManyRequests(
            "sign-in is busy; try again in a moment".into(),
        )),
    }
}

pub async fn hash_blocking(password: String) -> floor_core::Result<String> {
    let _slot = slot().await?;
    tokio::task::spawn_blocking(move || hash(&password))
        .await
        .map_err(|e| floor_core::Error::Internal(e.into()))?
        .map_err(floor_core::Error::Internal)
}

pub async fn verify_blocking(password: String, phc: Option<String>) -> floor_core::Result<bool> {
    let _slot = slot().await?;
    Ok(tokio::task::spawn_blocking(move || match phc {
        Some(phc) => verify(&password, &phc),
        None => {
            verify_dummy(&password);
            false
        }
    })
    .await
    .unwrap_or(false))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_and_verify() {
        let h = hash("correct horse battery").unwrap();
        assert!(h.starts_with("$argon2id$"));
        assert!(verify("correct horse battery", &h));
        assert!(!verify("wrong", &h));
        assert!(!verify("anything", "not-a-phc-string"));
    }
}
