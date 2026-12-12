//! Project file tree: folders, text documents and binary files, uploads by
//! presigned URL, and file content.

use std::time::Duration as StdDuration;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::json;
use texink_contracts::{ApiError, ErrorCode, ProjectRole};
use texink_db::files::{Entry, EntryKind, NewEntry, NewUpload};
use texink_db::projects::MemberProject;
use texink_storage::{BlobHash, SignedRequest};
use time::{Duration, OffsetDateTime};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::routes::history::file_event;
use crate::routes::projects::member_project;
use crate::{ApiContext, Bucket, CurrentUser};

/// Largest single uploaded file.
pub const MAX_UPLOAD_BYTES: u64 = 100 * 1024 * 1024;
/// Largest file that becomes an editable text document.
/// Extensions opened as text, for other modules.
pub fn text_extensions() -> &'static [&'static str] {
    TEXT_EXTENSIONS
}

pub const MAX_DOC_BYTES: usize = 4 * 1024 * 1024;
const UPLOAD_TTL: Duration = Duration::days(1);
const URL_TTL: StdDuration = StdDuration::from_secs(15 * 60);

/// Extensions opened as editable text documents when the bytes are UTF-8.
const TEXT_EXTENSIONS: &[&str] = &[
    "tex",
    "ltx",
    "latex",
    "bib",
    "bst",
    "bbx",
    "cbx",
    "lbx",
    "cls",
    "sty",
    "clo",
    "def",
    "cfg",
    "fd",
    "dtx",
    "ins",
    "tikz",
    "pgf",
    "md",
    "markdown",
    "txt",
    "csv",
    "tsv",
    "dat",
    "json",
    "yaml",
    "yml",
    "xml",
    "lua",
    "py",
    "r",
    "rnw",
    "rtex",
    "asy",
    "gp",
    "gnuplot",
    "latexmkrc",
    "bbl",
    "ist",
    "gls",
    "glo",
    "nlo",
    "mtx",
    "log",
];

pub fn router() -> Router<ApiContext> {
    Router::new()
        .route("/projects/{id}/files", get(list_files).post(create_entry))
        .route(
            "/projects/{id}/files/{entry}",
            patch(update_entry).delete(delete_entry),
        )
        .route("/projects/{id}/files/{entry}/content", get(entry_content))
        .route("/projects/{id}/uploads", post(start_upload))
        .route(
            "/projects/{id}/uploads/{upload}/confirm",
            post(confirm_upload),
        )
        .route("/projects/{id}/storage", get(storage_usage))
        .route(
            "/blobs/{hash}",
            get(local_blob_get)
                .put(local_blob_put)
                .layer(DefaultBodyLimit::max(MAX_UPLOAD_BYTES as usize)),
        )
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Folder,
    Doc,
    File,
}

