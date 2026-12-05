//! The console's routes, mounted by floord under `/v1`, for operators only. The downloads
//! themselves are [`registries`], at the root (`/packages/binaries/`, `/install.sh`).

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use floor::api::{Package, PackageDetail, SetYanked};
use floor_core::Result;

use crate::PackagesState;

/// The binaries with the floor CLI's installers: public downloads, operators publish.
pub fn registries(state: PackagesState) -> Router {
    crate::binaries::router(state)
}

pub fn operator_router(state: PackagesState) -> Router {
    Router::new()
        .route("/packages", get(list))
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
