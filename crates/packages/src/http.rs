//! The console's routes, mounted by floord under `/v1`, for operators only. The registries
//! themselves are [`registries`], at the root (`/packages/cargo/`, `/packages/npm/`,
//! `/packages/binaries/`).

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use floor::api::{Package, PackageDetail, SetYanked};
use floor_core::Result;

use crate::PackagesState;

/// Cargo's and npm's registries, which check tokens themselves (Cargo sends its token without
/// `Bearer`), and the binaries with the floor CLI's installers (public downloads).
pub fn registries(state: PackagesState) -> Router {
    crate::cargo::router(state.clone())
        .merge(crate::npm::router(state.clone()))
        .merge(crate::binaries::router(state))
}

pub fn operator_router(state: PackagesState) -> Router {
    Router::new()
        .route("/packages", get(list))
        // npm names have a slash (`@usefloor/sdk`): sent as `@usefloor%2Fsdk`.
        .route("/packages/{registry}/{name}", get(detail).delete(remove))
        .route(
            "/packages/{registry}/{name}/versions/{version}/yank",
            post(yank),
        )
        .with_state(state)
}

async fn list(State(s): State<PackagesState>) -> Result<Json<Vec<Package>>> {
    Ok(Json(crate::list(&s).await?))
}

async fn detail(
    State(s): State<PackagesState>,
    Path((registry, name)): Path<(String, String)>,
) -> Result<Json<PackageDetail>> {
    Ok(Json(crate::detail(&s, &registry, &name).await?))
}

/// Removes the package with all its versions and files (the audit log keeps who did it).
async fn remove(
    State(s): State<PackagesState>,
    Path((registry, name)): Path<(String, String)>,
) -> Result<StatusCode> {
    let registry = crate::parse_registry(&registry)?;
    crate::delete(&s, registry, &name).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn yank(
    State(s): State<PackagesState>,
    Path((registry, name, version)): Path<(String, String, String)>,
    Json(body): Json<SetYanked>,
) -> Result<StatusCode> {
    let registry = crate::parse_registry(&registry)?;
    crate::set_yanked(&s, registry, &name, &version, body.yanked).await?;
    Ok(StatusCode::NO_CONTENT)
}
