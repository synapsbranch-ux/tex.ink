//! Compiles: start, stop, status and outputs.
//!
//! Starting a compile snapshots the project into a manifest of blobs (text
//! documents are stored as blobs for this) and queues it. A compile
//! scheduler on some server picks it up; see `texink-compile`.

use std::collections::HashMap;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use texink_contracts::{ApiError, ErrorCode};
use texink_db::compiles::{Compile, CompileState, ManifestEntry, NewCompile};
use texink_db::files::{Entry, EntryKind};
use texink_db::projects::{Compiler, MemberProject};
use texink_latex_log::Entry as LogEntry;
use texink_storage::{BlobHash, OutputKind, SignedRequest};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::ratelimit::Bucket;
use crate::routes::projects::member_project;
use crate::{ApiContext, CurrentUser};

/// Largest output a worker may upload to local storage.
const MAX_OUTPUT_BYTES: usize = 512 * 1024 * 1024;
const OUTPUT_URL_TTL: Duration = Duration::from_secs(15 * 60);

pub fn router() -> Router<ApiContext> {
    Router::new()
        .route(
            "/projects/{id}/compile",
            post(start_compile).get(latest_compile),
        )
        .route("/projects/{id}/compile/stop", post(stop_compile))
        .route("/projects/{id}/compiles/{compile}", get(get_compile))
        .route(
            "/outputs/{compile}/{kind}",
            get(local_output_get)
                .put(local_output_put)
                .layer(DefaultBodyLimit::max(MAX_OUTPUT_BYTES)),
        )
}

#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(default, deny_unknown_fields)]
pub struct StartCompile {
    /// Started by the editor on its own (auto-compile) rather than by the
    /// user.
    pub auto: bool,
    /// Delete the worker's cached build files first.
    pub clean: bool,
}

#[derive(Debug, Clone, Copy, Serialize, ToSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CompileStatus {
    Queued,
    Running,
    /// A PDF was produced; there may still be errors.
    Succeeded,
    /// No PDF.
    Failed,
    TimedOut,
    Stopped,
    /// The platform could not run the compile.
    Errored,
    /// A newer compile of the project took its place in the queue.
    Replaced,
}

impl From<CompileState> for CompileStatus {
    fn from(state: CompileState) -> Self {
        match state {
            CompileState::Queued => Self::Queued,
            CompileState::Running => Self::Running,
            CompileState::Succeeded => Self::Succeeded,
            CompileState::Failed => Self::Failed,
            CompileState::TimedOut => Self::TimedOut,
            CompileState::Stopped => Self::Stopped,
            CompileState::Errored => Self::Errored,
            CompileState::Replaced => Self::Replaced,
        }
    }
}

/// Download links of a compile's outputs, valid for 15 minutes.
#[derive(Debug, Default, Serialize, ToSchema)]
pub struct CompileOutputs {
    pub pdf: Option<String>,
    pub synctex: Option<String>,
    pub log: Option<String>,
    pub blg: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CompileInfo {
    pub id: Uuid,
    pub status: CompileStatus,
    pub auto: bool,
    /// A trial build of the AI assistant's working copy, not of the project
    /// as stored. Editors do not show it as the project's PDF.
    pub trial: bool,
    pub engine: String,
    pub main_file: String,
    /// Compiles ahead of this one while it waits.
    pub queue_position: Option<i64>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub queued_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub started_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub finished_at: Option<OffsetDateTime>,
    pub duration_ms: Option<i64>,
    pub pages: Option<i32>,
    /// Errors and warnings from the logs, most severe first.
    #[schema(value_type = Vec<LogEntry>)]
    pub entries: serde_json::Value,
    pub outputs: CompileOutputs,
}

async fn info(ctx: &ApiContext, compile: Compile) -> Result<CompileInfo, ApiError> {
    let queue_position = match compile.state {
        CompileState::Queued => Some(ctx.db.compiles().position(compile.id).await?),
        _ => None,
    };
    let mut outputs = CompileOutputs::default();
    if let Some(produced) = compile
        .produced
        .as_ref()
        .filter(|_| !compile.outputs_deleted)
    {
        for kind in OutputKind::ALL {
            if produced.get(kind.name()).is_some_and(|v| !v.is_null()) {
                let url = ctx
                    .storage
                    .presign_output_get(compile.id, kind, OUTPUT_URL_TTL)
                    .await
                    .map_err(ApiError::internal)?;
                let slot = match kind {
                    OutputKind::Pdf => &mut outputs.pdf,
                    OutputKind::Synctex => &mut outputs.synctex,
                    OutputKind::Log => &mut outputs.log,
                    OutputKind::Blg => &mut outputs.blg,
                };
                *slot = Some(url);
            }
        }
    }
    Ok(CompileInfo {
        id: compile.id,
        status: compile.state.into(),
        auto: compile.auto,
        trial: compile.trial,
        engine: compile.engine,
        main_file: compile.main_file,
        queue_position,
        queued_at: compile.queued_at,
        started_at: compile.started_at,
        finished_at: compile.finished_at,
        duration_ms: compile.duration_ms,
        pages: compile.pages,
        entries: compile
            .entries
            .unwrap_or_else(|| serde_json::Value::Array(Vec::new())),
        outputs,
    })
}

fn engine_name(compiler: Compiler) -> &'static str {
    match compiler {
        Compiler::Pdflatex => "pdflatex",
        Compiler::Xelatex => "xelatex",
        Compiler::Lualatex => "lualatex",
        Compiler::Latex => "latex",
    }
}

