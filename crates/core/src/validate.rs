//! Input rules shared by the API and the database CHECK constraints in
//! `migrations/*_core.sql`. Keep the two in sync.

use crate::error::{Error, Result};

/// 2–32 chars, lowercase letters, digits and `-`, starting with a letter and not ending with
/// `-`. Short on purpose: the slug becomes the MQTT topic prefix on every device message.
pub fn slug(s: &str) -> Result<()> {
    let ok = (2..=32).contains(&s.len())
        && s.starts_with(|c: char| c.is_ascii_lowercase())
        && !s.ends_with('-')
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if ok {
        Ok(())
    } else {
        Err(Error::invalid(format!(
            "slug {s:?} must be 2-32 chars of a-z, 0-9 and '-', start with a letter and not end with '-'"
        )))
    }
}

/// Names a customer's project can't have: addresses and mailboxes people take for Floor's own, and
/// names that programs ask a domain for by themselves (mail settings, proxies).
const RESERVED_SLUGS: &[&str] = &[
    "abuse",
    "account",
    "accounts",
    "admin",
    "api",
    "app",
    "apps",
    "assets",
    "auth",
    "autoconfig",
    "autodiscover",
    "billing",
    "blog",
    "cdn",
    "connect",
    "console",
    "dashboard",
    "docs",
    "email",
    "files",
    "floor",
    "floord",
    "ftp",
    "help",
    "hostmaster",
    "imap",
    "install",
    "internal",
    "legal",
    "link",
    "login",
    "mail",
    "media",
    "mqtt",
    "mta-sts",
    "ns1",
    "ns2",
    "oauth",
    "packages",
    "pay",
    "payments",
    "pop",
    "postgres",
    "postmaster",
    "preview",
    "projects",
    "public",
    "root",
    "secure",
    "security",
    "sign-in",
    "signin",
    "signup",
    "smtp",
    "sso",
    "staging",
    "static",
    "status",
    "support",
    "system",
    "usefloor",
    "webhooks",
    "webmaster",
    "wpad",
    "ws",
    "www",
];

/// Whether a customer may name a project `s` ([`slug`] says whether anyone may). An `xn--` name
/// shows in other letters in a browser, so it could look like any site's.
pub fn free_slug(s: &str) -> Result<()> {
    if RESERVED_SLUGS.contains(&s) || s.starts_with("xn--") {
        return Err(Error::invalid(format!(
            "{s:?} is kept for Floor itself; pick another name for the project"
        )));
    }
    Ok(())
}

pub fn project_name(s: &str) -> Result<()> {
    let len = s.chars().count();
    if (1..=100).contains(&len) && !s.trim().is_empty() {
        Ok(())
    } else {
        Err(Error::invalid("name must be 1-100 characters"))
    }
}

/// An environment's name: `staging`, `qa`. Lowercase letters, digits and `-`, up to 20.
/// `production` is the project itself.
pub fn environment(s: &str) -> Result<()> {
    let ok = (1..=20).contains(&s.len())
        && s.starts_with(|c: char| c.is_ascii_lowercase())
        && !s.ends_with('-')
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !ok {
        Err(Error::invalid(
            "an environment's name is lowercase letters, digits and -, e.g. staging",
        ))
    } else if s == "production" {
        Err(Error::invalid("production is the project itself"))
    } else {
        Ok(())
    }
}

/// A console colour: `#rrggbb`, lowercase.
pub fn color(s: &str) -> Result<()> {
    let hex = s.strip_prefix('#').unwrap_or("");
    if hex.len() == 6
        && hex
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        Ok(())
    } else {
        Err(Error::invalid("color must look like #0e92ae"))
    }
}

/// An IANA time zone, in its own spelling: `europe/berlin` is `Europe/Berlin`.
pub fn timezone(s: &str) -> Result<String> {
    jiff::tz::TimeZone::get(s.trim())
        .ok()
        .and_then(|tz| tz.iana_name().map(str::to_owned))
        .ok_or_else(|| unknown_zone(s))
}

