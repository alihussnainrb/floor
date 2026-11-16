//! Sign-in clients: the apps of a project that use Floor for sign-in (`web`, `native`) or call
//! with their own identity (`service`).

use floor::api::{ClientKind, CreateClient, CreatedClient, OidcClient};
use floor_core::{Error, Result, projects};
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{tokens, validate};

pub const SECRET_PREFIX: &str = "flcs_";

#[derive(sqlx::FromRow)]
struct ClientRow {
    id: Uuid,
    client_id: String,
    name: String,
    kind: String,
    redirect_uris: Vec<String>,
    post_logout_redirect_uris: Vec<String>,
    has_secret: bool,
    created_at: OffsetDateTime,
    secret_rotated_at: Option<OffsetDateTime>,
}

pub(crate) fn parse_kind(s: &str) -> ClientKind {
    match s {
        "native" => ClientKind::Native,
        "service" => ClientKind::Service,
        _ => ClientKind::Web,
    }
}

fn kind_str(k: ClientKind) -> &'static str {
    match k {
        ClientKind::Web => "web",
        ClientKind::Native => "native",
        ClientKind::Service => "service",
    }
}

impl From<ClientRow> for OidcClient {
    fn from(r: ClientRow) -> Self {
        Self {
            id: r.id,
            client_id: r.client_id,
            name: r.name,
            kind: parse_kind(&r.kind),
            redirect_uris: r.redirect_uris,
            post_logout_redirect_uris: r.post_logout_redirect_uris,
            has_secret: r.has_secret,
            created_at: r.created_at,
            secret_rotated_at: r.secret_rotated_at,
        }
    }
}

macro_rules! select_clients {
    ($tail:literal) => {
        concat!(
            "SELECT id, client_id, name, kind, redirect_uris, post_logout_redirect_uris,
                    secret_hash IS NOT NULL AS has_secret, created_at, secret_rotated_at
             FROM identity.oidc_clients ",
            $tail
        )
    };
}

pub async fn list(db: &PgPool, project_slug: &str) -> Result<Vec<OidcClient>> {
    let project_id = projects::id_for_slug(db, project_slug).await?;
    let rows: Vec<ClientRow> =
        sqlx::query_as(select_clients!("WHERE project_id = $1 ORDER BY client_id"))
            .bind(project_id)
            .fetch_all(db)
            .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}

async fn get(db: &PgPool, project_id: Uuid, client_id: &str) -> Result<OidcClient> {
    let row: Option<ClientRow> =
        sqlx::query_as(select_clients!("WHERE project_id = $1 AND client_id = $2"))
            .bind(project_id)
            .bind(client_id)
            .fetch_optional(db)
            .await?;
    row.map(Into::into)
        .ok_or_else(|| Error::not_found(format!("client {client_id:?} not found in this project")))
}

fn new_secret() -> anyhow::Result<String> {
    tokens::generate(SECRET_PREFIX)
}

pub async fn create(db: &PgPool, project_slug: &str, input: CreateClient) -> Result<CreatedClient> {
    validate::client_id(&input.client_id)?;
    validate::person_name(&input.name)?;
    match input.kind {
        ClientKind::Web | ClientKind::Native if input.redirect_uris.is_empty() => {
            return Err(Error::invalid("add at least one redirect URI"));
        }
        ClientKind::Service if !input.redirect_uris.is_empty() => {
            return Err(Error::invalid("service clients don't use redirect URIs"));
        }
        _ => {}
    }
    for uri in input
        .redirect_uris
        .iter()
        .chain(&input.post_logout_redirect_uris)
    {
        validate::redirect_uri(uri, input.kind)?;
    }
    let project_id = projects::id_for_slug(db, project_slug).await?;
    let secret = match input.kind {
        ClientKind::Service => Some(new_secret()?),
        _ => None,
    };
    sqlx::query(
        "INSERT INTO identity.oidc_clients
            (id, project_id, client_id, name, kind, redirect_uris, post_logout_redirect_uris,
             secret_hash, secret_rotated_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, CASE WHEN $8 IS NULL THEN NULL ELSE now() END)",
    )
    .bind(Uuid::now_v7())
    .bind(project_id)
    .bind(&input.client_id)
    .bind(input.name.trim())
    .bind(kind_str(input.kind))
    .bind(&input.redirect_uris)
    .bind(&input.post_logout_redirect_uris)
    .bind(secret.as_deref().map(tokens::hash))
    .execute(db)
    .await
    .map_err(
        |e| match e.as_database_error().and_then(|d| d.constraint()) {
            Some("oidc_clients_client_id_key") => {
                Error::conflict("a client with this ID already exists (client IDs are global)")
            }
            _ => e.into(),
        },
    )?;
    tracing::info!(project = %project_slug, client = %input.client_id, "sign-in client created");
    Ok(CreatedClient {
        client: get(db, project_id, &input.client_id).await?,
        secret,
    })
}

