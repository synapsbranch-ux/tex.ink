//! The TeX Live package catalog: search for the package manager and the
//! "which package provides this file?" lookup behind missing-package hints.

use axum::extract::{Path, Query, State};
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use utoipa::IntoParams;

use texink_contracts::ApiError;
use texink_db::tex_packages::TexPackageInfo;

use crate::{ApiContext, CurrentUser};

pub fn router() -> Router<ApiContext> {
    Router::new()
        .route("/tex-packages", get(search_packages))
        .route("/tex-packages/providing", get(providing))
        .route("/tex-packages/{name}", get(get_package))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SearchQuery {
    /// Words to look for in names and descriptions, or a `\usepackage` name.
    pub q: String,
    /// At most this many results (1 to 100, default 20).
    pub limit: Option<i64>,
}

/// Search the TeX Live packages available to compiles.
#[utoipa::path(get, path = "/api/v1/tex-packages", tag = "packages",
    security(("bearer" = [])), params(SearchQuery),
    responses((status = 200, body = [TexPackageInfo])))]
pub async fn search_packages(
    State(ctx): State<ApiContext>,
    CurrentUser(_principal): CurrentUser,
    Query(q): Query<SearchQuery>,
) -> Result<Json<Vec<TexPackageInfo>>, ApiError> {
    let query: String = q.q.chars().take(100).collect();
    Ok(Json(
        ctx.db
            .tex_packages()
            .search(&query, q.limit.unwrap_or(20))
            .await?,
    ))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ProvidingQuery {
    /// A file TeX looked for, such as `tikz-cd.sty`.
    pub file: String,
}

/// Packages that provide a file, such as the `.sty` a compile could not find.
#[utoipa::path(get, path = "/api/v1/tex-packages/providing", tag = "packages",
    security(("bearer" = [])), params(ProvidingQuery),
    responses((status = 200, body = [TexPackageInfo])))]
pub async fn providing(
    State(ctx): State<ApiContext>,
    CurrentUser(_principal): CurrentUser,
    Query(q): Query<ProvidingQuery>,
) -> Result<Json<Vec<TexPackageInfo>>, ApiError> {
    let file = q.file.rsplit('/').next().unwrap_or("").trim();
    if file.is_empty() || file.len() > 200 {
        return Ok(Json(Vec::new()));
    }
    Ok(Json(ctx.db.tex_packages().providing(file).await?))
}

/// One package with its description.
#[utoipa::path(get, path = "/api/v1/tex-packages/{name}", tag = "packages",
    security(("bearer" = [])), params(("name" = String, Path)),
    responses((status = 200, body = TexPackageInfo), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn get_package(
    State(ctx): State<ApiContext>,
    CurrentUser(_principal): CurrentUser,
    Path(name): Path<String>,
) -> Result<Json<TexPackageInfo>, ApiError> {
    ctx.db
        .tex_packages()
        .get(&name)
        .await?
        .map(Json)
        .ok_or_else(|| ApiError::not_found("package"))
}