/// Paths of every entry, relative to the project root.
pub fn paths(entries: &[Entry]) -> HashMap<Uuid, String> {
    let by_id: HashMap<Uuid, &Entry> = entries.iter().map(|e| (e.id, e)).collect();
    entries
        .iter()
        .map(|entry| {
            let mut parts = vec![entry.name.as_str()];
            let mut parent = entry.parent_id;
            // A tree is at most as deep as it has entries; the bound guards
            // against a cycle.
            let mut depth = 0;
            while let Some(p) = parent.and_then(|p| by_id.get(&p)) {
                parts.push(p.name.as_str());
                parent = p.parent_id;
                depth += 1;
                if depth > entries.len() {
                    break;
                }
            }
            parts.reverse();
            (entry.id, parts.join("/"))
        })
        .collect()
}

/// Queues a compile of the project as stored now. A compile still waiting
/// is replaced. Editors should send `save` on the collaboration socket and
/// wait for `saved` first, so the compile includes their latest edits.
#[utoipa::path(post, path = "/api/v1/projects/{id}/compile", tag = "compile",
    security(("bearer" = [])), params(("id" = Uuid, Path)), request_body = StartCompile,
    responses((status = 202, body = CompileInfo), (status = 400, body = texink_contracts::ErrorBody),
        (status = 404, body = texink_contracts::ErrorBody), (status = 429, body = texink_contracts::ErrorBody)))]
