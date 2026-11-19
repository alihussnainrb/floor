//! What a handler tells the audit log about its request, beyond what the route shows: put an
//! [`AuditNote`] on the response (`(Extension(note), Json(..))`) and the audit layer uses it.
//! For a create the route has no item yet (`POST /v1/projects`), and the registries' routes
//! (`PUT /packages/npm/{*path}`) say little about what was done.

/// Each field, when set, replaces what the audit layer worked out from the request.
#[derive(Debug, Clone, Default)]
pub struct AuditNote {
    /// Who did it, when the auth layer didn't say (a publish checked by the handler itself).
    pub actor: Option<String>,
    /// e.g. `packages.publish`.
    pub action: Option<String>,
    /// The project it belongs to, e.g. a project just created.
    pub project: Option<String>,
    /// What it changed, e.g. `npm · @inlights/floor 0.4.0`.
    pub target: Option<String>,
}

impl AuditNote {
    pub fn project(slug: impl Into<String>) -> Self {
        Self {
            project: Some(slug.into()),
            ..Self::default()
        }
    }

    pub fn target(target: impl Into<String>) -> Self {
        Self {
            target: Some(target.into()),
            ..Self::default()
        }
    }
}