pub fn unknown_zone(s: &str) -> Error {
    Error::invalid(format!(
        "{s:?} isn't a time zone; use one like Europe/Berlin, America/New_York or UTC"
    ))
}

/// Lowercased DNS hostname, e.g. `street-lights.example.com`. No wildcards, ports or schemes.
pub fn hostname(s: &str) -> Result<()> {
    let valid_label = |l: &str| {
        (1..=63).contains(&l.len())
            && !l.starts_with('-')
            && !l.ends_with('-')
            && l.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    };
    let labels: Vec<&str> = s.split('.').collect();
    if s.len() <= 253 && labels.len() >= 2 && labels.iter().all(|l| valid_label(l)) {
        Ok(())
    } else {
        Err(Error::invalid(format!(
            "hostname {s:?} must be a lowercase DNS name like app.example.com"
        )))
    }
}

/// `UPPER_SNAKE_CASE`, 1–64 chars, starting with a letter (like an environment variable).
pub fn secret_name(s: &str) -> Result<()> {
    let ok = (1..=64).contains(&s.len())
        && s.starts_with(|c: char| c.is_ascii_uppercase())
        && s.chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
    if ok {
        Ok(())
    } else {
        Err(Error::invalid(format!(
            "secret name {s:?} must be UPPER_SNAKE_CASE, 1-64 chars, starting with a letter"
        )))
    }
}

pub const MAX_SECRET_BYTES: usize = 64 * 1024;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn environments() {
        for good in ["staging", "qa", "qa-2"] {
            assert!(environment(good).is_ok(), "{good:?} refused");
        }
        for bad in [
            "production",
            "Staging",
            "2nd",
            "qa-",
            "",
            "a-very-long-environment-name",
        ] {
            assert!(environment(bad).is_err(), "{bad:?} passed");
        }
    }

    #[test]
    fn timezones() {
        for (given, name) in [
            ("Europe/Berlin", "Europe/Berlin"),
            (" asia/karachi", "Asia/Karachi"),
            ("utc", "UTC"),
        ] {
            assert_eq!(timezone(given).unwrap(), name);
        }
        for bad in ["", "Berlin", "+05:00", "Mars/Olympus"] {
            assert!(timezone(bad).is_err(), "{bad:?} passed");
        }
    }

    #[test]
    fn colors() {
        assert!(color("#0e92ae").is_ok());
        for bad in [
            "0e92ae",
            "#0E92AE",
            "#0e92a",
            "#0e92aeff",
            "#gggggg",
            "",
            "#",
        ] {
            assert!(color(bad).is_err(), "{bad:?} passed");
        }
    }

    #[test]
    fn slugs() {
        for ok in ["sl", "sac", "stc", "smart-parking", "a1"] {
            assert!(slug(ok).is_ok(), "{ok}");
        }
        for bad in ["s", "Sl", "1sl", "sl-", "s_l", "", &"a".repeat(33)] {
            assert!(slug(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn names_kept_for_floor() {
        for bad in ["admin", "api", "www", "floor", "xn--pple-43d"] {
            assert!(slug(bad).is_ok() && free_slug(bad).is_err(), "{bad}");
        }
        assert!(free_slug("admin-portal").is_ok());
        assert!(RESERVED_SLUGS.is_sorted());
    }

    #[test]
    fn hostnames() {
        assert!(hostname("street-lights.example.com").is_ok());
        for bad in [
            "localhost",
            "*.example.com",
            "Street.ai",
            "a..b",
            "-a.b",
            "a.b:443",
        ] {
            assert!(hostname(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn secret_names() {
        assert!(secret_name("OPENWA_API_KEY").is_ok());
        for bad in ["lower", "_X", "1X", "X-Y", ""] {
            assert!(secret_name(bad).is_err(), "{bad}");
        }
    }
}
