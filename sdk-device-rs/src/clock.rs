//! The time readings are stamped with, and putting it right when the clock was wrong.
//!
//! A Raspberry Pi has no battery behind its clock: after a power cut it runs from a guess until
//! NTP answers, which it can't while the network is down. Readings taken meanwhile are stamped
//! by that guess, so each keeps how far the wall clock was from the time since boot. Once the
//! wall clock is set, that difference jumps, and the reading's time is moved by the jump.

use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The wall clock moving by more than this against the time since boot was set, not drifting.
const STEP_MS: i64 = 5_000;

#[derive(Debug)]
pub(crate) struct Clock {
    /// Wall clock minus time since boot, as of the last time the clock was set.
    offset_ms: i64,
    /// The last stamp given out.
    last_ms: i64,
}

/// When a reading was taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum At {
    /// Its own `ts`, or one stamped before the last reboot: as it is.
    Given(i64),
    /// Stamped here, with the wall clock `offset_ms` ahead of the time since boot.
    Stamped { ms: i64, offset_ms: i64 },
}

impl At {
    /// The best known time, with the wall clock now `offset_ms` ahead of the time since boot.
    pub(crate) fn ms(self, offset_ms: i64) -> i64 {
        match self {
            Self::Given(ms) => ms,
            Self::Stamped { ms, offset_ms: was } => ms + (offset_ms - was),
        }
    }
}

impl Clock {
    pub(crate) fn new() -> Self {
        Self {
            offset_ms: since_boot_ms().map_or(0, |up| unix_now_ms() - up),
            last_ms: 0,
        }
    }

    /// How far the wall clock is from the time since boot, noticing when it was set.
    pub(crate) fn offset_ms(&mut self) -> i64 {
        if let Some(up) = since_boot_ms() {
            self.note(unix_now_ms() - up);
        }
        self.offset_ms
    }

    fn note(&mut self, measured: i64) {
        let moved = measured - self.offset_ms;
        if moved.abs() > STEP_MS {
            tracing::info!(
                moved_ms = moved,
                "the clock was set; readings taken before move with it"
            );
            self.offset_ms = measured;
        }
    }

    /// A time for a reading taken now. Never the same one twice in a row: Floor keeps one point
    /// per field and time.
    pub(crate) fn stamp(&mut self) -> At {
        let offset_ms = self.offset_ms();
        let mut ms = unix_now_ms();
        if ms <= self.last_ms && self.last_ms - ms < 1_000 {
            ms = self.last_ms + 1;
        }
        self.last_ms = ms;
        At::Stamped { ms, offset_ms }
    }
}

/// Milliseconds since the device booted, time asleep included. `None` off Linux: there
/// readings keep the time they were stamped with.
fn since_boot_ms() -> Option<i64> {
    let text = std::fs::read_to_string("/proc/uptime").ok()?;
    let secs: f64 = text.split(' ').next()?.parse().ok()?;
    Some((secs * 1000.0) as i64)
}

/// Names this boot, so a spool file knows whether its offsets still mean anything.
pub(crate) fn boot_id() -> String {
    std::fs::read_to_string("/proc/sys/kernel/random/boot_id")
        .map(|s| s.trim().to_owned())
        .unwrap_or_default()
}

/// Floor's clock minus the time since boot, in milliseconds, as its last answer said.
static FLOORS: Mutex<Option<i64>> = Mutex::new(None);
/// Closer than this the device's own clock will do. (Floor allows a minute.)
const FAR_OFF_S: i64 = 45;

/// Floor's answer had this `Date`.
pub(crate) fn floor_said(date: &str) {
    if let (Some(ms), Some(up)) = (parse_http_date_ms(date), since_boot_ms()) {
        *FLOORS.lock().expect("clock lock") = Some(ms - up);
    }
}

/// Unix seconds as Floor counts them: a device whose clock is wrong still signs what Floor
/// accepts, and knows which commands are too old. It's the device's own clock unless that's far
/// off.
pub(crate) fn floor_now() -> i64 {
    let own = unix_now_ms() / 1000;
    let floors = *FLOORS.lock().expect("clock lock");
    match floors.zip(since_boot_ms()) {
        Some((offset, up)) if ((offset + up) / 1000 - own).abs() > FAR_OFF_S => {
            (offset + up) / 1000
        }
        _ => own,
    }
}

/// `Thu, 24 Dec 2026 15:53:00 GMT`, the form HTTP servers write.
fn parse_http_date_ms(s: &str) -> Option<i64> {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let mut parts = s.split_once(", ")?.1.split(' ');
    let (day, month, year, time) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    let month = MONTHS.iter().position(|m| *m == month)? + 1;
    parse_rfc3339_ms(&format!("{year}-{month:02}-{day}T{time}Z"))
}

