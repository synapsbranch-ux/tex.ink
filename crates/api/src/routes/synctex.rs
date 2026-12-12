//! SyncTeX jumps between a compile's PDF and the project sources.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use axum::extract::{Path, Query, State};
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use texink_contracts::{ApiError, ErrorCode};
use texink_db::compiles::ManifestEntry;
use texink_storage::OutputKind;
use texink_synctex::{Rect, Synctex};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::routes::projects::member_project;
use crate::{ApiContext, CurrentUser};

/// Parsed SyncTeX files of recent compiles, so a burst of clicks parses
/// once.
#[derive(Clone, Default)]
pub struct SynctexCache {
    entries: Arc<Mutex<Recent>>,
}

/// Most recently used first.
type Recent = VecDeque<(Uuid, Arc<Synctex>)>;

const CACHE_SIZE: usize = 16;

impl SynctexCache {
    fn get(&self, compile: Uuid) -> Option<Arc<Synctex>> {
        let entries = self.entries.lock().unwrap_or_else(|p| p.into_inner());
        entries
            .iter()
            .find(|(id, _)| *id == compile)
            .map(|(_, s)| s.clone())
    }

    fn put(&self, compile: Uuid, synctex: Arc<Synctex>) {
        let mut entries = self.entries.lock().unwrap_or_else(|p| p.into_inner());
        entries.retain(|(id, _)| *id != compile);
        entries.push_front((compile, synctex));
        entries.truncate(CACHE_SIZE);
    }
}

pub fn router() -> Router<ApiContext> {
    Router::new()
        .route(
            "/projects/{id}/compiles/{compile}/synctex/forward",
            get(forward),
        )
        .route(
            "/projects/{id}/compiles/{compile}/synctex/inverse",
            get(inverse),
        )
}

/// Loads a compile's SyncTeX data and the project paths it was built from.
async fn load(
    ctx: &ApiContext,
    user: Uuid,
    project: Uuid,
    compile_id: Uuid,
) -> Result<(Arc<Synctex>, Vec<String>), ApiError> {
    member_project(ctx, project, user).await?;
    let compile = ctx.db.compiles().get(project, compile_id).await?;
    let produced = compile
        .produced
        .as_ref()
        .and_then(|p| p.get("synctex"))
        .is_some_and(|v| !v.is_null());
    if !produced || compile.outputs_deleted {
        return Err(ApiError::not_found("synctex"));
    }
    let paths: Vec<String> = serde_json::from_value::<Vec<ManifestEntry>>(compile.manifest)
        .map_err(ApiError::internal)?
        .into_iter()
        .map(|e| e.path)
        .collect();
    if let Some(synctex) = ctx.synctex.get(compile_id) {
        return Ok((synctex, paths));
    }
    let data = ctx
        .storage
        .get_output(compile_id, OutputKind::Synctex)
        .await
        .map_err(|e| match e {
            texink_storage::StorageError::NotFound => ApiError::not_found("synctex"),
            other => ApiError::internal(other),
        })?;
    let synctex = tokio::task::spawn_blocking(move || Synctex::from_gzip(&data))
        .await
        .map_err(ApiError::internal)?
        .map_err(ApiError::internal)?;
    let synctex = Arc::new(synctex);
    ctx.synctex.put(compile_id, synctex.clone());
    Ok((synctex, paths))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ForwardQuery {
    /// Project path of the source file, such as `chapters/intro.tex`.
    pub file: String,
    /// 1-based line.
    pub line: u32,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ForwardResult {
    /// Boxes of the typeset line, in PDF points from each page's top-left
    /// corner. Empty when the line produced nothing.
    pub rects: Vec<Rect>,
}

/// Where a source line appears in the compile's PDF.
#[utoipa::path(get, path = "/api/v1/projects/{id}/compiles/{compile}/synctex/forward", tag = "compile",
    security(("bearer" = [])), params(("id" = Uuid, Path), ("compile" = Uuid, Path), ForwardQuery),
    responses((status = 200, body = ForwardResult), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn forward(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, compile)): Path<(Uuid, Uuid)>,
    Query(q): Query<ForwardQuery>,
) -> Result<Json<ForwardResult>, ApiError> {
    let (synctex, paths) = load(&ctx, principal.user_id(), id, compile).await?;
    let rects = match synctex.tag_for(&q.file, paths.iter().map(String::as_str)) {
        Some(tag) => synctex.forward(tag, q.line.max(1)),
        None => Vec::new(),
    };
    Ok(Json(ForwardResult { rects }))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct InverseQuery {
    /// 1-based page.
    pub page: u32,
    /// PDF points from the left edge.
    pub x: f64,
    /// PDF points from the top edge.
    pub y: f64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SourcePosition {
    /// Project path of the source file.
    pub file: String,
    /// 1-based line.
    pub line: u32,
}

/// The source line behind a point of the compile's PDF.
#[utoipa::path(get, path = "/api/v1/projects/{id}/compiles/{compile}/synctex/inverse", tag = "compile",
    security(("bearer" = [])), params(("id" = Uuid, Path), ("compile" = Uuid, Path), InverseQuery),
    responses((status = 200, body = SourcePosition), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn inverse(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, compile)): Path<(Uuid, Uuid)>,
    Query(q): Query<InverseQuery>,
) -> Result<Json<SourcePosition>, ApiError> {
    if !q.x.is_finite() || !q.y.is_finite() {
        return Err(ApiError::new(ErrorCode::BadRequest, "invalid position"));
    }
    let (synctex, paths) = load(&ctx, principal.user_id(), id, compile).await?;
    let found = synctex
        .inverse(q.page, q.x, q.y)
        .ok_or_else(|| ApiError::not_found("source position"))?;
    let file = texink_synctex::project_path(&found.input, paths.iter().map(String::as_str))
        .ok_or_else(|| ApiError::not_found("source position"))?;
    Ok(Json(SourcePosition {
        file: file.to_owned(),
        line: found.line,
    }))
}
