//! Zip import, zip download and project copy.

use std::io::{Seek, SeekFrom, Write};
use std::time::Duration as StdDuration;

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use texink_contracts::{ApiError, ErrorCode};
use texink_db::files::{EntryKind, NewUpload, TreeContent, TreeItem};
use texink_db::projects::{Compiler, NewProject, ProjectChanges};
use texink_ingest::detect::{self, DetectedCompiler};
use texink_ingest::zip_export::ZipBuilder;
use texink_ingest::zip_import::{ImportError, ZipLimits, scan};
use texink_storage::BlobHash;
use time::{Duration, OffsetDateTime};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::routes::files::{MAX_DOC_BYTES, PresignedRequestInfo, UploadTicket, is_text_document};
use crate::routes::projects::{Project, member_project, validate_name};
use crate::{ApiContext, Bucket, CurrentUser};

/// A file taken out of an archive: its path components and its bytes.
type ExtractedFile = (Vec<String>, Vec<u8>);

pub fn router() -> Router<ApiContext> {
    Router::new()
        .route("/imports/zip", post(start_zip_import))
        .route("/imports/zip/{upload}/confirm", post(confirm_zip_import))
        .route("/projects/{id}/download", get(download_zip))
        .route("/projects/{id}/copy", post(copy_project))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct StartZipImport {
    /// Size of the archive in bytes, at most 500 MiB.
    pub size: u64,
    /// Lowercase hex SHA-256 of the archive.
    pub sha256: String,
    /// File name of the archive; the project name defaults to it.
    pub file_name: String,
}

/// Starts a zip import: returns a presigned request for the archive.
#[utoipa::path(post, path = "/api/v1/imports/zip", tag = "projects", security(("bearer" = [])),
    request_body = StartZipImport,
    responses((status = 201, body = UploadTicket), (status = 413, body = texink_contracts::ErrorBody)))]
