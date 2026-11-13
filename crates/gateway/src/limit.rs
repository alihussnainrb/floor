//! Per-route rate limits: requests per clock minute from one client address.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Mutex;

use uuid::Uuid;

/// Clients tracked at most before past minutes are dropped early.
const MAX_TRACKED: usize = 200_000;

#[derive(Debug, Default)]
pub(crate) struct Limiter {
    /// (route, client) → (minute, requests in it).
    windows: Mutex<HashMap<(Uuid, IpAddr), (u64, u32)>>,
}

impl Limiter {
    /// Count a request. `Err(seconds)` when over `limit`: how long until the next minute starts.
    pub fn check(&self, route: Uuid, client: IpAddr, limit: u32, now_secs: u64) -> Result<(), u64> {
        let minute = now_secs / 60;
        // One IPv6 client usually holds a whole /64: count it as one, so rotating addresses
        // inside it neither escapes the limit nor grows the table.
        let client = match client {
            IpAddr::V6(v6) => {
                let s = v6.segments();
                IpAddr::V6(std::net::Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0))
            }
            v4 => v4,
        };
        let mut windows = self.windows.lock().expect("limiter lock");
        if windows.len() > MAX_TRACKED {
            windows.retain(|_, (m, _)| *m >= minute);
        }
        let entry = windows.entry((route, client)).or_insert((minute, 0));
        if entry.0 != minute {
            *entry = (minute, 0);
        }
        entry.1 = entry.1.saturating_add(1);
        if entry.1 > limit {
            Err(60 - now_secs % 60)
        } else {
            Ok(())
        }
    }

    /// Forget windows of past minutes.
    pub fn sweep(&self, now_secs: u64) {
        let minute = now_secs / 60;
        self.windows
            .lock()
            .expect("limiter lock")
            .retain(|_, (m, _)| *m >= minute);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_per_client_per_minute() {
        let l = Limiter::default();
        let route = Uuid::nil();
        let a: IpAddr = "10.0.0.1".parse().unwrap();
        let b: IpAddr = "10.0.0.2".parse().unwrap();
        let t = 120 * 60 + 15;
        for _ in 0..3 {
            assert!(l.check(route, a, 3, t).is_ok());
        }
        assert_eq!(l.check(route, a, 3, t), Err(45));
        assert!(l.check(route, b, 3, t).is_ok());
        // A new minute starts over.
        assert!(l.check(route, a, 3, t + 45).is_ok());
        l.sweep(t + 45);
        assert_eq!(l.windows.lock().unwrap().len(), 1);
    }
}