impl From<EntryKind> for Kind {
    fn from(k: EntryKind) -> Self {
        match k {
            EntryKind::Folder => Kind::Folder,
            EntryKind::Doc => Kind::Doc,
            EntryKind::File => Kind::File,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct FileEntry {
    pub id: Uuid,
    /// `null` for entries at the root of the project.
    pub parent_id: Option<Uuid>,
    pub kind: Kind,
    pub name: String,
    pub size: i64,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: OffsetDateTime,
}

impl From<Entry> for FileEntry {
    fn from(e: Entry) -> Self {
        Self {
            id: e.id,
            parent_id: e.parent_id,
            kind: e.kind.into(),
            name: e.name,
            size: e.size,
            updated_at: e.updated_at,
        }
    }
}

/// Checks a file or folder name: 1 to 255 bytes of UTF-8, no slash, no
/// control characters, not `.` or `..`.
pub fn validate_entry_name(name: &str) -> Result<&str, ApiError> {
    let bad = |why: &str| {
        Err(ApiError::new(
            ErrorCode::BadRequest,
            format!("invalid name: {why}"),
        ))
    };
    if name.is_empty() || name.trim().is_empty() {
        return bad("it cannot be empty");
    }
    if name.len() > 255 {
        return bad("it is limited to 255 bytes");
    }
    if name == "." || name == ".." {
        return bad("`.` and `..` are reserved");
    }
    if name.contains('/') || name.contains('\\') {
        return bad("it cannot contain a slash");
    }
    if name.chars().any(char::is_control) {
        return bad("it cannot contain control characters");
    }
    if name != name.trim() {
        return bad("it cannot start or end with spaces");
    }
    Ok(name)
}

/// Whether a file with this name and content becomes a text document.
pub fn is_text_document(name: &str, data: &[u8]) -> bool {
    let lower = name.to_ascii_lowercase();
    let ext = lower
        .rsplit_once('.')
        .map(|(_, e)| e)
        .unwrap_or(lower.as_str());
    let known = TEXT_EXTENSIONS.contains(&ext) || lower == ".latexmkrc";
    known && data.len() <= MAX_DOC_BYTES && std::str::from_utf8(data).is_ok() && !data.contains(&0)
}

async fn editable(
    ctx: &ApiContext,
    principal: &texink_auth::Principal,
    project: Uuid,
) -> Result<MemberProject, ApiError> {
    principal.require_write()?;
    let project = member_project(ctx, project, principal.user_id()).await?;
    if !ProjectRole::from(project.role).can_manage_files() {
        return Err(ApiError::new(
            ErrorCode::Forbidden,
            "your role cannot change files",
        ));
    }
    Ok(project)
}

/// The whole tree of a project as a flat list.
#[utoipa::path(get, path = "/api/v1/projects/{id}/files", tag = "files", security(("bearer" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, body = Vec<FileEntry>), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn list_files(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<FileEntry>>, ApiError> {
    member_project(&ctx, id, principal.user_id()).await?;
    let entries = ctx.db.files().list(id).await?;
    Ok(Json(entries.into_iter().map(FileEntry::from).collect()))
}

#[derive(Debug, Clone, Copy, Deserialize, ToSchema, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum NewKind {
    Folder,
    Doc,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateEntry {
    pub kind: NewKind,
    pub name: String,
    pub parent_id: Option<Uuid>,
    /// Initial text of a document.
    #[serde(default)]
    pub content: Option<String>,
}

/// Creates a folder or a text document.
#[utoipa::path(post, path = "/api/v1/projects/{id}/files", tag = "files", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = CreateEntry,
    responses((status = 201, body = FileEntry), (status = 409, body = texink_contracts::ErrorBody)))]
pub async fn create_entry(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<CreateEntry>,
) -> Result<(StatusCode, Json<FileEntry>), ApiError> {
    let project = editable(&ctx, &principal, id).await?;
    let name = validate_entry_name(&body.name)?;
    let entry = match body.kind {
        NewKind::Folder => {
            ctx.db
                .files()
                .create(
                    texink_contracts::new_id(),
                    id,
                    body.parent_id,
                    name,
                    principal.user_id(),
                    NewEntry::Folder,
                )
                .await?
        }
        NewKind::Doc => {
            let text = body.content.unwrap_or_default();
            if text.len() > MAX_DOC_BYTES {
                return Err(ApiError::new(
                    ErrorCode::PayloadTooLarge,
                    "the document is too large",
                ));
            }
            check_storage(&ctx, &project, text.len() as i64).await?;
            let doc_id = texink_contracts::new_id();
            let update = texink_collab::text::new_document_update(doc_id, &text);
            let entry = ctx
                .db
                .files()
                .create(
                    doc_id,
                    id,
                    body.parent_id,
                    name,
                    principal.user_id(),
                    NewEntry::Doc {
                        update: &update,
                        size: text.len() as i64,
                    },
                )
                .await?;
            maybe_set_main(&ctx, &project, &entry, &text).await?;
            entry
        }
    };
    let kind = if entry.kind == EntryKind::Folder {
        "folder"
    } else {
        "doc"
    };
    file_event(
        &ctx,
        id,
        principal.user_id(),
        "file.created",
        json!({ "name": entry.name, "kind": kind }),
    )
    .await;
    Ok((StatusCode::CREATED, Json(entry.into())))
}

/// Makes the first `.tex` file with `\documentclass` the main document when
/// the project has none.
async fn maybe_set_main(
    ctx: &ApiContext,
    project: &MemberProject,
    entry: &Entry,
    text: &str,
) -> Result<(), ApiError> {
    if project.main_document_id.is_none()
        && entry.kind == EntryKind::Doc
        && entry.name.to_ascii_lowercase().ends_with(".tex")
        && text.contains("\\documentclass")
    {
        ctx.db
            .projects()
            .update(
                project.id,
                texink_db::projects::ProjectChanges {
                    main_document_id: Some(Some(entry.id)),
                    ..Default::default()
                },
            )
            .await?;
    }
    Ok(())
}

