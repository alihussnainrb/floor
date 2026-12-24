//! Variables a project's apps get as environment variables, per environment: `production`,
//! `preview`, or `all`. Sealed under the master key; secret ones are never shown again.
//! Previews never get production values.

use floor::api::{BuildVariable, DeployVariable};
use floor_core::crypto::Sealed;
use floor_core::{Error, Result, projects};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{DeploysState, functions};

fn check_env(e: &str) -> Result<()> {
    if matches!(e, "production" | "preview" | "all") {
        Ok(())
    } else {
        Err(Error::invalid("environment is production, preview or all"))
    }
}

fn aad_name(environment: &str, name: &str) -> String {
    format!("deploy:{environment}:{name}")
}

/// What every app gets from Floor, whatever its variables say.
const SET_BY_FLOOR: [&str; 4] = [
    "FLOOR_URL",
    "FLOOR_PROJECT",
    "FLOOR_ENVIRONMENT",
    "FLOOR_DEPLOYMENT",
];

/// The names that start with `FLOOR_` and are a project's to set: the service client an app calls
/// Floor's API with, and the framework's own settings.
const YOURS: [&str; 5] = [
    "FLOOR_CLIENT_ID",
    "FLOOR_CLIENT_SECRET",
    "FLOOR_LOG",
    "FLOOR_LOG_FORMAT",
    "FLOOR_DB_POOL",
];

pub async fn put(
    s: &DeploysState,
    slug: &str,
    environment: &str,
    name: &str,
    value: &str,
    secret: bool,
) -> Result<DeployVariable> {
    check_env(environment)?;
    let ok = !name.is_empty()
        && name.len() <= 64
        && name.starts_with(|c: char| c.is_ascii_uppercase() || c == '_')
        && name
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
    if !ok {
        return Err(Error::invalid(
            "variable names are UPPER_CASE letters, digits and underscores",
        ));
    }
    if name == "PORT" || SET_BY_FLOOR.contains(&name) {
        return Err(Error::invalid(format!("{name} is set by Floor")));
    }
    if name.starts_with("FLOOR_") && !YOURS.contains(&name) {
        return Err(Error::invalid(format!(
            "names that start with FLOOR_ are Floor's own, except {}",
            YOURS.join(", ")
        )));
    }
    if value.len() > 32 * 1024 {
        return Err(Error::invalid("a value is at most 32 KB"));
    }
    let project_id = projects::id_for_slug(&s.db, slug).await?;
    let sealed = s
        .secrets
        .seal(project_id, &aad_name(environment, name), value.as_bytes())
        .map_err(Error::Internal)?;
    let at: OffsetDateTime = sqlx::query_scalar(
        "INSERT INTO deploys.variables (project_id, environment, name, sealed, key_id, secret)
         VALUES ($1, $2, $3, $4, $5, $6)
         ON CONFLICT (project_id, environment, name) DO UPDATE
            SET sealed = $4, key_id = $5, secret = $6, updated_at = now()
         RETURNING updated_at",
    )
    .bind(project_id)
    .bind(environment)
    .bind(name)
    .bind(&sealed.bytes)
    .bind(sealed.key_id)
    .bind(secret)
    .fetch_one(&s.db)
    .await?;
    functions::changed(s, slug);
    Ok(DeployVariable {
        environment: environment.into(),
        name: name.into(),
        secret,
        value: (!secret).then(|| value.to_owned()),
        updated_at: at,
    })
}

type Row = (String, String, Vec<u8>, i16, bool, OffsetDateTime);

async fn rows(s: &DeploysState, project_id: Uuid) -> Result<Vec<Row>> {
    Ok(sqlx::query_as(
        "SELECT environment, name, sealed, key_id, secret, updated_at FROM deploys.variables
          WHERE project_id = $1 ORDER BY name, environment",
    )
    .bind(project_id)
    .fetch_all(&s.db)
    .await?)
}

fn open(s: &DeploysState, project_id: Uuid, r: &Row) -> Result<String> {
    let bytes = s
        .secrets
        .open(
            project_id,
            &aad_name(&r.0, &r.1),
            &Sealed {
                key_id: r.3,
                bytes: r.2.clone(),
            },
        )
        .map_err(Error::Internal)?;
    String::from_utf8(bytes).map_err(|e| Error::Internal(e.into()))
}

pub async fn list(s: &DeploysState, slug: &str) -> Result<Vec<DeployVariable>> {
    let project_id = projects::id_for_slug(&s.db, slug).await?;
    rows(s, project_id)
        .await?
        .iter()
        .map(|r| {
            Ok(DeployVariable {
                environment: r.0.clone(),
                name: r.1.clone(),
                secret: r.4,
                value: if r.4 {
                    None
                } else {
                    Some(open(s, project_id, r)?)
                },
                updated_at: r.5,
            })
        })
        .collect()
}

pub async fn delete(s: &DeploysState, slug: &str, environment: &str, name: &str) -> Result<()> {
    let project_id = projects::id_for_slug(&s.db, slug).await?;
    let n = sqlx::query(
        "DELETE FROM deploys.variables WHERE project_id = $1 AND environment = $2 AND name = $3",
    )
    .bind(project_id)
    .bind(environment)
    .bind(name)
    .execute(&s.db)
    .await?
    .rows_affected();
    if n == 0 {
        return Err(Error::not_found("no such variable"));
    }
    functions::changed(s, slug);
    Ok(())
}

/// What an app in `environment` gets: `all` values, overridden by the environment's own.
pub async fn resolve(
    s: &DeploysState,
    project_id: Uuid,
    environment: &str,
) -> Result<Vec<(String, String)>> {
    let mut out = std::collections::BTreeMap::new();
    let all = rows(s, project_id).await?;
    for pass in ["all", environment] {
        for r in all.iter().filter(|r| r.0 == pass) {
            out.insert(r.1.clone(), open(s, project_id, r)?);
        }
    }
    Ok(out.into_iter().collect())
}

/// What a CI build of `slug` gets: the variables its apps get, each marked secret or not, plus
/// `FLOOR_PROJECT` and `FLOOR_ENVIRONMENT`. So a repo needs no variable of its own in GitHub.
pub async fn build_env(s: &DeploysState, slug: &str) -> Result<Vec<BuildVariable>> {
    let (project_id, environment): (Uuid, String) =
        sqlx::query_as("SELECT id, environment FROM core.projects WHERE slug = $1")
            .bind(slug)
            .fetch_optional(&s.db)
            .await?
            .ok_or_else(|| Error::not_found(format!("no project {slug}")))?;
    let mut out: std::collections::BTreeMap<String, BuildVariable> = Default::default();
    let all = rows(s, project_id).await?;
    for pass in ["all", "production"] {
        for r in all.iter().filter(|r| r.0 == pass) {
            out.insert(
                r.1.clone(),
                BuildVariable {
                    name: r.1.clone(),
                    value: open(s, project_id, r)?,
                    secret: r.4,
                },
            );
        }
    }
    for (name, value) in [
        ("FLOOR_PROJECT", slug.to_owned()),
        ("FLOOR_ENVIRONMENT", environment),
    ] {
        out.insert(
            name.to_owned(),
            BuildVariable {
                name: name.to_owned(),
                value,
                secret: false,
            },
        );
    }
    Ok(out.into_values().collect())
}