pub(crate) fn unix_now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::ZERO)
        .as_millis() as i64
}

/// `YYYY-MM-DDTHH:MM:SS(.fff)(Z|±HH:MM)` in unix milliseconds.
pub(crate) fn parse_rfc3339_ms(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    let shaped = b.len() >= 20
        && b[4] == b'-'
        && b[7] == b'-'
        && matches!(b[10], b'T' | b't' | b' ')
        && b[13] == b':'
        && b[16] == b':';
    if !shaped {
        return None;
    }
    let n = |r: std::ops::Range<usize>| {
        s.get(r)
            .filter(|t| t.bytes().all(|c| c.is_ascii_digit()))?
            .parse::<i64>()
            .ok()
    };
    let (y, mo, d, h, mi, se) = (
        n(0..4)?,
        n(5..7)?,
        n(8..10)?,
        n(11..13)?,
        n(14..16)?,
        n(17..19)?,
    );
    let mut rest = s.get(19..)?;
    let mut ms = 0;
    if let Some(frac) = rest.strip_prefix('.') {
        let digits = frac.bytes().take_while(u8::is_ascii_digit).count();
        let mut three = frac.get(..digits.min(3))?.to_owned();
        while three.len() < 3 {
            three.push('0');
        }
        ms = three.parse::<i64>().ok()?;
        rest = frac.get(digits..)?;
    }
    let ahead_min = match rest.as_bytes() {
        [b'Z' | b'z'] => 0,
        [sign @ (b'+' | b'-'), _, _, b':', _, _] => {
            let of = |r: std::ops::Range<usize>| rest.get(r)?.parse::<i64>().ok();
            let m = of(1..3)? * 60 + of(4..6)?;
            if *sign == b'-' { -m } else { m }
        }
        _ => return None,
    };
    // Days from civil (Howard Hinnant).
    let y2 = if mo <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let mp = (mo + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some((days * 86_400 + h * 3600 + (mi - ahead_min) * 60 + se) * 1000 + ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamps_never_repeat() {
        let mut c = Clock::new();
        let mut last = 0;
        for _ in 0..1000 {
            let At::Stamped { ms, .. } = c.stamp() else {
                panic!("stamped here");
            };
            assert!(ms > last);
            last = ms;
        }
    }

    #[test]
    fn setting_the_clock_moves_what_was_stamped_before() {
        let mut c = Clock::new();
        // The clock ran 40 days behind when this was taken.
        let day = 86_400_000;
        let right = c.offset_ms;
        c.offset_ms = right - 40 * day;
        let taken = At::Stamped {
            ms: unix_now_ms() - 40 * day,
            offset_ms: c.offset_ms,
        };
        assert!((taken.ms(c.offset_ms) - (unix_now_ms() - 40 * day)).abs() < 1_000);
        // NTP answers.
        let now = c.offset_ms();
        assert!((taken.ms(now) - unix_now_ms()).abs() < 1_000);
        // Its own ts is never touched.
        assert_eq!(At::Given(5).ms(now), 5);
        // A little drift isn't a step.
        c.note(now + 2_000);
        assert_eq!(c.offset_ms, now);
    }

    #[test]
    fn http_dates() {
        assert_eq!(
            parse_http_date_ms("Fri, 18 Dec 2026 07:36:00 GMT"),
            parse_rfc3339_ms("2026-12-18T07:36:00Z")
        );
        assert_eq!(parse_http_date_ms("yesterday"), None);
        assert_eq!(parse_http_date_ms("Fri, 18 Foo 2026 07:36:00 GMT"), None);
    }

    #[test]
    fn rfc3339() {
        assert_eq!(parse_rfc3339_ms("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_rfc3339_ms("2026-12-18T07:36:00Z"),
            Some(1_797_579_360_000)
        );
        assert_eq!(
            parse_rfc3339_ms("2026-12-18T07:36:00.1239Z"),
            Some(1_797_579_360_123)
        );
        assert_eq!(
            parse_rfc3339_ms("2026-12-18T12:36:00.5+05:00"),
            Some(1_797_579_360_500)
        );
        for bad in [
            "nope",
            "2026-12-18T07:36:00",
            "2026-12-18T07:36:0xZ",
            "é026-12-18T07:36:00Z",
        ] {
            assert_eq!(parse_rfc3339_ms(bad), None, "{bad}");
        }
    }
}