pub async fn delete(db: &PgPool, project_slug: &str, client_id: &str) -> Result<()> {
    let project_id = projects::id_for_slug(db, project_slug).await?;
    let done =
        sqlx::query("DELETE FROM identity.oidc_clients WHERE project_id = $1 AND client_id = $2")
            .bind(project_id)
            .bind(client_id)
            .execute(db)
            .await?;
    if done.rows_affected() == 0 {
        return Err(Error::not_found(format!(
            "client {client_id:?} not found in this project"
        )));
    }
    Ok(())
}

pub async fn rotate_secret(db: &PgPool, project_slug: &str, client_id: &str) -> Result<String> {
    let project_id = projects::id_for_slug(db, project_slug).await?;
    let client = get(db, project_id, client_id).await?;
    if client.kind != ClientKind::Service {
        return Err(Error::invalid(
            "only service clients have secrets; web and native clients use PKCE",
        ));
    }
    let secret = new_secret()?;
    sqlx::query(
        "UPDATE identity.oidc_clients SET secret_hash = $3, secret_rotated_at = now()
         WHERE project_id = $1 AND client_id = $2",
    )
    .bind(project_id)
    .bind(client_id)
    .bind(tokens::hash(&secret))
    .execute(db)
    .await?;
    tracing::info!(project = %project_slug, client = %client_id, "client secret rotated");
    Ok(secret)
}

/// Everything the OIDC endpoints need about a client.
#[derive(Debug, Clone, sqlx::FromRow)]
pub(crate) struct ClientRecord {
    pub id: Uuid,
    /// None for a platform client (an AI tool signing in to Floor itself).
    pub project_id: Option<Uuid>,
    pub project_slug: Option<String>,
    pub project_name: Option<String>,
    pub client_id: String,
    pub name: String,
    pub kind: String,
    pub redirect_uris: Vec<String>,
    pub post_logout_redirect_uris: Vec<String>,
    pub secret_hash: Option<Vec<u8>>,
}

pub(crate) async fn find(db: &PgPool, client_id: &str) -> Result<Option<ClientRecord>> {
    Ok(sqlx::query_as(
        "SELECT c.id, c.project_id, p.slug AS project_slug, p.name AS project_name, c.client_id,
                c.name, c.kind, c.redirect_uris, c.post_logout_redirect_uris, c.secret_hash
         FROM identity.oidc_clients c LEFT JOIN core.projects p ON p.id = c.project_id
         WHERE c.client_id = $1",
    )
    .bind(client_id)
    .fetch_optional(db)
    .await?)
}

pub(crate) async fn find_by_id(db: &PgPool, id: Uuid) -> Result<Option<ClientRecord>> {
    Ok(sqlx::query_as(
        "SELECT c.id, c.project_id, p.slug AS project_slug, p.name AS project_name, c.client_id,
                c.name, c.kind, c.redirect_uris, c.post_logout_redirect_uris, c.secret_hash
         FROM identity.oidc_clients c LEFT JOIN core.projects p ON p.id = c.project_id
         WHERE c.id = $1",
    )
    .bind(id)
    .fetch_optional(db)
    .await?)
}
