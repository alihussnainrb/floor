//! Limits on records: `user(own)` in `permissions.rs` lets a role do something only to its own
//! records. A handler takes the caller's [`Limit`] and applies it to what it reads and writes:
//!
//! ```ignore
//! // permissions.rs
//! floor::permissions! {
//!     vehicles: { read: [admin, guard, user(own)], edit: [admin, user(own)] },
//!     members: { manage: [admin, group_admin(group)] };
//!     group = groups_of,
//! }
//!
//! /// The groups this person runs, for `group`.
//! async fn groups_of(cx: floor::Cx) -> floor::Result<Vec<String>> { … }
//!
//! // api/vehicles/[id].rs
//! #[patch(can = "vehicles:edit")]
//! pub async fn patch(cx: Cx, limit: Limit, Path(id): Path<Uuid>, Json(e): Json<Edit>) -> Result<NoContent> {
//!     let vehicle = load(&cx, id).await?;
//!     limit.check(&vehicle)?;
//!     …
//! }
//! ```

use std::collections::BTreeMap;
use std::sync::Arc;

use crate::handler::{BoxFuture, FromRequest, Request};
use crate::{Cx, Error, Result};

/// A record a [`Limit`] can be checked against: which key it has for each limit.
///
/// ```ignore
/// impl Limited for Vehicle {
///     fn limit_key(&self, limit: &str) -> Option<String> {
///         match limit {
///             "own" => Some(self.owner_id.to_string()),
///             "group" => self.group_id.map(|g| g.to_string()),
///             _ => None,
///         }
///     }
/// }
/// ```
pub trait Limited {
    /// Who or what the record belongs to, as `limit` counts it: for `own` the owner's user id.
    /// `None`: it's outside that limit.
    fn limit_key(&self, limit: &str) -> Option<String>;
}

/// Which records the caller may use a permission on: all of them, or those inside the limits
/// `permissions.rs` gives their role. A route with `can = "…"` takes it as an argument;
/// elsewhere it's [`Cx::limit`].
#[derive(Debug, Clone)]
pub struct Limit {
    permission: String,
    /// `None`: every record.
    keys: Option<BTreeMap<String, Vec<String>>>,
}

impl Limit {
    /// Whether the caller may use it on every record.
    pub fn all(&self) -> bool {
        self.keys.is_none()
    }

    /// The keys the caller has in `limit`, for a query; none when it isn't one of theirs. In
    /// SQL, every limit goes beside [`Limit::all`], so nobody sees more than they may:
    ///
    /// ```ignore
    /// sqlx::query_as("select * from vehicles where $1 or owner_id = any($2::uuid[])")
    ///     .bind(limit.all())
    ///     .bind(limit.keys("own"))
    /// ```
    pub fn keys(&self, limit: &str) -> Vec<String> {
        self.keys
            .as_ref()
            .and_then(|k| k.get(limit))
            .cloned()
            .unwrap_or_default()
    }

    /// Whether `record` is one the caller may use it on: inside any of their limits.
    pub fn allows(&self, record: &impl Limited) -> bool {
        let Some(keys) = &self.keys else {
            return true;
        };
        keys.iter().any(|(limit, mine)| {
            record
                .limit_key(limit)
                .is_some_and(|k| !k.is_empty() && mine.contains(&k))
        })
    }

    /// 403 unless `record` is one the caller may use it on.
    pub fn check(&self, record: &impl Limited) -> Result<()> {
        if self.allows(record) {
            Ok(())
        } else {
            Err(Error::forbidden(format!(
                "this one is outside your {} permission",
                self.permission
            )))
        }
    }
}

impl FromRequest for Limit {
    const LIMIT: bool = true;

    fn from_request(_req: &Request) -> Result<Self> {
        Err(Error::Internal(anyhow::anyhow!(
            "a Limit comes with the caller, not the request"
        )))
    }

    fn from_call(cx: &Cx, _req: &Request) -> Result<Self> {
        cx.get::<RouteLimit>()
            .map(|l| l.0)
            .ok_or_else(|| Error::Internal(anyhow::anyhow!("this route has no `can` to limit")))
    }
}

/// The limit on the route's own permission, worked out before its handler runs.
#[derive(Clone)]
pub(crate) struct RouteLimit(pub Limit);

/// The keys a caller has in one limit: `group = groups_of`.
pub(crate) type LimitFn = Arc<dyn Fn(Cx) -> BoxFuture<Result<Vec<String>>> + Send + Sync>;

impl Cx {
    /// Which records the caller may use `resource:action` on; 403 when none. For a WebSocket,
    /// a `signed_in` route or a second permission; a route with `can` takes a [`Limit`].
    pub async fn limit(&self, permission: &str) -> Result<Limit> {
        let user = self.user()?;
        let limit = |keys| Limit {
            permission: permission.to_owned(),
            keys,
        };
        if self.can(permission) {
            return Ok(limit(None));
        }
        let names = self.shared.permissions.limits(&user.roles, permission);
        if names.is_empty() {
            return Err(Error::forbidden(format!(
                "you need the {permission} permission"
            )));
        }
        let mut keys = BTreeMap::new();
        for name in names {
            let mut mine = match self.shared.permissions.limit_fn(name) {
                Some(f) => f(self.clone()).await?,
                None if name == "own" => vec![user.sub.clone()],
                None => {
                    return Err(Error::Internal(anyhow::anyhow!(
                        "permissions.rs doesn't say what {name:?} is"
                    )));
                }
            };
            mine.retain(|k| !k.is_empty());
            keys.insert(name.to_owned(), mine);
        }
        Ok(limit(Some(keys)))
    }
}
