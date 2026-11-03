//! Input rules for identity. Mirrored by CHECK constraints in `migrations/*_identity.sql`.

use floor_core::{Error, Result};

pub const MIN_PASSWORD: usize = 10;
const MAX_PASSWORD: usize = 200;

/// Lowercase and trim; every lookup uses the normalised form.
pub fn normalize_email(raw: &str) -> String {
    raw.trim().to_lowercase()
}

pub fn email(e: &str) -> Result<()> {
    let ok = e.len() <= 254
        && !e.contains(char::is_whitespace)
        && e.split_once('@').is_some_and(|(local, domain)| {
            !local.is_empty() && domain.contains('.') && !domain.starts_with('.')
        });
    if ok {
        Ok(())
    } else {
        Err(Error::invalid(format!("{e:?} isn't a valid email address")))
    }
}

pub fn person_name(n: &str) -> Result<()> {
    let len = n.trim().chars().count();
    if (1..=100).contains(&len) {
        Ok(())
    } else {
        Err(Error::invalid("name must be 1-100 characters"))
    }
}

pub fn password(p: &str) -> Result<()> {
    let len = p.chars().count();
    if len < MIN_PASSWORD {
        Err(Error::invalid(format!(
            "password must be at least {MIN_PASSWORD} characters"
        )))
    } else if len > MAX_PASSWORD {
        Err(Error::invalid(format!(
            "password must be at most {MAX_PASSWORD} characters"
        )))
    } else {
        Ok(())
    }
}

/// Like an identifier: `operator`, `service_admin`, `driver`.
pub fn role(r: &str) -> Result<()> {
    let ok = (1..=32).contains(&r.len())
        && r.starts_with(|c: char| c.is_ascii_lowercase())
        && r.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
    if ok {
        Ok(())
    } else {
        Err(Error::invalid(format!(
            "role {r:?} must be 1-32 chars of a-z, 0-9, '_' and '-', starting with a letter"
        )))
    }
}

pub fn role_description(d: &str) -> Result<()> {
    if d.chars().count() <= 300 {
        Ok(())
    } else {
        Err(Error::invalid(
            "role description must be at most 300 characters",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emails() {
        assert!(email("bilal.ahmed@cta.example.pk").is_ok());
        for bad in ["", "no-at", "@x.pk", "a@b", "a b@c.pk", "a@.pk"] {
            assert!(email(bad).is_err(), "{bad}");
        }
        assert_eq!(
            normalize_email("  Ayesha@InLights.AI "),
            "ayesha@inlights.ai"
        );
    }

    #[test]
    fn roles() {
        for ok in ["admin", "service_admin", "warden", "g2"] {
            assert!(role(ok).is_ok(), "{ok}");
        }
        for bad in ["", "Admin", "1x", "a b"] {
            assert!(role(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn passwords() {
        assert!(password("short").is_err());
        assert!(password("long enough!").is_ok());
    }
}
