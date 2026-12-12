//! Project history (R4): versions, labels, changes and diffs, restore of a
//! file or the whole project, version zips and the activity feed.
//!
//! Every member reads history; editors label and restore. History depth
//! follows the plan and is applied when reading, labels included.

use std::collections::{BTreeMap, HashMap};

use axum::body::Body;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::json;
use similar::{ChangeTag, TextDiff};
use texink_contracts::{ApiError, ErrorCode, ProjectRole};
use texink_db::files::EntryKind;
use texink_db::history::{MAX_LABEL, Version, VersionEntry, VersionKind};
use texink_db::projects::MemberProject;
use texink_ingest::zip_export::ZipBuilder;
use texink_storage::BlobHash;
use time::{Duration, OffsetDateTime};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::routes::projects::member_project;
use crate::{ApiContext, CurrentUser, history};

const PAGE: i64 = 50;
/// Lines of unchanged text kept around each change.
const CONTEXT: usize = 3;
/// Larger texts are not diffed line by line.
pub(crate) const MAX_DIFF_BYTES: usize = 2 * 1024 * 1024;

pub fn router() -> Router<ApiContext> {
    Router::new()
        .route(
            "/projects/{id}/history/versions",
            get(list_versions).post(label_now),
        )
        .route(
            "/projects/{id}/history/versions/{version}",
            get(get_version).patch(update_version),
        )
        .route(
            "/projects/{id}/history/versions/{version}/changes",
            get(version_changes),
        )
        .route(
            "/projects/{id}/history/versions/{version}/diff",
            get(version_diff),
        )
        .route(
            "/projects/{id}/history/versions/{version}/restore",
            post(restore_version),
        )
        .route(
            "/projects/{id}/history/versions/{version}/download",
            get(download_version),
        )
        .route("/projects/{id}/history/events", get(list_events))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Person {
    pub id: Uuid,
    pub name: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct VersionInfo {
    pub id: Uuid,
    pub number: i32,
    pub kind: VersionKind,
    pub label: Option<String>,
    /// People who edited since the previous version.
    pub authors: Vec<Person>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct VersionPage {
    pub versions: Vec<VersionInfo>,
    /// Pass as `before` for the next page.
    pub next: Option<i32>,
    /// Days of history the plan shows; `null` for all of it.
    pub history_days: Option<i32>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PageQuery {
    /// A version number (versions) or an event id (events) to page from.
    pub before: Option<i64>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct LabelBody {
    /// A label; empty or absent clears it.
    #[serde(default)]
    pub label: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum ChangeStatus {
    Added,
    Removed,
    Modified,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct FileChange {
    pub path: String,
    pub status: ChangeStatus,
    /// `false` for binary files (images, PDFs).
    pub text: bool,
    pub added: usize,
    pub removed: usize,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct VersionChanges {
    pub version: VersionInfo,
    /// What the changes are measured against: `previous` (the version
    /// before, or nothing for the first one) or `current` (the project now).
    pub against: String,
    pub against_number: Option<i32>,
    pub files: Vec<FileChange>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ChangesQuery {
    /// `previous` (default) or `current`.
    pub against: Option<String>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct DiffQuery {
    pub path: String,
    /// `previous` (default) or `current`.
    pub against: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DiffLine {
    /// ` ` unchanged, `+` added, `-` removed.
    pub op: String,
    pub old: Option<usize>,
    pub new: Option<usize>,
    pub text: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DiffHunk {
    pub lines: Vec<DiffLine>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct FileDiff {
    pub path: String,
    pub text: bool,
    /// Too large to show line by line.
    pub too_large: bool,
    pub hunks: Vec<DiffHunk>,
    pub added: usize,
    pub removed: usize,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RestoreBody {
    /// Restore only this file; absent restores the whole project.
    #[serde(default)]
    pub path: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RestoreResult {
    /// Paths that changed.
    pub files: Vec<String>,
    /// Parts where people's newer edits overlapped and were kept.
    pub conflicts: usize,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ActivityEvent {
    pub id: i64,
    pub kind: String,
    pub user: Option<Person>,
    #[schema(value_type = Object)]
    pub data: serde_json::Value,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct EventPage {
    pub events: Vec<ActivityEvent>,
    pub next: Option<i64>,
}

/// The oldest moment the plan lets this project's members see.
async fn horizon(
    ctx: &ApiContext,
    project: &MemberProject,
) -> Result<(Option<OffsetDateTime>, Option<i32>), ApiError> {
    let ent = texink_entitlements::resolve_for_workspace(&ctx.db, project.workspace_id).await?;
    Ok((
        ent.history_days
            .map(|d| OffsetDateTime::now_utc() - Duration::days(i64::from(d))),
        ent.history_days,
    ))
}

fn editor(project: &MemberProject, principal: &texink_auth::Principal) -> Result<(), ApiError> {
    principal.require_write()?;
    if ProjectRole::from(project.role).can_edit() {
        Ok(())
    } else {
        Err(ApiError::new(
            ErrorCode::Forbidden,
            "only editors can change history",
        ))
    }
}

async fn infos(ctx: &ApiContext, versions: Vec<Version>) -> Result<Vec<VersionInfo>, ApiError> {
    let mut ids: Vec<Uuid> = versions.iter().flat_map(|v| v.authors.clone()).collect();
    ids.sort();
    ids.dedup();
    let names = ctx.db.history().names(&ids).await?;
    Ok(versions
        .into_iter()
        .map(|v| VersionInfo {
            id: v.id,
            number: v.number,
            kind: v.kind,
            label: v.label,
            authors: v
                .authors
                .iter()
                .map(|id| Person {
                    id: *id,
                    name: names
                        .get(id)
                        .cloned()
                        .unwrap_or_else(|| "Deleted user".into()),
                })
                .collect(),
            created_at: v.created_at,
        })
        .collect())
}

/// A version the member may see under the plan's history depth.
async fn visible_version(
    ctx: &ApiContext,
    project: &MemberProject,
    id: Uuid,
) -> Result<Version, ApiError> {
    let version = ctx.db.history().get(project.id, id).await?;
    let (since, _) = horizon(ctx, project).await?;
    if since.is_some_and(|s| version.created_at < s) {
        return Err(ApiError::new(
            ErrorCode::NotFound,
            "this version is older than your plan's history",
        ));
    }
    Ok(version)
}

/// Lists versions, newest first.
#[utoipa::path(get, path = "/api/v1/projects/{id}/history/versions", tag = "history",
    security(("bearer" = [])), params(("id" = Uuid, Path), PageQuery),
    responses((status = 200, body = VersionPage), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn list_versions(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Query(query): Query<PageQuery>,
) -> Result<Json<VersionPage>, ApiError> {
    let project = member_project(&ctx, id, principal.user_id()).await?;
    let (since, days) = horizon(&ctx, &project).await?;
    let before = query.before.and_then(|b| i32::try_from(b).ok());
    let versions = ctx.db.history().list(id, since, before, PAGE).await?;
    let next = (versions.len() as i64 == PAGE)
        .then(|| versions.last().map(|v| v.number))
        .flatten();
    Ok(Json(VersionPage {
        versions: infos(&ctx, versions).await?,
        next,
        history_days: days,
    }))
}

/// Saves the project now as a version with a label.
#[utoipa::path(post, path = "/api/v1/projects/{id}/history/versions", tag = "history",
    security(("bearer" = [])), params(("id" = Uuid, Path)), request_body = LabelBody,
    responses((status = 201, body = VersionInfo), (status = 403, body = texink_contracts::ErrorBody)))]
pub async fn label_now(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<LabelBody>,
) -> Result<(axum::http::StatusCode, Json<VersionInfo>), ApiError> {
    let project = member_project(&ctx, id, principal.user_id()).await?;
    editor(&project, &principal)?;
    let label = clean_label(body.label.as_deref())?
        .ok_or_else(|| ApiError::new(ErrorCode::BadRequest, "give the version a label"))?;
    let version = history::save(
        &ctx.db,
        id,
        VersionKind::Label,
        Some(&label),
        Some(principal.user_id()),
        true,
    )
    .await?
    .ok_or_else(|| ApiError::internal("a forced version was not saved"))?;
    ctx.db
        .history()
        .log(
            id,
            Some(principal.user_id()),
            "version.labeled",
            json!({ "number": version.number, "label": label }),
        )
        .await?;
    let info = infos(&ctx, vec![version]).await?.into_iter().next();
    Ok((
        axum::http::StatusCode::CREATED,
        Json(info.ok_or_else(|| ApiError::internal("missing version"))?),
    ))
}

fn clean_label(label: Option<&str>) -> Result<Option<String>, ApiError> {
    let Some(label) = label.map(str::trim).filter(|l| !l.is_empty()) else {
        return Ok(None);
    };
    if label.chars().count() > MAX_LABEL || label.chars().any(char::is_control) {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            "a label is one line of at most 200 characters",
        ));
    }
    Ok(Some(label.to_owned()))
}

#[utoipa::path(get, path = "/api/v1/projects/{id}/history/versions/{version}", tag = "history",
    security(("bearer" = [])), params(("id" = Uuid, Path), ("version" = Uuid, Path)),
    responses((status = 200, body = VersionInfo), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn get_version(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, version)): Path<(Uuid, Uuid)>,
) -> Result<Json<VersionInfo>, ApiError> {
    let project = member_project(&ctx, id, principal.user_id()).await?;
    let version = visible_version(&ctx, &project, version).await?;
    let info = infos(&ctx, vec![version]).await?.into_iter().next();
    Ok(Json(
        info.ok_or_else(|| ApiError::internal("missing version"))?,
    ))
}

/// Sets or clears a version's label.
#[utoipa::path(patch, path = "/api/v1/projects/{id}/history/versions/{version}", tag = "history",
    security(("bearer" = [])), params(("id" = Uuid, Path), ("version" = Uuid, Path)),
    request_body = LabelBody,
    responses((status = 200, body = VersionInfo), (status = 403, body = texink_contracts::ErrorBody)))]
pub async fn update_version(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, version)): Path<(Uuid, Uuid)>,
    Json(body): Json<LabelBody>,
) -> Result<Json<VersionInfo>, ApiError> {
    let project = member_project(&ctx, id, principal.user_id()).await?;
    editor(&project, &principal)?;
    visible_version(&ctx, &project, version).await?;
    let label = clean_label(body.label.as_deref())?;
    let version = ctx
        .db
        .history()
        .set_label(id, version, label.as_deref())
        .await?;
    if let Some(label) = &label {
        ctx.db
            .history()
            .log(
                id,
                Some(principal.user_id()),
                "version.labeled",
                json!({ "number": version.number, "label": label }),
            )
            .await?;
    }
    let info = infos(&ctx, vec![version]).await?.into_iter().next();
    Ok(Json(
        info.ok_or_else(|| ApiError::internal("missing version"))?,
    ))
}

/// Content of one side of a comparison, by path.
enum Side {
    Text(String),
    Binary(String),
}

async fn version_side(
    ctx: &ApiContext,
    entries: &[VersionEntry],
) -> Result<BTreeMap<String, Side>, ApiError> {
    let hashes: Vec<String> = entries
        .iter()
        .filter_map(|e| e.text_sha256.clone())
        .collect();
    let texts = ctx.db.history().texts(&hashes).await?;
    Ok(entries
        .iter()
        .filter_map(|e| match e.kind {
            EntryKind::Doc => Some((
                e.path.clone(),
                Side::Text(
                    e.text_sha256
                        .as_ref()
                        .and_then(|s| texts.get(s))
                        .cloned()
                        .unwrap_or_default(),
                ),
            )),
            EntryKind::File => Some((
                e.path.clone(),
                Side::Binary(e.blob_sha256.clone().unwrap_or_default()),
            )),
            EntryKind::Folder => None,
        })
        .collect())
}

async fn current_side(
    ctx: &ApiContext,
    project_id: Uuid,
) -> Result<BTreeMap<String, Side>, ApiError> {
    let (entries, _) = history::current(&ctx.db, project_id).await?;
    Ok(entries
        .into_iter()
        .map(|e| {
            let side = match e.content {
                texink_db::history::VersionContent::Text { body, .. } => Side::Text(body),
                texink_db::history::VersionContent::Blob { sha256 } => Side::Binary(sha256),
            };
            (e.path, side)
        })
        .collect())
}

/// The two sides of a comparison: (older, newer, against label, number).
async fn sides(
    ctx: &ApiContext,
    project: &MemberProject,
    version: &Version,
    against: Option<&str>,
) -> Result<
    (
        BTreeMap<String, Side>,
        BTreeMap<String, Side>,
        String,
        Option<i32>,
    ),
    ApiError,
> {
    let this = version_side(ctx, &ctx.db.history().entries(version.id).await?).await?;
    match against.unwrap_or("previous") {
        "current" => Ok((
            this,
            current_side(ctx, project.id).await?,
            "current".into(),
            None,
        )),
        "previous" => {
            let previous = ctx
                .db
                .history()
                .previous(project.id, version.number)
                .await?;
            let (older, number) = match previous {
                Some(p) => (
                    version_side(ctx, &ctx.db.history().entries(p.id).await?).await?,
                    Some(p.number),
                ),
                None => (BTreeMap::new(), None),
            };
            Ok((older, this, "previous".into(), number))
        }
        _ => Err(ApiError::new(
            ErrorCode::BadRequest,
            "against is previous or current",
        )),
    }
}

fn count(old: &str, new: &str) -> (usize, usize) {
    if old.len() + new.len() > MAX_DIFF_BYTES {
        return (0, 0);
    }
    let diff = TextDiff::from_lines(old, new);
    diff.iter_all_changes()
        .fold((0, 0), |(a, r), c| match c.tag() {
            ChangeTag::Insert => (a + 1, r),
            ChangeTag::Delete => (a, r + 1),
            ChangeTag::Equal => (a, r),
        })
}

fn compare(older: &BTreeMap<String, Side>, newer: &BTreeMap<String, Side>) -> Vec<FileChange> {
    let mut out = Vec::new();
    for (path, side) in newer {
        match (older.get(path), side) {
            (None, Side::Text(t)) => out.push(FileChange {
                path: path.clone(),
                status: ChangeStatus::Added,
                text: true,
                added: t.lines().count(),
                removed: 0,
            }),
            (None, Side::Binary(_)) => out.push(FileChange {
                path: path.clone(),
                status: ChangeStatus::Added,
                text: false,
                added: 0,
                removed: 0,
            }),
            (Some(Side::Text(a)), Side::Text(b)) if a != b => {
                let (added, removed) = count(a, b);
                out.push(FileChange {
                    path: path.clone(),
                    status: ChangeStatus::Modified,
                    text: true,
                    added,
                    removed,
                });
            }
            (Some(Side::Binary(a)), Side::Binary(b)) if a != b => out.push(FileChange {
                path: path.clone(),
                status: ChangeStatus::Modified,
                text: false,
                added: 0,
                removed: 0,
            }),
            (Some(Side::Text(_)), Side::Binary(_)) | (Some(Side::Binary(_)), Side::Text(_)) => {
                out.push(FileChange {
                    path: path.clone(),
                    status: ChangeStatus::Modified,
                    text: false,
                    added: 0,
                    removed: 0,
                });
            }
            _ => {}
        }
    }
    for (path, side) in older {
        if !newer.contains_key(path) {
            out.push(FileChange {
                path: path.clone(),
                status: ChangeStatus::Removed,
                text: matches!(side, Side::Text(_)),
                added: 0,
                removed: match side {
                    Side::Text(t) => t.lines().count(),
                    Side::Binary(_) => 0,
                },
            });
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// Files that differ between a version and the one before it (or the
/// project now).
#[utoipa::path(get, path = "/api/v1/projects/{id}/history/versions/{version}/changes", tag = "history",
    security(("bearer" = [])), params(("id" = Uuid, Path), ("version" = Uuid, Path), ChangesQuery),
    responses((status = 200, body = VersionChanges), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn version_changes(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, version)): Path<(Uuid, Uuid)>,
    Query(query): Query<ChangesQuery>,
) -> Result<Json<VersionChanges>, ApiError> {
    let project = member_project(&ctx, id, principal.user_id()).await?;
    let version = visible_version(&ctx, &project, version).await?;
    let (older, newer, against, against_number) =
        sides(&ctx, &project, &version, query.against.as_deref()).await?;
    let files = compare(&older, &newer);
    let info = infos(&ctx, vec![version]).await?.into_iter().next();
    Ok(Json(VersionChanges {
        version: info.ok_or_else(|| ApiError::internal("missing version"))?,
        against,
        against_number,
        files,
    }))
}

pub(crate) fn hunks(old: &str, new: &str) -> (Vec<DiffHunk>, usize, usize) {
    let diff = TextDiff::from_lines(old, new);
    let (mut added, mut removed) = (0, 0);
    let mut out = Vec::new();
    for group in diff.grouped_ops(CONTEXT) {
        let mut lines = Vec::new();
        for op in group {
            for change in diff.iter_changes(&op) {
                let sign = match change.tag() {
                    ChangeTag::Insert => {
                        added += 1;
                        "+"
                    }
                    ChangeTag::Delete => {
                        removed += 1;
                        "-"
                    }
                    ChangeTag::Equal => " ",
                };
                lines.push(DiffLine {
                    op: sign.into(),
                    old: change.old_index().map(|i| i + 1),
                    new: change.new_index().map(|i| i + 1),
                    text: change.value().trim_end_matches(['\n', '\r']).to_owned(),
                });
            }
        }
        out.push(DiffHunk { lines });
    }
    (out, added, removed)
}

fn text_of(side: Option<&Side>) -> &str {
    match side {
        Some(Side::Text(t)) => t.as_str(),
        _ => "",
    }
}

/// The line-by-line changes of one file.
#[utoipa::path(get, path = "/api/v1/projects/{id}/history/versions/{version}/diff", tag = "history",
    security(("bearer" = [])), params(("id" = Uuid, Path), ("version" = Uuid, Path), DiffQuery),
    responses((status = 200, body = FileDiff), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn version_diff(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, version)): Path<(Uuid, Uuid)>,
    Query(query): Query<DiffQuery>,
) -> Result<Json<FileDiff>, ApiError> {
    let project = member_project(&ctx, id, principal.user_id()).await?;
    let version = visible_version(&ctx, &project, version).await?;
    let (older, newer, _, _) = sides(&ctx, &project, &version, query.against.as_deref()).await?;
    let (a, b) = (older.get(&query.path), newer.get(&query.path));
    if a.is_none() && b.is_none() {
        return Err(ApiError::new(
            ErrorCode::NotFound,
            "no such file in either version",
        ));
    }
    let binary = matches!(a, Some(Side::Binary(_))) || matches!(b, Some(Side::Binary(_)));
    if binary {
        return Ok(Json(FileDiff {
            path: query.path,
            text: false,
            too_large: false,
            hunks: Vec::new(),
            added: 0,
            removed: 0,
        }));
    }
    let (old, new) = (text_of(a), text_of(b));
    if old.len() + new.len() > MAX_DIFF_BYTES {
        return Ok(Json(FileDiff {
            path: query.path,
            text: true,
            too_large: true,
            hunks: Vec::new(),
            added: 0,
            removed: 0,
        }));
    }
    let (hunks, added, removed) = hunks(old, new);
    Ok(Json(FileDiff {
        path: query.path,
        text: true,
        too_large: false,
        hunks,
        added,
        removed,
    }))
}

/// Puts a version back: one file, or the whole project. The project is
/// saved as a version first, so a restore can itself be undone.
#[utoipa::path(post, path = "/api/v1/projects/{id}/history/versions/{version}/restore", tag = "history",
    security(("bearer" = [])), params(("id" = Uuid, Path), ("version" = Uuid, Path)),
    request_body = RestoreBody,
    responses((status = 200, body = RestoreResult), (status = 403, body = texink_contracts::ErrorBody)))]
pub async fn restore_version(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, version)): Path<(Uuid, Uuid)>,
    Json(body): Json<RestoreBody>,
) -> Result<Json<RestoreResult>, ApiError> {
    let project = member_project(&ctx, id, principal.user_id()).await?;
    editor(&project, &principal)?;
    if !ProjectRole::from(project.role).can_manage_files() && body.path.is_none() {
        return Err(ApiError::new(
            ErrorCode::Forbidden,
            "your role cannot change files",
        ));
    }
    let version = visible_version(&ctx, &project, version).await?;
    let restored = history::restore(
        &ctx.db,
        id,
        &version,
        body.path.as_deref(),
        principal.user_id(),
    )
    .await?;
    ctx.db
        .history()
        .log(
            id,
            Some(principal.user_id()),
            "version.restored",
            json!({ "number": version.number, "path": body.path }),
        )
        .await?;
    files_changed(&ctx, id).await;
    Ok(Json(RestoreResult {
        files: restored.files,
        conflicts: restored.conflicts,
    }))
}

/// Adds an event to the activity feed and tells open editors to reload the
/// file tree. Failures are logged: the change itself already happened.
pub(crate) async fn file_event(
    ctx: &ApiContext,
    project_id: Uuid,
    user_id: Uuid,
    kind: &str,
    data: serde_json::Value,
) {
    if let Err(error) = ctx
        .db
        .history()
        .log(project_id, Some(user_id), kind, data)
        .await
    {
        tracing::warn!(%error, "could not record a file event");
    }
    files_changed(ctx, project_id).await;
}

/// Tells open editors to reload the file tree.
pub(crate) async fn files_changed(ctx: &ApiContext, project_id: Uuid) {
    let event = json!({ "type": "files" });
    if let Err(error) = ctx.db.comments().notify(project_id, &event).await {
        tracing::warn!(%error, "could not announce a file change");
    }
}

/// Downloads a version as a zip archive.
#[utoipa::path(get, path = "/api/v1/projects/{id}/history/versions/{version}/download", tag = "history",
    security(("bearer" = [])), params(("id" = Uuid, Path), ("version" = Uuid, Path)),
    responses((status = 200, content_type = "application/zip"), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn download_version(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, version)): Path<(Uuid, Uuid)>,
) -> Result<Response, ApiError> {
    let project = member_project(&ctx, id, principal.user_id()).await?;
    let version = visible_version(&ctx, &project, version).await?;
    let entries = ctx.db.history().entries(version.id).await?;
    let hashes: Vec<String> = entries
        .iter()
        .filter_map(|e| e.text_sha256.clone())
        .collect();
    let texts = ctx.db.history().texts(&hashes).await?;
    let mut files = Vec::with_capacity(entries.len());
    for entry in &entries {
        let data = match entry.kind {
            EntryKind::Doc => entry
                .text_sha256
                .as_ref()
                .and_then(|s| texts.get(s))
                .cloned()
                .unwrap_or_default()
                .into_bytes(),
            EntryKind::File => {
                let hash = BlobHash::parse(entry.blob_sha256.as_deref().unwrap_or_default())
                    .map_err(ApiError::internal)?;
                ctx.storage
                    .get(&hash)
                    .await
                    .map_err(ApiError::internal)?
                    .to_vec()
            }
            EntryKind::Folder => continue,
        };
        files.push((entry.path.clone(), data));
    }
    let bytes = tokio::task::spawn_blocking(move || -> Result<Vec<u8>, ApiError> {
        let mut builder = ZipBuilder::new(std::io::Cursor::new(Vec::new()));
        for (path, data) in files {
            builder.add_file(&path, &data).map_err(ApiError::internal)?;
        }
        Ok(builder.finish().map_err(ApiError::internal)?.into_inner())
    })
    .await
    .map_err(ApiError::internal)??;
    let base: String = project
        .name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let disposition = format!("attachment; filename=\"{base}-v{}.zip\"", version.number);
    Ok((
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/zip"),
            ),
            (
                header::CONTENT_DISPOSITION,
                HeaderValue::from_str(&disposition).map_err(ApiError::internal)?,
            ),
        ],
        Body::from(bytes),
    )
        .into_response())
}

/// The project's activity feed, newest first.
#[utoipa::path(get, path = "/api/v1/projects/{id}/history/events", tag = "history",
    security(("bearer" = [])), params(("id" = Uuid, Path), PageQuery),
    responses((status = 200, body = EventPage), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn list_events(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Query(query): Query<PageQuery>,
) -> Result<Json<EventPage>, ApiError> {
    let project = member_project(&ctx, id, principal.user_id()).await?;
    let (since, _) = horizon(&ctx, &project).await?;
    let events = ctx
        .db
        .history()
        .events(id, since, query.before, PAGE)
        .await?;
    let next = (events.len() as i64 == PAGE)
        .then(|| events.last().map(|e| e.id))
        .flatten();
    let mut ids: Vec<Uuid> = events.iter().filter_map(|e| e.user_id).collect();
    ids.sort();
    ids.dedup();
    let names: HashMap<Uuid, String> = ctx.db.history().names(&ids).await?;
    Ok(Json(EventPage {
        events: events
            .into_iter()
            .map(|e| ActivityEvent {
                id: e.id,
                kind: e.kind,
                user: e.user_id.map(|id| Person {
                    id,
                    name: names
                        .get(&id)
                        .cloned()
                        .unwrap_or_else(|| "Deleted user".into()),
                }),
                data: e.data,
                created_at: e.created_at,
            })
            .collect(),
        next,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hunks_number_lines_and_keep_context() {
        let old = "a\nb\nc\nd\ne\nf\ng\nh\n";
        let new = "a\nb\nc\nD\ne\nf\ng\nh\n";
        let (hunks, added, removed) = hunks(old, new);
        assert_eq!((added, removed), (1, 1));
        assert_eq!(hunks.len(), 1);
        let lines = &hunks[0].lines;
        assert_eq!(lines.first().map(|l| l.text.as_str()), Some("a"));
        let removed_line = lines
            .iter()
            .find(|l| l.op == "-")
            .map(|l| (l.old, l.text.as_str()));
        assert_eq!(removed_line, Some((Some(4), "d")));
    }

    #[test]
    fn labels_are_one_short_line() {
        assert_eq!(
            clean_label(Some("  Draft 1 ")).ok().flatten().as_deref(),
            Some("Draft 1")
        );
        assert!(clean_label(Some("a\nb")).is_err());
        assert!(clean_label(Some(&"x".repeat(201))).is_err());
        assert_eq!(clean_label(Some("   ")).ok().flatten(), None);
    }
}
