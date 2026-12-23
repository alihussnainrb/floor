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
    /// `public` and `admin` are the hostnames people reach Floor itself at, when they're names.
    /// The domain can't be one of them, nor above or below one: a project could take a name of
    /// Floor's, or set cookies on it. When every project is `trusted`, it can be `public` itself
    /// (`gate.app.usefloor.dev` for a Floor at `app.usefloor.dev`) or above either; no project
    /// gets a name that leads to Floor. Only `localhost` may be both, in development.
    pub fn new(
        domain: &str,
        public: Option<&str>,
        admin: Option<&str>,
        trusted: bool,
    ) -> Result<Self> {
        let domain = domain.trim().trim_end_matches('.').to_ascii_lowercase();
        if domain == "localhost" {
            return Ok(Self {
                domain: domain.into(),
                floors: Arc::default(),
            });
        }
        validate::hostname(&domain)?;
        let floors = || public.into_iter().chain(admin);
        // Never the admin panel's hostname, nor a name under either.
        let under_public = public.filter(|own| domain != *own && at_or_under(&domain, own));
        let under_admin = admin.filter(|own| at_or_under(&domain, own));
        if let Some(own) = under_public.or(under_admin) {
            return Err(Error::invalid(format!(
                "projects_domain {domain:?} is Floor's own ({own}): give projects a domain of \
                 their own"
            )));
        }
        // `public` itself, or above either: only while every project is trusted.
        if !trusted && let Some(own) = floors().find(|own| at_or_under(own, &domain)) {
            return Err(Error::invalid(format!(
                "projects_domain {domain:?} is Floor's own ({own}): give projects a domain of \
                 their own, or set trusted_projects if every project on this Floor belongs to \
                 people you trust"
            )));
        }
        Ok(Self {
            domain: domain.into(),
            floors: Arc::default(),
        }
        .keeping(floors()))
    }

    /// Keep these hostnames of Floor's from projects (`files.app.usefloor.dev`, where stored
    /// files are), when they're under the domain.
    pub fn keeping<'a>(self, hostnames: impl IntoIterator<Item = &'a str>) -> Self {
        let names = hostnames.into_iter().filter_map(|h| {
            let under = h.strip_suffix(&*self.domain)?.strip_suffix('.')?;
            under.rsplit('.').next().map(str::to_owned)
        });
        Self {
            floors: self.floors.iter().cloned().chain(names).collect(),
            domain: self.domain.clone(),
        }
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
        let new = |domain: &str, trusted: bool| {
            let (public, admin) = ("app.usefloor.dev", "admin.floor.example");
            ProjectsDomain::new(domain, Some(public), Some(admin), trusted)
        };
        let d = new("Floor-Apps.example.", false).unwrap();
        assert_eq!(d.address("gate"), "gate.floor-apps.example");
        assert_eq!(d.wildcard().as_deref(), Some("*.floor-apps.example"));
        for own in [
            "usefloor.dev",
            "app.usefloor.dev",
            "x.app.usefloor.dev",
            "admin.floor.example",
        ] {
            assert!(new(own, false).is_err(), "{own}");
        }
        // A name that only ends alike is another domain.
        assert!(new("floor.dev", false).is_ok());
        assert!(!d.beside("app.usefloor.dev"));
        let beside = ProjectsDomain::new(
            "projects.example.com",
            Some("floor.example.com"),
            None,
            false,
        )
        .unwrap();
        assert!(beside.beside("floor.example.com"));
        assert!(!beside.beside("example.org"));
        assert!(ProjectsDomain::new("localhost", Some("localhost"), None, false).is_ok());
        assert!(new("not a domain", true).is_err());
    }

    #[test]
    fn trusted_projects_may_share_floors_domain() {
        let (public, admin) = ("my-floor.usefloor.dev", "ops.eu.usefloor.dev");
        let new = |domain: &str| ProjectsDomain::new(domain, Some(public), Some(admin), true);
        let d = new("usefloor.dev").unwrap();
        assert_eq!(d.address("gate"), "gate.usefloor.dev");
        assert!(d.check_slug("gate").is_ok());
        // No project answers where Floor does, or above it.
        for own in ["my-floor", "eu", "login"] {
            assert!(d.check_slug(own).is_err(), "{own}");
        }
        assert!(d.beside(public));
        // The admin panel's hostname, and anything under either, stays Floor's.
        for own in [admin, "x.ops.eu.usefloor.dev", "x.my-floor.usefloor.dev"] {
            assert!(new(own).is_err(), "{own}");
        }
    }

    #[test]
    fn trusted_projects_may_be_under_floors_own_hostname() {
        let (public, admin) = ("app.usefloor.dev", "ops.app.usefloor.dev");
        let new = |trusted| ProjectsDomain::new(public, Some(public), Some(admin), trusted);
        // The refusal says how to allow it.
        let why = new(false).unwrap_err().to_string();
        assert!(why.contains("trusted_projects"), "{why}");
        let d = new(true).unwrap();
        assert_eq!(d.address("gate"), "gate.app.usefloor.dev");
        assert_eq!(d.wildcard().as_deref(), Some("*.app.usefloor.dev"));
        assert!(d.check_slug("ops").is_err());
        // One hostname for both: the admin panel's stays Floor's.
        assert!(ProjectsDomain::new(public, Some(public), Some(public), true).is_err());
        assert!(ProjectsDomain::new(public, Some(public), Some("usefloor.dev"), true).is_err());
    }

    #[test]
    fn floors_other_hostnames_are_kept() {
        let d = ProjectsDomain::new("app.usefloor.dev", Some("app.usefloor.dev"), None, true)
            .unwrap()
            .keeping(["store.app.usefloor.dev", "gate.example.com"]);
        assert!(d.check_slug("store").is_err());
        assert!(d.check_slug("gate").is_ok());
    }

    #[test]
    fn what_projects_pages_can_use() {
        let d = ProjectsDomain::new("usefloor.dev", Some("app.usefloor.dev"), None, true).unwrap();
        assert!(d.reaches("usefloor.dev"));
        assert!(!d.reaches("app.usefloor.dev"));
        let beside = ProjectsDomain::new("projects.example.com", None, None, false).unwrap();
        assert!(beside.reaches("example.com"));
        assert!(!beside.reaches("example.org"));
        let local = ProjectsDomain::new("localhost", None, None, false).unwrap();
        assert!(!local.reaches("localhost"));
    }

    #[test]
    fn some_names_are_floors() {
        let d = ProjectsDomain::new("localhost", None, None, false).unwrap();
        assert!(d.check_slug("login").is_err());
        assert!(d.check_slug("gate").is_ok());
    }
}
