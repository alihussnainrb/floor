//! GitHub repositories linked to a project: their CI may trade an OIDC token for a deploy token.
//! A repository can deploy several environments, one per branch: `main` to `sac`, `staging`
//! to `sac-staging`.

use floor::api::{LinkRepo, LinkedRepo};
use floor_core::{Error, Result, projects};
use time::OffsetDateTime;

use crate::DeploysState;

fn check_repo(r: &str) -> Result<String> {
    let r = r.trim().trim_end_matches(".git").to_ascii_lowercase();
    let ok = r.split('/').count() == 2
        && r.split('/').all(|p| {
            !p.is_empty()
                && p.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        });
    if ok {
        Ok(r)
    } else {
        Err(Error::invalid(
            "repository is owner/name, e.g. acme/dashboard",
        ))
    }
}

/// Whether `repository` is linked to a project of the team that owns `slug` already.
pub async fn team_has(s: &DeploysState, slug: &str, repository: &str) -> Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (
           SELECT 1 FROM deploys.repos r JOIN core.projects p ON p.id = r.project_id
            WHERE lower(r.repository) = lower($2)
              AND p.org_id = (SELECT org_id FROM core.projects WHERE slug = $1))",
    )
    .bind(slug)
    .bind(repository.trim())
    .fetch_one(&s.db)
    .await?)
}

/// Whether `slug` is Floor's own team's project: what Floor's GitHub App reads is theirs to link.
pub async fn is_floors(s: &DeploysState, slug: &str) -> Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (
           SELECT 1 FROM core.projects p JOIN identity.orgs o ON o.id = p.org_id
            WHERE p.slug = $1 AND o.slug = 'floor')",
    )
    .bind(slug)
    .fetch_one(&s.db)
    .await?)
}

pub async fn link(s: &DeploysState, slug: &str, input: LinkRepo) -> Result<LinkedRepo> {
    let repository = check_repo(&input.repository)?;
    let branch = input.production_branch.trim();
    if branch.is_empty() || branch.contains(char::is_whitespace) {
        return Err(Error::invalid(
            "production_branch is a branch name, e.g. main",
        ));
    }
    let project_id = projects::id_for_slug(&s.db, slug).await?;
    // Only repositories built for Floor deploy here.
    crate::github::check_floor_repo(s, &repository, branch).await?;
    let row: Option<(OffsetDateTime,)> = sqlx::query_as(
        "INSERT INTO deploys.repos (project_id, repository, production_branch) VALUES ($1, $2, $3)
         ON CONFLICT (project_id, repository) DO UPDATE SET production_branch = $3
         RETURNING created_at",
    )
    .bind(project_id)
    .bind(&repository)
    .bind(branch)
    .fetch_optional(&s.db)
    .await
    .map_err(|e| match &e {
        sqlx::Error::Database(d) if d.is_unique_violation() => Error::conflict(format!(
            "{repository}'s {branch} branch already deploys to another environment"
        )),
        _ => e.into(),
    })?;
    let (created_at,) = row.ok_or_else(|| Error::conflict("link failed"))?;
    Ok(LinkedRepo {
        project: slug.into(),
        repository,
        production_branch: branch.into(),
        app_installed: s.github.as_ref().map(|_| false),
        created_at,
    })
}

pub async fn unlink(s: &DeploysState, slug: &str, repository: &str) -> Result<()> {
    let project_id = projects::id_for_slug(&s.db, slug).await?;
    let n = sqlx::query("DELETE FROM deploys.repos WHERE project_id = $1 AND repository = $2")
        .bind(project_id)
        .bind(repository.to_ascii_lowercase())
        .execute(&s.db)
        .await?
        .rows_affected();
    if n == 0 {
        return Err(Error::not_found(
            "that repository isn't linked to this project",
        ));
    }
    Ok(())
}

pub async fn list(s: &DeploysState, slug: Option<&str>) -> Result<Vec<LinkedRepo>> {
    let rows: Vec<(String, String, String, bool, OffsetDateTime)> = sqlx::query_as(
        "SELECT p.slug, r.repository, r.production_branch, r.installation_id IS NOT NULL,
                r.created_at
           FROM deploys.repos r JOIN core.projects p ON p.id = r.project_id
          WHERE $1::text IS NULL OR p.slug = $1 ORDER BY p.slug, r.repository",
    )
    .bind(slug)
    .fetch_all(&s.db)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(project, repository, production_branch, installed, created_at)| LinkedRepo {
                project,
                repository,
                production_branch,
                app_installed: s.github.as_ref().map(|_| installed),
                created_at,
            },
        )
        .collect())
}

/// Where a repository deploys: `(project, branch, the project's own project)` for each branch
/// linked, e.g. `[("sac", "main", "sac"), ("sac-staging", "staging", "sac")]`.
pub async fn lookup(s: &DeploysState, repository: &str) -> Result<Vec<(String, String, String)>> {
    Ok(sqlx::query_as(
        "SELECT p.slug, r.production_branch, coalesce(pp.slug, p.slug)
           FROM deploys.repos r
           JOIN core.projects p ON p.id = r.project_id
           LEFT JOIN core.projects pp ON pp.id = p.parent_id
          WHERE r.repository = $1
          ORDER BY p.slug",
    )
    .bind(repository.to_ascii_lowercase())
    .fetch_all(&s.db)
    .await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repo_names() {
        assert_eq!(check_repo("Acme/Dashboard.git").unwrap(), "acme/dashboard");
        assert!(check_repo("acme").is_err());
        assert!(check_repo("a/b/c").is_err());
    }
}