/// Refuses with `limit_reached` (`storage`) when `adding` bytes would pass
/// the workspace's storage limit.
pub(crate) async fn check_storage(
    ctx: &ApiContext,
    project: &MemberProject,
    adding: i64,
) -> Result<(), ApiError> {
    let entitlements =
        texink_entitlements::resolve_for_workspace(&ctx.db, project.workspace_id).await?;
    let used = ctx.db.files().workspace_usage(project.workspace_id).await?;
    entitlements.check_limit("storage", used, adding, Some(entitlements.storage_bytes))
}

fn double_option<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateEntry {
    pub name: Option<String>,
    /// Destination folder; `null` moves to the root. Omit to stay in place.
    #[serde(default, deserialize_with = "double_option")]
    #[schema(value_type = Option<Uuid>)]
    pub parent_id: Option<Option<Uuid>>,
}

/// Renames or moves an entry.
#[utoipa::path(patch, path = "/api/v1/projects/{id}/files/{entry}", tag = "files",
    security(("bearer" = [])), params(("id" = Uuid, Path), ("entry" = Uuid, Path)),
    request_body = UpdateEntry,
    responses((status = 200, body = FileEntry), (status = 409, body = texink_contracts::ErrorBody)))]
pub async fn update_entry(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, entry_id)): Path<(Uuid, Uuid)>,
    Json(body): Json<UpdateEntry>,
) -> Result<Json<FileEntry>, ApiError> {
    editable(&ctx, &principal, id).await?;
    let current = ctx.db.files().get(id, entry_id).await?;
    let name = match body.name.as_deref() {
        Some(name) => validate_entry_name(name)?.to_owned(),
        None => current.name.clone(),
    };
    let parent = body.parent_id.unwrap_or(current.parent_id);
    let entry = ctx
        .db
        .files()
        .rename_move(id, entry_id, &name, parent)
        .await?;
    if name != current.name {
        file_event(
            &ctx,
            id,
            principal.user_id(),
            "file.renamed",
            json!({ "from": current.name, "to": name }),
        )
        .await;
    } else if parent != current.parent_id {
        file_event(
            &ctx,
            id,
            principal.user_id(),
            "file.moved",
            json!({ "name": name }),
        )
        .await;
    }
    Ok(Json(entry.into()))
}

