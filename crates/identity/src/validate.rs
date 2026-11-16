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

/// Global client ID, e.g. `sl-dashboard`: 3-64 chars of a-z, 0-9 and '-'.
pub fn client_id(c: &str) -> Result<()> {
    let ok = (3..=64).contains(&c.len())
        && c.starts_with(|ch: char| ch.is_ascii_lowercase())
        && !c.ends_with('-')
        && c.chars()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-');
    if ok {
        Ok(())
    } else {
        Err(Error::invalid(format!(
            "client ID {c:?} must be 3-64 chars of a-z, 0-9 and '-', starting with a letter"
        )))
    }
}

/// Exact-match redirect URIs: https anywhere, http only for localhost, and custom schemes
/// (e.g. `inlights-sl://auth/callback`) only for native apps. No fragments.
pub fn redirect_uri(uri: &str, kind: floor::api::ClientKind) -> Result<()> {
    let bad = |why: &str| Err(Error::invalid(format!("redirect URI {uri:?} {why}")));
    if uri.contains('#') {
        return bad("can't contain a fragment (#)");
    }
    let Some((scheme, rest)) = uri.split_once("://") else {
        return bad("must be an absolute URI");
    };
    if rest.is_empty() || uri.chars().any(char::is_whitespace) {
        return bad("is incomplete");
    }
    let authority = rest.split(['/', '?']).next().unwrap_or("");
    // `http://127.0.0.1:1@evil.com/` names evil.com: no user info in a redirect URI.
    if authority.contains('@') {
        return bad("can't contain user info (@)");
    }
    let host = if authority.starts_with('[') {
        "["
    } else {
        authority.split(':').next().unwrap_or("")
    };
    // Schemes that run or embed content instead of going somewhere: never a redirect.
    if matches!(
        scheme.to_ascii_lowercase().as_str(),
        "javascript" | "data" | "vbscript" | "file" | "blob" | "about" | "filesystem"
    ) {
        return bad("can't use a script or local scheme");
    }
    match scheme {
        "https" if !host.is_empty() => Ok(()),
        "http" if matches!(host, "localhost" | "127.0.0.1" | "[") => Ok(()),
        "http" => bad("must use https (http is only allowed for localhost)"),
        s if kind == floor::api::ClientKind::Native
            && s.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "+.-".contains(c))
            && s.starts_with(|c: char| c.is_ascii_lowercase()) =>
        {
            Ok(())
        }
        _ => bad("must use https (or a custom scheme for native apps)"),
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

    #[test]
    fn redirect_uris() {
        use floor::api::ClientKind::{Native, Web};
        assert!(redirect_uri("https://street-lights.inlights.ai/auth/callback", Web).is_ok());
        assert!(redirect_uri("http://localhost:5173/callback", Web).is_ok());
        assert!(redirect_uri("inlights-sl://auth/callback", Native).is_ok());
        for bad in [
            "http://evil.example.com/cb",
            "inlights-sl://auth/callback",
            "https://a.pk/cb#frag",
            "/relative",
        ] {
            assert!(redirect_uri(bad, Web).is_err(), "{bad}");
        }
        assert!(client_id("sl-dashboard").is_ok());
        assert!(client_id("SL").is_err());
    }
}