pub async fn start_compile(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    body: Option<Json<StartCompile>>,
) -> Result<(StatusCode, Json<CompileInfo>), ApiError> {
    let body = body.map(|Json(b)| b).unwrap_or_default();
    ctx.limits
        .check(Bucket::Compile, &principal.user_id().to_string())?;
    let project = member_project(&ctx, id, principal.user_id()).await?;
    let compile = queue_compile(
        &ctx,
        &project,
        principal.user_id(),
        QueueOptions {
            auto: body.auto,
            clean: body.clean,
            trial: false,
        },
        &HashMap::new(),
    )
    .await?;
    Ok((StatusCode::ACCEPTED, Json(info(&ctx, compile).await?)))
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct QueueOptions {
    pub auto: bool,
    pub clean: bool,
    pub trial: bool,
}

/// Snapshots the project as stored, with `overrides` (document id to text)
/// in place of those documents, and queues a compile of it.
pub(crate) async fn queue_compile(
    ctx: &ApiContext,
    project: &MemberProject,
    user_id: Uuid,
    options: QueueOptions,
    overrides: &HashMap<Uuid, String>,
) -> Result<Compile, ApiError> {
    let entitlements =
        texink_entitlements::resolve_for_workspace(&ctx.db, project.workspace_id).await?;

    let entries = ctx.db.files().list(project.id).await?;
    let paths = paths(&entries);
    let (doc, _) = texink_collab::load_project_doc(&ctx.db, project.id).await?;
    let mut manifest = Vec::with_capacity(entries.len());
    let mut texts = Vec::new();
    for entry in &entries {
        let Some(path) = paths.get(&entry.id) else {
            continue;
        };
        match entry.kind {
            EntryKind::Folder => {}
            EntryKind::Doc => {
                let text = match overrides.get(&entry.id) {
                    Some(text) => text.clone(),
                    None => texink_collab::text::read(&doc, entry.id),
                };
                let data = Bytes::from(text.clone().into_bytes());
                let hash = BlobHash::of(&data);
                let size = data.len() as i64;
                if ctx.db.files().blob_known(hash.as_str()).await?.is_none() {
                    ctx.storage.put(data).await.map_err(ApiError::internal)?;
                }
                // Unreferenced document blobs are swept after the grace
                // period like any orphan.
                ctx.db.files().register_orphan(hash.as_str(), size).await?;
                manifest.push(ManifestEntry {
                    path: path.clone(),
                    hash: hash.as_str().to_owned(),
                    size,
                });
                texts.push((entry.id, path.clone(), text));
            }
            EntryKind::File => {
                let Some(hash) = entry.blob_sha256.clone() else {
                    continue;
                };
                manifest.push(ManifestEntry {
                    path: path.clone(),
                    hash,
                    size: entry.size,
                });
            }
        }
    }

    let main_file = match project
        .main_document_id
        .and_then(|main| texts.iter().find(|(id, _, _)| *id == main))
    {
        Some((_, path, _)) => path.clone(),
        None => {
            let docs: Vec<(String, String)> = texts
                .iter()
                .map(|(_, path, text)| (path.clone(), text.clone()))
                .collect();
            texink_ingest::detect::main_document(&docs)
                .map(|(path, _)| path.clone())
                .ok_or_else(|| {
                    ApiError::new(
                        ErrorCode::BadRequest,
                        "the project has no main document: add a .tex file with \\documentclass",
                    )
                })?
        }
    };

    let compile = ctx
        .db
        .compiles()
        .enqueue(NewCompile {
            project_id: project.id,
            workspace_id: project.workspace_id,
            requested_by: user_id,
            auto: options.auto,
            clean: options.clean,
            engine: engine_name(project.compiler),
            main_file: &main_file,
            timeout_secs: entitlements.compile_timeout_secs,
            weight: entitlements.compile_weight,
            max_running: entitlements.concurrent_compiles,
            manifest: serde_json::to_value(&manifest).map_err(ApiError::internal)?,
            trial: options.trial,
        })
        .await?;
    Ok(compile)
}

/// Queues a trial compile of one standalone document (a figure preview),
/// with any `extra` files it uses (a cover picture), not of the project. It runs in the same sandbox with the project's
/// engine and limits, and editors do not show it as the project's PDF.
pub(crate) async fn queue_preview(
    ctx: &ApiContext,
    project: &MemberProject,
    user_id: Uuid,
    path: &str,
    text: &str,
    extra: &[ManifestEntry],
) -> Result<Compile, ApiError> {
    let entitlements =
        texink_entitlements::resolve_for_workspace(&ctx.db, project.workspace_id).await?;
    let data = Bytes::from(text.as_bytes().to_vec());
    let hash = BlobHash::of(&data);
    let size = data.len() as i64;
    if ctx.db.files().blob_known(hash.as_str()).await?.is_none() {
        ctx.storage.put(data).await.map_err(ApiError::internal)?;
    }
    ctx.db.files().register_orphan(hash.as_str(), size).await?;
    let mut manifest = vec![ManifestEntry {
        path: path.to_owned(),
        hash: hash.as_str().to_owned(),
        size,
    }];
    manifest.extend(extra.iter().cloned());
    Ok(ctx
        .db
        .compiles()
        .enqueue(NewCompile {
            project_id: project.id,
            workspace_id: project.workspace_id,
            requested_by: user_id,
            auto: false,
            clean: true,
            engine: engine_name(project.compiler),
            main_file: path,
            timeout_secs: entitlements.compile_timeout_secs,
            weight: entitlements.compile_weight,
            max_running: entitlements.concurrent_compiles,
            manifest: serde_json::to_value(&manifest).map_err(ApiError::internal)?,
            trial: true,
        })
        .await?)
}

/// A signed URL of one output of a compile, valid for 15 minutes.
pub(crate) async fn output_url(
    ctx: &ApiContext,
    compile: Uuid,
    kind: OutputKind,
) -> Result<String, ApiError> {
    ctx.storage
        .presign_output_get(compile, kind, OUTPUT_URL_TTL)
        .await
        .map_err(ApiError::internal)
}

/// A short-lived URL of the project's latest stored PDF, if any.
pub(crate) async fn latest_pdf(
    ctx: &ApiContext,
    project_id: Uuid,
) -> Result<Option<String>, ApiError> {
    match ctx.db.compiles().latest_pdf(project_id).await? {
        Some(compile) => Ok(Some(output_url(ctx, compile, OutputKind::Pdf).await?)),
        None => Ok(None),
    }
}

/// The project's most recent compile; `204` when the project was never compiled.
#[utoipa::path(get, path = "/api/v1/projects/{id}/compile", tag = "compile",
    security(("bearer" = [])), params(("id" = Uuid, Path)),
    responses((status = 200, body = CompileInfo), (status = 204, description = "Never compiled"),
        (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn latest_compile(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<axum::response::Response, ApiError> {
    use axum::response::IntoResponse;
    member_project(&ctx, id, principal.user_id()).await?;
    let Some(compile) = ctx.db.compiles().latest(id).await? else {
        return Ok(StatusCode::NO_CONTENT.into_response());
    };
    Ok(Json(info(&ctx, compile).await?).into_response())
}

/// One compile of the project.
#[utoipa::path(get, path = "/api/v1/projects/{id}/compiles/{compile}", tag = "compile",
    security(("bearer" = [])), params(("id" = Uuid, Path), ("compile" = Uuid, Path)),
    responses((status = 200, body = CompileInfo), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn get_compile(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, compile_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<CompileInfo>, ApiError> {
    member_project(&ctx, id, principal.user_id()).await?;
    let compile = ctx.db.compiles().get(id, compile_id).await?;
    Ok(Json(info(&ctx, compile).await?))
}

/// Stops the project's waiting or running compile.
#[utoipa::path(post, path = "/api/v1/projects/{id}/compile/stop", tag = "compile",
    security(("bearer" = [])), params(("id" = Uuid, Path)),
    responses((status = 200, body = CompileInfo), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn stop_compile(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<CompileInfo>, ApiError> {
    member_project(&ctx, id, principal.user_id()).await?;
    let compile = ctx
        .db
        .compiles()
        .stop(id)
        .await?
        .ok_or_else(|| ApiError::not_found("compile"))?;
    Ok(Json(info(&ctx, compile).await?))
}

#[derive(Debug, Deserialize)]
pub struct OutputQuery {
    op: String,
    expires: i64,
    sig: String,
}

fn output_request(
    ctx: &ApiContext,
    compile: Uuid,
    kind: &str,
    q: &OutputQuery,
) -> Result<SignedRequest, ApiError> {
    let signer = ctx
        .storage
        .local_signer()
        .ok_or_else(|| ApiError::not_found("route"))?;
    let kind = OutputKind::parse(kind).ok_or_else(|| ApiError::not_found("output"))?;
    signer
        .verify_output(compile, kind, &q.op, q.expires, &q.sig)
        .ok_or_else(|| ApiError::new(ErrorCode::Forbidden, "invalid or expired link"))
}

/// Receives a compile output from a worker when storage is on local disk.
pub async fn local_output_put(
    State(ctx): State<ApiContext>,
    Path((compile, kind)): Path<(Uuid, String)>,
    Query(q): Query<OutputQuery>,
    body: Bytes,
) -> Result<StatusCode, ApiError> {
    let SignedRequest::PutOutput { compile, kind } = output_request(&ctx, compile, &kind, &q)?
    else {
        return Err(ApiError::new(
            ErrorCode::Forbidden,
            "this link does not allow uploads",
        ));
    };
    ctx.storage
        .put_output(compile, kind, body)
        .await
        .map_err(ApiError::internal)?;
    Ok(StatusCode::OK)
}

/// Serves a compile output when storage is on local disk.
pub async fn local_output_get(
    State(ctx): State<ApiContext>,
    Path((compile, kind)): Path<(Uuid, String)>,
    Query(q): Query<OutputQuery>,
) -> Result<Response, ApiError> {
    let SignedRequest::GetOutput { compile, kind } = output_request(&ctx, compile, &kind, &q)?
    else {
        return Err(ApiError::new(
            ErrorCode::Forbidden,
            "this link does not allow downloads",
        ));
    };
    let data = ctx
        .storage
        .get_output(compile, kind)
        .await
        .map_err(|e| match e {
            texink_storage::StorageError::NotFound => ApiError::not_found("output"),
            other => ApiError::internal(other),
        })?;
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(kind.content_type()),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=600"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("sandbox; default-src 'none'"),
    );
    Ok((headers, data).into_response())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn entry(id: Uuid, parent: Option<Uuid>, name: &str, kind: EntryKind) -> Entry {
        Entry {
            id,
            project_id: Uuid::nil(),
            parent_id: parent,
            kind,
            name: name.into(),
            blob_sha256: None,
            size: 0,
            created_at: OffsetDateTime::UNIX_EPOCH,
            updated_at: OffsetDateTime::UNIX_EPOCH,
        }
    }

    #[test]
    fn nested_paths() {
        let (dir, sub, file) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
        let entries = vec![
            entry(dir, None, "chapters", EntryKind::Folder),
            entry(sub, Some(dir), "one", EntryKind::Folder),
            entry(file, Some(sub), "intro.tex", EntryKind::Doc),
        ];
        let paths = paths(&entries);
        assert_eq!(paths[&file], "chapters/one/intro.tex");
        assert_eq!(paths[&dir], "chapters");
    }
}
