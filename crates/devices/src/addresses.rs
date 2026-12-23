//! Projects with devices get their address on Floor's domain (`[deploys] projects_domain`) even
//! when they were made before Floor had one and never deployed. Others get theirs when they're
//! made, or on their next deploy.

use floor_core::{Error, ProjectsDomain, Result, projects};
use sqlx::PgPool;

/// Give each project with devices its address, unless it has it, and note that Floor gave it.
/// Returns the ones given or noted now.
pub async fn give(db: &PgPool, domain: &ProjectsDomain) -> Result<Vec<String>> {
    let without: Vec<String> = sqlx::query_scalar(
        "SELECT v.slug FROM devices.projects v
          WHERE NOT EXISTS (SELECT 1 FROM core.project_hostnames h
                             WHERE h.project_id = v.id AND h.hostname = v.slug || '.' || $1
                               AND h.from_floor)
          ORDER BY v.slug",
    )
    .bind(domain.as_str())
    .fetch_all(db)
    .await?;
    let mut given = Vec::new();
    for slug in without {
        // A name that's Floor's own (`app`), or an address someone else has: that project's
        // devices go on using Floor's address.
        if domain.check_slug(&slug).is_err() {
            continue;
        }
        let claimed = match projects::get(db, &slug).await {
            Ok(p) => projects::claim_address(db, &p, domain).await,
            Err(e) => Err(e),
        };
        match claimed {
            Ok(address) => given.push(address),
            Err(e @ Error::Internal(_)) => return Err(e),
            Err(e) => tracing::debug!(project = %slug, error = %e, "no address for its devices"),
        }
    }
    Ok(given)
}
