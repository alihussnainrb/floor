//! The domain Floor gives projects addresses under (`[deploys] projects_domain`): the project
//! `gate` answers at `gate.<domain>` from the moment it's made, so a first deploy needs no
//! hostname of the customer's own.

use std::sync::Arc;

use crate::error::{Error, Result};
use crate::validate;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectsDomain {
    domain: Arc<str>,
    /// The names right under the domain that lead to Floor itself (`app` for `app.usefloor.dev`).
    floors: Arc<[String]>,
}

impl ProjectsDomain {
    /// `floors` are the hostnames people reach Floor itself at. The domain can't be one of them,
    /// nor above or below one: a project could take a name of Floor's, or set cookies on it.
    /// When every project is `trusted`, it can be above one (`usefloor.dev` for a Floor at
    /// `app.usefloor.dev`); no project gets a name that leads to Floor. Only `localhost` may be
    /// both, in development.
    pub fn new(domain: &str, floors: &[&str], trusted: bool) -> Result<Self> {
        let domain = domain.trim().trim_end_matches('.').to_ascii_lowercase();
        if domain == "localhost" {
            return Ok(Self {
                domain: domain.into(),
                floors: Arc::default(),
            });
        }
        validate::hostname(&domain)?;
        if let Some(own) = floors.iter().find(|own| at_or_under(&domain, own)) {
            return Err(Error::invalid(format!(
                "projects_domain {domain:?} is Floor's own ({own}): give projects a domain of \
                 their own"
            )));
        }
        let mut names = Vec::new();
        for own in floors.iter().filter(|own| at_or_under(own, &domain)) {
            if !trusted {
                return Err(Error::invalid(format!(
                    "projects_domain {domain:?} is Floor's own ({own}): give projects a domain \
                     of their own, or set trusted_projects if every project on this Floor \
                     belongs to people you trust"
                )));
            }
            names.extend(
                own[..own.len() - domain.len() - 1]
                    .rsplit('.')
                    .next()
                    .map(str::to_owned),
            );
        }
        Ok(Self {
            domain: domain.into(),
            floors: names.into(),
        })
    }

    /// Whether the domain is `floord`'s neighbour (`projects.example.com` beside
    /// `floor.example.com`). Pages there can set cookies for `example.com`, which Floor then
    /// gets too: fine for a company's own projects, not for strangers'.
    pub fn beside(&self, floord: &str) -> bool {
        floord
            .split_once('.')
            .is_some_and(|(_, parent)| parent.contains('.') && at_or_under(&self.domain, parent))
    }

    /// Whether projects' pages can use what belongs to `name`: passkeys made for it, say.
    pub fn reaches(&self, name: &str) -> bool {
        &*self.domain != "localhost" && at_or_under(&self.domain, name)
    }

    pub fn as_str(&self) -> &str {
        &self.domain
    }

    /// Where the project `slug` answers.
    pub fn address(&self, slug: &str) -> String {
        format!("{slug}.{}", self.domain)
    }

    /// The name whose one certificate covers every project's address. Browsers take no wildcard
    /// right under a top-level name, so projects on `localhost` get a certificate each.
    pub fn wildcard(&self) -> Option<String> {
        self.domain
            .contains('.')
            .then(|| format!("*.{}", self.domain))
    }

    /// Whether the project `slug` gets an address here: at `login.<domain>` it would pass for
    /// Floor itself, or be Floor.
    pub fn check_slug(&self, slug: &str) -> Result<()> {
        validate::free_slug(slug)?;
        if self.floors.iter().any(|own| own == slug) {
            return Err(Error::invalid(format!(
                "{} is Floor's own address; pick another name for the project",
                self.address(slug)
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
        let d = ProjectsDomain::new("Floor-Apps.example.", &floors, false).unwrap();
        assert_eq!(d.address("gate"), "gate.floor-apps.example");
        assert_eq!(d.wildcard().as_deref(), Some("*.floor-apps.example"));
        for own in [
            "usefloor.dev",
            "app.usefloor.dev",
            "x.app.usefloor.dev",
            "admin.floor.example",
        ] {
            assert!(ProjectsDomain::new(own, &floors, false).is_err(), "{own}");
        }
        // A name that only ends alike is another domain.
        assert!(ProjectsDomain::new("floor.dev", &floors, false).is_ok());
        assert!(!d.beside("app.usefloor.dev"));
        let beside =
            ProjectsDomain::new("projects.example.com", &["floor.example.com"], false).unwrap();
        assert!(beside.beside("floor.example.com"));
        assert!(!beside.beside("example.org"));
        assert!(ProjectsDomain::new("localhost", &["localhost"], false).is_ok());
        assert!(ProjectsDomain::new("not a domain", &floors, true).is_err());
    }

    #[test]
    fn trusted_projects_may_share_floors_domain() {
        let floors = ["my-floor.usefloor.dev", "ops.eu.usefloor.dev"];
        let d = ProjectsDomain::new("usefloor.dev", &floors, true).unwrap();
        assert_eq!(d.address("gate"), "gate.usefloor.dev");
        assert!(d.check_slug("gate").is_ok());
        // No project answers where Floor does, or above it.
        for own in ["my-floor", "eu", "login"] {
            assert!(d.check_slug(own).is_err(), "{own}");
        }
        assert!(d.beside(floors[0]));
        // Floor's own hostname, and anything under it, stays Floor's.
        for own in ["my-floor.usefloor.dev", "x.my-floor.usefloor.dev"] {
            assert!(ProjectsDomain::new(own, &floors, true).is_err(), "{own}");
        }
    }

    #[test]
    fn what_projects_pages_can_use() {
        let d = ProjectsDomain::new("usefloor.dev", &["app.usefloor.dev"], true).unwrap();
        assert!(d.reaches("usefloor.dev"));
        assert!(!d.reaches("app.usefloor.dev"));
        let beside = ProjectsDomain::new("projects.example.com", &[], false).unwrap();
        assert!(beside.reaches("example.com"));
        assert!(!beside.reaches("example.org"));
        let local = ProjectsDomain::new("localhost", &[], false).unwrap();
        assert!(!local.reaches("localhost"));
    }

    #[test]
    fn some_names_are_floors() {
        let d = ProjectsDomain::new("localhost", &[], false).unwrap();
        assert!(d.check_slug("login").is_err());
        assert!(d.check_slug("gate").is_ok());
    }
}