/// Deletes an entry; a folder is deleted with everything in it.
#[utoipa::path(delete, path = "/api/v1/projects/{id}/files/{entry}", tag = "files",
    security(("bearer" = [])), params(("id" = Uuid, Path), ("entry" = Uuid, Path)),
    responses((status = 204), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn delete_entry(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, entry_id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    editable(&ctx, &principal, id).await?;
    let entry = ctx.db.files().get(id, entry_id).await?;
    ctx.db.files().delete(id, entry_id).await?;
    file_event(
        &ctx,
        id,
        principal.user_id(),
        "file.deleted",
        json!({ "name": entry.name }),
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum EntryContent {
    /// The current text of a document.
    Doc { text: String },
    /// A short-lived URL to download a binary file.
    File {
        url: String,
        size: i64,
        /// Media type guessed from the name, for previews.
        content_type: String,
    },
}

/// The content of a document, or a download URL for a binary file.
#[utoipa::path(get, path = "/api/v1/projects/{id}/files/{entry}/content", tag = "files",
    security(("bearer" = [])), params(("id" = Uuid, Path), ("entry" = Uuid, Path)),
    responses((status = 200, body = EntryContent), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn entry_content(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, entry_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<EntryContent>, ApiError> {
    member_project(&ctx, id, principal.user_id()).await?;
    Ok(Json(content(&ctx, id, entry_id).await?))
}

/// The content of an entry of a project the caller may read.
pub(crate) async fn content(
    ctx: &ApiContext,
    id: Uuid,
    entry_id: Uuid,
) -> Result<EntryContent, ApiError> {
    let entry = ctx.db.files().get(id, entry_id).await?;
    match entry.kind {
        EntryKind::Folder => Err(ApiError::new(
            ErrorCode::BadRequest,
            "a folder has no content",
        )),
        EntryKind::Doc => {
            let (doc, _) = texink_collab::load_project_doc(&ctx.db, id).await?;
            let text = texink_collab::text::read(&doc, entry.id);
            Ok(EntryContent::Doc { text })
        }
        EntryKind::File => {
            let sha = entry.blob_sha256.as_deref().unwrap_or_default();
            let hash = BlobHash::parse(sha).map_err(ApiError::internal)?;
            let url = ctx
                .storage
                .presign_get(&hash, URL_TTL)
                .await
                .map_err(ApiError::internal)?;
            Ok(EntryContent::File {
                url,
                size: entry.size,
                content_type: guess_type(&entry.name).into(),
            })
        }
    }
}

pub fn guess_type(name: &str) -> &'static str {
    let lower = name.to_ascii_lowercase();
    match lower.rsplit_once('.').map(|(_, e)| e) {
        Some("pdf") => "application/pdf",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("svg") => "image/svg+xml",
        Some("webp") => "image/webp",
        Some("eps" | "ps") => "application/postscript",
        _ => "application/octet-stream",
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct StartUpload {
    pub name: String,
    pub parent_id: Option<Uuid>,
    /// Size in bytes.
    pub size: u64,
    /// Lowercase hex SHA-256 of the content, computed by the browser.
    pub sha256: String,
    /// Replace an existing file with the same name instead of failing.
    #[serde(default)]
    pub replace: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PresignedRequestInfo {
    pub method: String,
    pub url: String,
    /// Headers the browser must send with exactly these values.
    pub headers: Vec<(String, String)>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct UploadTicket {
    pub upload_id: Uuid,
    /// Where to send the bytes. `null` when the server already has them,
    /// in which case the browser confirms right away.
    pub request: Option<PresignedRequestInfo>,
}

/// Starts an upload: checks name, size and quota, and returns a presigned
/// request for the bytes.
#[utoipa::path(post, path = "/api/v1/projects/{id}/uploads", tag = "files", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = StartUpload,
    responses((status = 201, body = UploadTicket), (status = 402, body = texink_contracts::ErrorBody),
              (status = 409, body = texink_contracts::ErrorBody), (status = 413, body = texink_contracts::ErrorBody)))]
pub async fn start_upload(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<StartUpload>,
) -> Result<(StatusCode, Json<UploadTicket>), ApiError> {
    ctx.limits
        .check(Bucket::Upload, &principal.user_id().to_string())?;
    let project = editable(&ctx, &principal, id).await?;
    let name = validate_entry_name(&body.name)?;
    let hash = BlobHash::parse(&body.sha256).map_err(|_| {
        ApiError::new(
            ErrorCode::BadRequest,
            "sha256 must be 64 lowercase hex digits",
        )
    })?;
    if body.size > MAX_UPLOAD_BYTES {
        return Err(ApiError::limit(
            ErrorCode::PayloadTooLarge,
            "upload_size",
            format!(
                "files are limited to {} MiB",
                MAX_UPLOAD_BYTES / 1024 / 1024
            ),
        ));
    }
    let existing = ctx.db.files().find_child(id, body.parent_id, name).await?;
    if existing
        .as_ref()
        .is_some_and(|e| !body.replace || e.kind == EntryKind::Folder)
    {
        return Err(ApiError::new(
            ErrorCode::NameTaken,
            "an entry with this name already exists here",
        ));
    }
    let size = body.size as i64;
    check_storage(&ctx, &project, size - existing.map_or(0, |e| e.size)).await?;

    let upload = ctx
        .db
        .files()
        .create_upload(NewUpload {
            user_id: principal.user_id(),
            project_id: Some(id),
            parent_id: body.parent_id,
            name,
            sha256: hash.as_str(),
            size,
            replace: body.replace,
            expires_at: OffsetDateTime::now_utc() + UPLOAD_TTL,
        })
        .await?;
    let present = ctx.storage.size(&hash).await.map_err(ApiError::internal)? == Some(body.size);
    let request = if present {
        None
    } else {
        let presigned = ctx
            .storage
            .presign_put(&hash, body.size, URL_TTL)
            .await
            .map_err(ApiError::internal)?;
        Some(PresignedRequestInfo {
            method: presigned.method.into(),
            url: presigned.url,
            headers: presigned.headers,
        })
    };
    Ok((
        StatusCode::CREATED,
        Json(UploadTicket {
            upload_id: upload.id,
            request,
        }),
    ))
}

/// Confirms an upload once the bytes are stored. The server checks the
/// stored size and content type before the file joins the project.
#[utoipa::path(post, path = "/api/v1/projects/{id}/uploads/{upload}/confirm", tag = "files",
    security(("bearer" = [])), params(("id" = Uuid, Path), ("upload" = Uuid, Path)),
    responses((status = 201, body = FileEntry), (status = 409, body = texink_contracts::ErrorBody)))]
pub async fn confirm_upload(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, upload_id)): Path<(Uuid, Uuid)>,
) -> Result<(StatusCode, Json<FileEntry>), ApiError> {
    let project = editable(&ctx, &principal, id).await?;
    let upload = ctx
        .db
        .files()
        .take_upload(upload_id, principal.user_id())
        .await?;
    if upload.project_id != Some(id) {
        return Err(ApiError::not_found("upload"));
    }
    let hash = BlobHash::parse(&upload.sha256).map_err(ApiError::internal)?;
    match ctx.storage.size(&hash).await.map_err(ApiError::internal)? {
        Some(size) if size as i64 == upload.size => {}
        Some(_) => {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                "the stored file has another size",
            ));
        }
        None => {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                "the file has not been uploaded yet",
            ));
        }
    }

    // Text files become editable documents; everything else stays binary.
    let text = if upload.size as usize <= MAX_DOC_BYTES
        && TEXT_EXTENSIONS
            .iter()
            .any(|e| upload.name.to_ascii_lowercase().ends_with(&format!(".{e}")))
    {
        let data = ctx.storage.get(&hash).await.map_err(ApiError::internal)?;
        if BlobHash::of(&data) != hash {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                "the stored content does not match its hash",
            ));
        }
        is_text_document(&upload.name, &data).then(|| String::from_utf8_lossy(&data).into_owned())
    } else {
        None
    };

    let existing = ctx
        .db
        .files()
        .find_child(id, upload.parent_id, &upload.name)
        .await?;
    let entry = match (existing, text) {
        (Some(old), _) if !upload.replace || old.kind == EntryKind::Folder => {
            return Err(ApiError::new(
                ErrorCode::NameTaken,
                "an entry with this name already exists here",
            ));
        }
        (Some(old), None) if old.kind == EntryKind::File => {
            ctx.db
                .files()
                .replace_blob(id, old.id, hash.as_str(), upload.size)
                .await?
        }
        (Some(old), text) => {
            // Replacing a document, or changing kind: delete and recreate.
            ctx.db.files().delete(id, old.id).await?;
            create_uploaded(&ctx, &project, &upload, &hash, text, principal.user_id()).await?
        }
        (None, text) => {
            create_uploaded(&ctx, &project, &upload, &hash, text, principal.user_id()).await?
        }
    };
    file_event(
        &ctx,
        id,
        principal.user_id(),
        "file.uploaded",
        json!({ "name": entry.name }),
    )
    .await;
    Ok((StatusCode::CREATED, Json(entry.into())))
}

