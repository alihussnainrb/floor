//! Sign-in throttle: at most `MAX_FAILURES` attempts per email, and `MAX_PER_ADDRESS` per
//! client address, within `WINDOW`. An attempt counts when it *starts* (and is forgiven when it
//! succeeds), so parallel requests can't all slip in before the first failure is recorded.
//! In-memory, so it resets on restart; good enough for a single floord.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use floor_core::{Error, Result};

pub const MAX_FAILURES: u32 = 10;
/// Spraying one password across many emails from one address.
pub const MAX_PER_ADDRESS: u32 = 50;
const WINDOW: Duration = Duration::from_secs(15 * 60);

/// Successful sign-ins that give an attempt back, per key and window. Past it, successes
/// count like any attempt: an attacker with one good account can't keep resetting the
/// address's count by signing in between guesses.
pub const MAX_FORGIVEN: u32 = 20;

#[derive(Debug, Default)]
pub struct LoginLimiter {
    failures: Mutex<HashMap<String, (u32, Instant)>>,
    forgiven: Mutex<HashMap<String, (u32, Instant)>>,
}

impl LoginLimiter {
    /// Count an attempt for `key`, or refuse it when `max` were already counted in the window.
    pub fn begin(&self, key: &str, max: u32) -> Result<()> {
        let mut map = self.failures.lock().expect("limiter poisoned");
        if map.len() > 10_000 {
            map.retain(|_, (_, since)| since.elapsed() < WINDOW);
        }
        let entry = map.entry(key.to_owned()).or_insert((0, Instant::now()));
        if entry.1.elapsed() >= WINDOW {
            *entry = (0, Instant::now());
        }
        if entry.0 >= max {
            return Err(Error::TooManyRequests(
                "too many sign-in attempts; try again in 15 minutes".into(),
            ));
        }
        entry.0 += 1;
        Ok(())
    }

    /// Give back one attempt (it succeeded), up to [`MAX_FORGIVEN`] in a window.
    pub fn release(&self, key: &str) {
        {
            let mut f = self.forgiven.lock().expect("limiter poisoned");
            if f.len() > 10_000 {
                f.retain(|_, (_, since)| since.elapsed() < WINDOW);
            }
            let e = f.entry(key.to_owned()).or_insert((0, Instant::now()));
            if e.1.elapsed() >= WINDOW {
                *e = (0, Instant::now());
            }
            if e.0 >= MAX_FORGIVEN {
                return;
            }
            e.0 += 1;
        }
        if let Some(e) = self.failures.lock().expect("limiter poisoned").get_mut(key) {
            e.0 = e.0.saturating_sub(1);
        }
    }

    pub fn clear(&self, key: &str) {
        self.failures.lock().expect("limiter poisoned").remove(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attempts_count_when_they_start() {
        let l = LoginLimiter::default();
        for _ in 0..MAX_FAILURES {
            assert!(l.begin("a@x.pk", MAX_FAILURES).is_ok());
        }
        // The next one is refused even though none of the others has finished yet.
        assert!(l.begin("a@x.pk", MAX_FAILURES).is_err());
        assert!(l.begin("b@x.pk", MAX_FAILURES).is_ok());
        l.clear("a@x.pk");
        assert!(l.begin("a@x.pk", MAX_FAILURES).is_ok());
    }

    #[test]
    fn successes_forgive_only_so_many() {
        let l = LoginLimiter::default();
        // Guess, then sign in with a good account, over and over: forgiven only so often.
        let mut allowed = 0;
        for _ in 0..200 {
            if l.begin("ip:1", 10).is_err() {
                break;
            }
            allowed += 1;
            l.release("ip:1");
        }
        assert_eq!(allowed, MAX_FORGIVEN + 10);
    }
}
