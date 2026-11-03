//! Per-email login throttle: after `MAX_FAILURES` wrong passwords within `WINDOW`, further
//! attempts for that email are refused until the window passes. In-memory, so it resets on
//! restart; good enough for a single floord.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use floor_core::{Error, Result};

const MAX_FAILURES: u32 = 10;
const WINDOW: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, Default)]
pub struct LoginLimiter {
    failures: Mutex<HashMap<String, (u32, Instant)>>,
}

impl LoginLimiter {
    pub fn check(&self, key: &str) -> Result<()> {
        let map = self.failures.lock().expect("limiter poisoned");
        match map.get(key) {
            Some((count, since)) if *count >= MAX_FAILURES && since.elapsed() < WINDOW => Err(
                Error::TooManyRequests("too many failed sign-ins; try again in 15 minutes".into()),
            ),
            _ => Ok(()),
        }
    }

    pub fn fail(&self, key: &str) {
        let mut map = self.failures.lock().expect("limiter poisoned");
        if map.len() > 10_000 {
            map.retain(|_, (_, since)| since.elapsed() < WINDOW);
        }
        let entry = map.entry(key.to_owned()).or_insert((0, Instant::now()));
        if entry.1.elapsed() >= WINDOW {
            *entry = (0, Instant::now());
        }
        entry.0 += 1;
    }

    pub fn clear(&self, key: &str) {
        self.failures.lock().expect("limiter poisoned").remove(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_after_max_failures_and_clears() {
        let l = LoginLimiter::default();
        for _ in 0..MAX_FAILURES {
            assert!(l.check("a@x.pk").is_ok());
            l.fail("a@x.pk");
        }
        assert!(l.check("a@x.pk").is_err());
        assert!(l.check("b@x.pk").is_ok());
        l.clear("a@x.pk");
        assert!(l.check("a@x.pk").is_ok());
    }
}
