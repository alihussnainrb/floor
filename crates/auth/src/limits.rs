//! Counting attempts in a window, in memory: sign-ins from one address, codes sent to one
//! destination. (Wrong passwords per account are counted in the database, so a restart doesn't
//! forgive them.)

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use floor_core::{Error, Result};

/// Sign-in calls from one address in a minute.
pub const PER_ADDRESS_MINUTE: u32 = 30;
/// Codes sent to one email or phone in an hour.
pub const CODES_PER_HOUR: u32 = 3;

#[derive(Default)]
pub struct Limits {
    windows: Mutex<HashMap<String, (Instant, u32)>>,
}

impl Limits {
    /// Counts one more for `key`; refuses once `max` were counted within `window`.
    pub fn take(&self, key: &str, max: u32, window: Duration, what: &str) -> Result<()> {
        let now = Instant::now();
        let mut w = self.windows.lock().expect("limits lock");
        if w.len() > 50_000 {
            w.retain(|_, (start, _)| now.duration_since(*start) < Duration::from_secs(3600));
        }
        let entry = w.entry(key.to_owned()).or_insert((now, 0));
        if now.duration_since(entry.0) >= window {
            *entry = (now, 0);
        }
        if entry.1 >= max {
            return Err(Error::TooManyRequests(format!(
                "too many {what}; try again later"
            )));
        }
        entry.1 += 1;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_refuses_past_its_count() {
        let l = Limits::default();
        for _ in 0..3 {
            l.take("a", 3, Duration::from_secs(60), "codes").unwrap();
        }
        assert!(l.take("a", 3, Duration::from_secs(60), "codes").is_err());
        assert!(l.take("b", 3, Duration::from_secs(60), "codes").is_ok());
    }
}