pub async fn start_zip_import(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Json(body): Json<StartZipImport>,
) -> Result<(StatusCode, Json<UploadTicket>), ApiError> {
    principal.require_write()?;
    ctx.limits
        .check(Bucket::Upload, &principal.user_id().to_string())?;
    let limits = ZipLimits::default();
    if body.size > limits.max_archive_bytes {
        return Err(ApiError::limit(
            ErrorCode::PayloadTooLarge,
            "import_size",
            "archives are limited to 500 MiB",
        ));
    }
    let hash = BlobHash::parse(&body.sha256).map_err(|_| {
        ApiError::new(
            ErrorCode::BadRequest,
            "sha256 must be 64 lowercase hex digits",
        )
    })?;
    let name = body.file_name.trim();
    let upload = ctx
        .db
        .files()
        .create_upload(NewUpload {
            user_id: principal.user_id(),
            project_id: None,
            parent_id: None,
            name: if name.is_empty() {
                "Imported project"
            } else {
                name
            },
            sha256: hash.as_str(),
            size: body.size as i64,
            replace: false,
            expires_at: OffsetDateTime::now_utc() + Duration::days(1),
        })
        .await?;
    let present = ctx.storage.size(&hash).await.map_err(ApiError::internal)? == Some(body.size);
    let request = if present {
        None
    } else {
        let p = ctx
            .storage
            .presign_put(&hash, body.size, StdDuration::from_secs(3600))
            .await
            .map_err(ApiError::internal)?;
        Some(PresignedRequestInfo {
            method: p.method.into(),
            url: p.url,
            headers: p.headers,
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

#[derive(Debug, Deserialize, ToSchema, Default)]
pub struct ConfirmZipImport {
    /// Project name; defaults to the archive name without `.zip`.
    pub name: Option<String>,
    /// Workspace for the project; defaults to the personal workspace.
    pub workspace_id: Option<Uuid>,
}

fn import_error(e: ImportError) -> ApiError {
    let code = match e {
        ImportError::ArchiveTooLarge(_)
        | ImportError::FileTooLarge { .. }
        | ImportError::TotalTooLarge(_) => ErrorCode::PayloadTooLarge,
        _ => ErrorCode::BadRequest,
    };
    ApiError::new(code, e.to_string())
}

/// Unpacks an uploaded archive into a new project. The archive is checked
/// before anything is stored: sizes, entry count, compression ratio, path
/// traversal, symlinks and names.
#[utoipa::path(post, path = "/api/v1/imports/zip/{upload}/confirm", tag = "projects",
    security(("bearer" = [])), params(("upload" = Uuid, Path)), request_body = ConfirmZipImport,
    responses((status = 201, body = Project), (status = 400, body = texink_contracts::ErrorBody),
              (status = 402, body = texink_contracts::ErrorBody)))]
pub async fn confirm_zip_import(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(upload_id): Path<Uuid>,
    body: Option<Json<ConfirmZipImport>>,
) -> Result<(StatusCode, Json<Project>), ApiError> {
    principal.require_write()?;
    let me = principal.user_id();
    let body = body.map(|Json(b)| b).unwrap_or_default();
    let upload = ctx.db.files().take_upload(upload_id, me).await?;
    if upload.project_id.is_some() {
        return Err(ApiError::not_found("upload"));
    }
    let hash = BlobHash::parse(&upload.sha256).map_err(ApiError::internal)?;
    let archive = match ctx.storage.get(&hash).await {
        Ok(bytes) if bytes.len() as i64 == upload.size => bytes,
        Ok(_) | Err(texink_storage::StorageError::NotFound) => {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                "the archive has not been uploaded yet",
            ));
        }
        Err(e) => return Err(ApiError::internal(e)),
    };
    // The archive itself is not kept: the sweeper removes it later.
    ctx.db
        .files()
        .register_orphan(hash.as_str(), upload.size)
        .await?;

    let workspace_id = match body.workspace_id {
        Some(w) if ctx.db.workspaces().is_member(w, me).await? => w,
        Some(_) => return Err(ApiError::not_found("workspace")),
        None => ctx.db.users().personal_workspace(me).await?,
    };

    // Unpack on a blocking thread, spooling the archive to a temporary file
    // so extraction reads from disk with one entry in memory at a time.
    let extracted = tokio::task::spawn_blocking(move || -> Result<Vec<ExtractedFile>, ApiError> {
        let mut file = tempfile::tempfile().map_err(ApiError::internal)?;
        file.write_all(&archive).map_err(ApiError::internal)?;
        drop(archive);
        let len = file.stream_position().map_err(ApiError::internal)?;
        file.seek(SeekFrom::Start(0)).map_err(ApiError::internal)?;
        let mut zip = scan(file, len, &ZipLimits::default()).map_err(import_error)?;
        let items = zip.items.clone();
        let mut out = Vec::with_capacity(items.len());
        for item in &items {
            out.push((item.path.clone(), zip.read(item).map_err(import_error)?));
        }
        Ok(out)
    })
    .await
    .map_err(ApiError::internal)??;

    let entitlements = texink_entitlements::resolve_for_workspace(&ctx.db, workspace_id).await?;
    let total: i64 = extracted.iter().map(|(_, d)| d.len() as i64).sum();
    let used = ctx.db.files().workspace_usage(workspace_id).await?;
    entitlements.check_limit("storage", used, total, Some(entitlements.storage_bytes))?;

    let mut tree = Vec::with_capacity(extracted.len());
    let mut texts = Vec::new();
    for (path, data) in extracted {
        let name = path.last().cloned().unwrap_or_default();
        if is_text_document(&name, &data) && data.len() <= MAX_DOC_BYTES {
            let text = String::from_utf8_lossy(&data).into_owned();
            let id = texink_contracts::new_id();
            let update = texink_collab::text::new_document_update(id, &text);
            texts.push((path.join("/"), text));
            tree.push(TreeItem {
                id,
                path,
                content: TreeContent::Doc {
                    update,
                    size: data.len() as i64,
                },
            });
        } else {
            let size = data.len() as i64;
            let sha = ctx
                .storage
                .put(data.into())
                .await
                .map_err(ApiError::internal)?;
            tree.push(TreeItem {
                id: texink_contracts::new_id(),
                path,
                content: TreeContent::File {
                    sha256: sha.to_string(),
                    size,
                },
            });
        }
    }

    let default_name = upload
        .name
        .trim_end_matches(".zip")
        .trim_end_matches(".ZIP")
        .to_owned();
    let name = validate_name(body.name.as_deref().unwrap_or(&default_name))?.to_owned();
    let main = detect::main_document(&texts).cloned();
    let compiler = match main.as_ref().map(|(_, text)| detect::compiler(text)) {
        Some(DetectedCompiler::Xelatex) => Compiler::Xelatex,
        Some(DetectedCompiler::Lualatex) => Compiler::Lualatex,
        Some(DetectedCompiler::Latex) => Compiler::Latex,
        _ => Compiler::Pdflatex,
    };
    let project_id = ctx
        .db
        .projects()
        .create(NewProject {
            workspace_id,
            owner_id: me,
            name: &name,
            compiler,
        })
        .await?;
    let created = match ctx.db.files().create_tree(project_id, me, &tree).await {
        Ok(created) => created,
        Err(e) => {
            ctx.db.projects().delete(project_id).await?;
            return Err(e.into());
        }
    };
    if let Some((main_path, _)) = main
        && let Some((_, entry)) = created.iter().find(|(p, _)| *p == main_path)
    {
        ctx.db
            .projects()
            .update(
                project_id,
                ProjectChanges {
                    main_document_id: Some(Some(entry.id)),
                    ..Default::default()
                },
            )
            .await?;
    }
    tracing::info!(project = %project_id, files = created.len(), "zip imported");
    crate::history::first_version(&ctx.db, project_id, me).await;
    Ok((
        StatusCode::CREATED,
        Json(member_project(&ctx, project_id, me).await?.into()),
    ))
}

