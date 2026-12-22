//! The domain Floor gives projects addresses under (`[deploys] projects_domain`): the project
//! `gate` answers at `gate.<domain>` from the moment it's made, so a first deploy needs no
//! hostname of the customer's own.

use std::sync::Arc;

use crate::error::{Error, Result};
use crate::validate;

/// Names a customer can't have while projects share a domain: at `login.<domain>` they'd pass
/// for Floor itself.
const KEPT: &[&str] = &[
    "account",
    "accounts",
    "admin",
    "api",
    "app",
    "auth",
    "billing",
    "blog",
    "cdn",
    "console",
    "dashboard",
    "docs",
    "files",
    "floor",
    "help",
    "login",
    "mail",
    "media",
    "mqtt",
    "ns1",
    "ns2",
    "pay",
    "payments",
    "secure",
    "security",
    "sign-in",
    "signin",
    "smtp",
    "sso",
    "static",
    "status",
    "support",
    "usefloor",
    "www",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectsDomain(Arc<str>);

impl ProjectsDomain {
    /// `floors` are the hostnames people reach Floor itself at. The domain can't be one of them,
    /// nor above or below one: a project could take a name of Floor's, or set cookies on it.
    /// Only `localhost` may be both, in development.
    pub fn new(domain: &str, floors: &[&str]) -> Result<Self> {
        let domain = domain.trim().trim_end_matches('.').to_ascii_lowercase();
        if domain == "localhost" {
            return Ok(Self(domain.into()));
        }
        validate::hostname(&domain)?;
        if let Some(own) = floors
            .iter()
            .find(|own| at_or_under(own, &domain) || at_or_under(&domain, own))
        {
            return Err(Error::invalid(format!(
                "projects_domain {domain:?} is Floor's own ({own}): give projects a domain of \
                 their own"
            )));
        }
        Ok(Self(domain.into()))
    }

    /// Whether the domain is `floord`'s neighbour (`projects.example.com` beside
    /// `floor.example.com`). Pages there can set cookies for `example.com`, which Floor then
    /// gets too: fine for a company's own projects, not for strangers'.
    pub fn beside(&self, floord: &str) -> bool {
        floord
            .split_once('.')
            .is_some_and(|(_, parent)| parent.contains('.') && at_or_under(&self.0, parent))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Where the project `slug` answers.
    pub fn address(&self, slug: &str) -> String {
        format!("{slug}.{}", self.0)
    }

    /// The name whose one certificate covers every project's address. Browsers take no wildcard
    /// right under a top-level name, so projects on `localhost` get a certificate each.
    pub fn wildcard(&self) -> Option<String> {
        self.0.contains('.').then(|| format!("*.{}", self.0))
    }

    /// Whether a customer may call a project `slug`. An `xn--` name shows in other letters, so
    /// it could look like any site's.
    pub fn check_slug(&self, slug: &str) -> Result<()> {
        if KEPT.contains(&slug) || slug.starts_with("xn--") {
            return Err(Error::invalid(format!(
                "{slug:?} is kept for Floor itself; pick another name"
            )));
        }
        Ok(())
    }
}

/// Whether `name` is `domain`, or a name under it.
fn at_or_under(name: &str, domain: &str) -> bool {
    name.strip_suffix(domain)
        .is_some_and(|rest| rest.is_empty() || rest.ends_with('.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn projects_stay_off_floors_own_domain() {
        let floors = ["app.usefloor.dev", "admin.floor.example"];
        let d = ProjectsDomain::new("Floor-Apps.example.", &floors).unwrap();
        assert_eq!(d.address("gate"), "gate.floor-apps.example");
        assert_eq!(d.wildcard().as_deref(), Some("*.floor-apps.example"));
        for own in [
            "usefloor.dev",
            "app.usefloor.dev",
            "x.app.usefloor.dev",
            "admin.floor.example",
        ] {
            assert!(ProjectsDomain::new(own, &floors).is_err(), "{own}");
        }
        // A name that only ends alike is another domain.
        assert!(ProjectsDomain::new("floor.dev", &floors).is_ok());
        assert!(!d.beside("app.usefloor.dev"));
        let beside = ProjectsDomain::new("projects.example.com", &["floor.example.com"]).unwrap();
        assert!(beside.beside("floor.example.com"));
        assert!(!beside.beside("example.org"));
        assert!(ProjectsDomain::new("localhost", &["localhost"]).is_ok());
        assert!(ProjectsDomain::new("not a domain", &floors).is_err());
    }

    #[test]
    fn some_names_are_floors() {
        let d = ProjectsDomain::new("localhost", &[]).unwrap();
        assert!(d.check_slug("login").is_err());
        assert!(d.check_slug("xn--pple-43d").is_err());
        assert!(d.check_slug("gate").is_ok());
    }
}