async fn create_uploaded(
    ctx: &ApiContext,
    project: &MemberProject,
    upload: &texink_db::files::Upload,
    hash: &BlobHash,
    text: Option<String>,
    user: Uuid,
) -> Result<Entry, ApiError> {
    let files = ctx.db.files();
    let entry = match text {
        Some(text) => {
            let doc_id = texink_contracts::new_id();
            let update = texink_collab::text::new_document_update(doc_id, &text);
            let entry = files
                .create(
                    doc_id,
                    project.id,
                    upload.parent_id,
                    &upload.name,
                    user,
                    NewEntry::Doc {
                        update: &update,
                        size: text.len() as i64,
                    },
                )
                .await?;
            maybe_set_main(ctx, project, &entry, &text).await?;
            entry
        }
        None => {
            files
                .create(
                    texink_contracts::new_id(),
                    project.id,
                    upload.parent_id,
                    &upload.name,
                    user,
                    NewEntry::File {
                        sha256: hash.as_str(),
                        size: upload.size,
                    },
                )
                .await?
        }
    };
    Ok(entry)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct StorageUsage {
    /// Bytes used by every project of the workspace.
    pub used_bytes: i64,
    pub limit_bytes: i64,
}

/// Storage used by the workspace that holds this project, against its plan.
#[utoipa::path(get, path = "/api/v1/projects/{id}/storage", tag = "files", security(("bearer" = [])),
    params(("id" = Uuid, Path)), responses((status = 200, body = StorageUsage)))]