/// Downloads the current project as a zip archive.
#[utoipa::path(get, path = "/api/v1/projects/{id}/download", tag = "projects",
    security(("bearer" = [])), params(("id" = Uuid, Path)),
    responses((status = 200, content_type = "application/zip"), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn download_zip(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Response, ApiError> {
    let project = member_project(&ctx, id, principal.user_id()).await?;
    let files = project_files(&ctx, id).await?;
    let bytes = zip_files(files).await?;

    let file_name: String = project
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
    let disposition = format!("attachment; filename=\"{file_name}.zip\"");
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

#[derive(Debug, Deserialize, ToSchema)]
pub struct CopyProject {
    pub name: String,
    /// Where the copy goes: a team the caller belongs to. Defaults to the
    /// caller's personal workspace.
    #[serde(default)]
    pub workspace_id: Option<Uuid>,
}

/// Copies a project the caller can read into their personal workspace or
/// one of their teams (how members start from a team template).
#[utoipa::path(post, path = "/api/v1/projects/{id}/copy", tag = "projects", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = CopyProject,
    responses((status = 201, body = Project), (status = 402, body = texink_contracts::ErrorBody)))]
pub async fn copy_project(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<CopyProject>,
) -> Result<(StatusCode, Json<Project>), ApiError> {
    principal.require_write()?;
    let me = principal.user_id();
    member_project(&ctx, id, me).await?;
    let name = validate_name(&body.name)?;
    let workspace_id = match body.workspace_id {
        Some(w) => {
            if !ctx.db.workspaces().is_member(w, me).await? {
                return Err(ApiError::not_found("workspace"));
            }
            w
        }
        None => ctx.db.users().personal_workspace(me).await?,
    };
    let entitlements = texink_entitlements::resolve_for_workspace(&ctx.db, workspace_id).await?;
    let size: i64 = ctx.db.files().list(id).await?.iter().map(|e| e.size).sum();
    let used = ctx.db.files().workspace_usage(workspace_id).await?;
    entitlements.check_limit("storage", used, size, Some(entitlements.storage_bytes))?;
    let (source_doc, _) = texink_collab::load_project_doc(&ctx.db, id).await?;
    let copy = ctx
        .db
        .projects()
        .copy(
            id,
            NewProject {
                workspace_id,
                owner_id: me,
                name,
                compiler: Compiler::Pdflatex,
            },
            |ids| Some(texink_collab::text::copy_texts(&source_doc, ids)),
        )
        .await?;
    super::teams::project_placed(&ctx, copy, workspace_id).await;
    crate::history::first_version(&ctx.db, copy, me).await;
    Ok((
        StatusCode::CREATED,
        Json(member_project(&ctx, copy, me).await?.into()),
    ))
}

/// The files of a project as `(path, contents)`; folders have no contents.
pub(crate) async fn project_files(
    ctx: &ApiContext,
    id: Uuid,
) -> Result<Vec<(String, Option<Vec<u8>>)>, ApiError> {
    let entries = ctx.db.files().list(id).await?;
    let by_id: std::collections::HashMap<Uuid, &texink_db::files::Entry> =
        entries.iter().map(|e| (e.id, e)).collect();
    let path_of = |entry: &texink_db::files::Entry| {
        let mut parts = vec![entry.name.clone()];
        let mut parent = entry.parent_id;
        while let Some(p) = parent.and_then(|p| by_id.get(&p)) {
            parts.push(p.name.clone());
            parent = p.parent_id;
        }
        parts.reverse();
        parts.join("/")
    };

    let (doc, _) = texink_collab::load_project_doc(&ctx.db, id).await?;
    let mut files = Vec::with_capacity(entries.len());
    for entry in &entries {
        let path = path_of(entry);
        match entry.kind {
            EntryKind::Folder => files.push((format!("{path}/"), None)),
            EntryKind::Doc => {
                let text = texink_collab::text::read(&doc, entry.id);
                files.push((path, Some(text.into_bytes())));
            }
            EntryKind::File => {
                let hash = BlobHash::parse(entry.blob_sha256.as_deref().unwrap_or_default())
                    .map_err(ApiError::internal)?;
                let data = ctx.storage.get(&hash).await.map_err(ApiError::internal)?;
                files.push((path, Some(data.to_vec())));
            }
        }
    }
    Ok(files)
}

/// Builds a zip archive of `(path, contents)` off the async threads.
pub(crate) async fn zip_files(files: Vec<(String, Option<Vec<u8>>)>) -> Result<Vec<u8>, ApiError> {
    tokio::task::spawn_blocking(move || -> Result<Vec<u8>, ApiError> {
        let mut builder = ZipBuilder::new(std::io::Cursor::new(Vec::new()));
        for (path, data) in files {
            match data {
                None => builder.add_dir(&path),
                Some(data) => builder.add_file(&path, &data),
            }
            .map_err(ApiError::internal)?;
        }
        Ok(builder.finish().map_err(ApiError::internal)?.into_inner())
    })
    .await
    .map_err(ApiError::internal)?
}