pub async fn storage_usage(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<StorageUsage>, ApiError> {
    let project = member_project(&ctx, id, principal.user_id()).await?;
    let entitlements =
        texink_entitlements::resolve_for_workspace(&ctx.db, project.workspace_id).await?;
    let used = ctx.db.files().workspace_usage(project.workspace_id).await?;
    Ok(Json(StorageUsage {
        used_bytes: used,
        limit_bytes: entitlements.storage_bytes,
    }))
}

#[derive(Debug, Deserialize)]
pub struct BlobQuery {
    op: String,
    size: Option<u64>,
    expires: i64,
    sig: String,
}

fn local_request(ctx: &ApiContext, hash: &str, q: &BlobQuery) -> Result<SignedRequest, ApiError> {
    let signer = ctx
        .storage
        .local_signer()
        .ok_or_else(|| ApiError::not_found("route"))?;
    signer
        .verify(hash, &q.op, q.size, q.expires, &q.sig)
        .ok_or_else(|| ApiError::new(ErrorCode::Forbidden, "invalid or expired link"))
}

/// Receives the bytes of an upload when storage is on local disk. The URL
/// comes from `start_upload`; the bytes must match its hash and size.
pub async fn local_blob_put(
    State(ctx): State<ApiContext>,
    Path(hash): Path<String>,
    Query(q): Query<BlobQuery>,
    body: Bytes,
) -> Result<StatusCode, ApiError> {
    let SignedRequest::Put { hash, size } = local_request(&ctx, &hash, &q)? else {
        return Err(ApiError::new(
            ErrorCode::Forbidden,
            "this link does not allow uploads",
        ));
    };
    if body.len() as u64 != size {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            "the body does not have the signed size",
        ));
    }
    if !ctx
        .db
        .files()
        .upload_pending(hash.as_str(), size as i64)
        .await?
    {
        return Err(ApiError::new(
            ErrorCode::Forbidden,
            "no upload is waiting for this file",
        ));
    }
    ctx.storage
        .put_verified(&hash, body)
        .await
        .map_err(|e| match e {
            texink_storage::StorageError::HashMismatch => ApiError::new(
                ErrorCode::BadRequest,
                "the body does not match the signed hash",
            ),
            other => ApiError::internal(other),
        })?;
    Ok(StatusCode::OK)
}

/// Serves a blob when storage is on local disk, for a signed URL.
pub async fn local_blob_get(
    State(ctx): State<ApiContext>,
    Path(hash): Path<String>,
    Query(q): Query<BlobQuery>,
) -> Result<Response, ApiError> {
    let SignedRequest::Get { hash } = local_request(&ctx, &hash, &q)? else {
        return Err(ApiError::new(
            ErrorCode::Forbidden,
            "this link does not allow downloads",
        ));
    };
    let data = ctx.storage.get(&hash).await.map_err(|e| match e {
        texink_storage::StorageError::NotFound => ApiError::not_found("file"),
        other => ApiError::internal(other),
    })?;
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=31536000, immutable"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("sandbox; default-src 'none'"),
    );
    Ok((headers, data).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entry_names() {
        for good in [
            "main.tex",
            "Figures",
            "é.png",
            ".latexmkrc",
            &"a".repeat(255),
        ] {
            assert!(validate_entry_name(good).is_ok(), "{good}");
        }
        for bad in [
            "",
            " ",
            ".",
            "..",
            "a/b",
            "a\\b",
            "x\ny",
            " lead",
            &"a".repeat(256),
        ] {
            assert!(validate_entry_name(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn text_detection() {
        assert!(is_text_document("main.tex", b"\\documentclass{article}"));
        assert!(is_text_document("refs.BIB", b"@article{a,}"));
        assert!(!is_text_document("main.tex", b"\xff\xfe"));
        assert!(!is_text_document("photo.png", b"plain"));
        assert!(!is_text_document("x.tex", b"a\0b"));
    }
}
