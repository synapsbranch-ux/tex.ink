//! Figures and images made by AI.
//!
//! A figure is TikZ or pgfplots code written by the strong model from a
//! description. The server compiles it alone as a sandboxed trial compile,
//! sends the errors back to the model until the preview builds (at most
//! three tries), and returns the code and the preview PDF. The editor
//! inserts the code only when the user approves it.
//!
//! An image comes from the image model, is stored in the project's
//! `images` folder and counts against the plan's monthly image quota. The
//! editor then inserts an `\includegraphics` line.
//!
//! Both answer with server-sent events, since they take longer than a
//! request may: `status` events, then one `done` or `error`.

use std::convert::Infallible;
use std::time::Duration;

use axum::extract::{Path, State};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use texink_ai::figure::{self, FigureRequest};
use texink_contracts::{ApiError, ErrorCode, ProjectRole};
use texink_db::ai::CreditBalance;
use texink_db::compiles::{Compile, CompileState};
use texink_db::files::{EntryKind, NewEntry};
use texink_db::projects::MemberProject;
use texink_storage::OutputKind;
use tokio::sync::mpsc;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::ratelimit::Bucket;
use crate::routes::compile::{output_url, queue_preview};
use crate::routes::files::check_storage;
use crate::routes::history::file_event;
use crate::routes::projects::member_project;
use crate::{ApiContext, CurrentUser};

const PREVIEW_FILE: &str = "texink-figure.tex";
const MAX_PROMPT_CHARS: usize = 2_000;
/// Reference pictures one image request may carry, and their size limit.
const MAX_REFERENCES: usize = 4;
const MAX_REFERENCE_BYTES: i64 = 10 * 1024 * 1024;
const IMAGE_FOLDER: &str = "images";
const ASPECT_RATIOS: [&str; 7] = ["1:1", "4:3", "3:2", "16:9", "3:4", "2:3", "9:16"];
const MAX_ERRORS: usize = 8;

pub fn router() -> Router<ApiContext> {
    Router::new()
        .route("/projects/{id}/ai/figure", post(generate_figure))
        .route("/projects/{id}/ai/image", post(generate_image))
}

/// The figure, once drawn (sent as the `done` event).
#[derive(Debug, Serialize, ToSchema)]
pub struct FigureResult {
    /// Preamble lines the figure needs (`\usepackage`, `\usetikzlibrary`, ...).
    pub preamble: Vec<String>,
    /// The `tikzpicture` environment.
    pub body: String,
    /// The preview built without errors.
    pub ok: bool,
    /// Errors of the last preview, when it did not build.
    pub errors: Vec<String>,
    /// Signed URL of the preview PDF (15 minutes).
    pub pdf_url: Option<String>,
    /// Model calls made, fixes included.
    pub attempts: usize,
    pub millicredits: i64,
    pub credits: CreditBalance,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ImageRequest {
    /// What the image shows.
    pub prompt: String,
    /// One of 1:1, 4:3, 3:2, 16:9, 3:4, 2:3, 9:16. Default 4:3.
    #[serde(default)]
    pub aspect_ratio: Option<String>,
    /// Project pictures (paths, PNG, JPEG or WebP, up to 4 of 10 MB) the
    /// image should follow: a style, a subject, a layout.
    #[serde(default)]
    pub references: Vec<String>,
}

/// The stored image (sent as the `done` event).
#[derive(Debug, Serialize, ToSchema)]
pub struct ImageResult {
    pub file_id: Uuid,
    /// Path from the project root, for `\includegraphics`.
    pub path: String,
    pub size: i64,
    pub millicredits: i64,
    pub credits: CreditBalance,
    /// Images the paying workspace has left this month; absent when the
    /// member's own key pays (no quota).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub images_left: Option<i64>,
}

fn sse(rx: mpsc::Receiver<(&'static str, Value)>) -> Response {
    let events = futures_util::stream::unfold(rx, |mut rx| async move {
        let (name, data) = rx.recv().await?;
        let event = Event::default()
            .event(name)
            .json_data(&data)
            .unwrap_or_else(|_| Event::default().event("error"));
        Some((Ok::<_, Infallible>(event), rx))
    });
    Sse::new(events)
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(10)))
        .into_response()
}

fn error_event(error: &ApiError) -> Value {
    match error {
        ApiError::Client {
            code,
            message,
            limit,
        } => json!({ "code": code, "message": message, "limit": limit }),
        ApiError::Internal(e) => {
            tracing::error!(error = %e, "AI figure or image failed");
            json!({ "code": "internal", "message": "something went wrong; try again" })
        }
    }
}

/// Draws a figure from a description (or changes the given code), checks
/// it with sandboxed preview compiles, and streams the result.
#[utoipa::path(post, path = "/api/v1/projects/{id}/ai/figure", tag = "ai", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = FigureRequest,
    responses((status = 200, content_type = "text/event-stream", body = FigureResult),
        (status = 400, body = texink_contracts::ErrorBody), (status = 402, body = texink_contracts::ErrorBody),
        (status = 403, body = texink_contracts::ErrorBody), (status = 404, body = texink_contracts::ErrorBody),
        (status = 429, body = texink_contracts::ErrorBody), (status = 503, body = texink_contracts::ErrorBody)))]
pub async fn generate_figure(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(request): Json<FigureRequest>,
) -> Result<Response, ApiError> {
    let user = principal.user_id();
    ctx.limits.check(Bucket::Ai, &user.to_string())?;
    principal.require_write()?;
    let project = member_project(&ctx, id, user).await?;
    if !ProjectRole::from(project.role).can_suggest() {
        return Err(ApiError::new(
            ErrorCode::Forbidden,
            "viewers cannot add figures",
        ));
    }
    request.validate()?;
    let access = ctx.ai.authorize(user, project.workspace_id).await?;
    let (tx, rx) = mpsc::channel(16);
    // The work continues if the browser goes away, so it is billed.
    tokio::spawn(async move {
        let result = draw(&ctx, &project, user, access, request, &tx).await;
        let _ = match result {
            Ok(done) => {
                tx.send(("done", serde_json::to_value(done).unwrap_or(Value::Null)))
                    .await
            }
            Err(error) => tx.send(("error", error_event(&error))).await,
        };
    });
    Ok(sse(rx))
}

async fn draw(
    ctx: &ApiContext,
    project: &MemberProject,
    user: Uuid,
    access: texink_ai::Access,
    request: FigureRequest,
    tx: &mpsc::Sender<(&'static str, Value)>,
) -> Result<FigureResult, ApiError> {
    let marker = Uuid::now_v7().simple().to_string();
    let mut messages = figure::messages(&request, &marker[20..]);
    let mut spent = 0;
    for attempt in 1..=figure::MAX_ATTEMPTS {
        let stage = if attempt == 1 { "drawing" } else { "fixing" };
        let _ = tx
            .send(("status", json!({ "stage": stage, "attempt": attempt })))
            .await;
        let (answer, millicredits, credits) = ctx
            .ai
            .figure_call(&access, project.id, messages.clone())
            .await?;
        spent += millicredits;
        let code = match figure::parse(&answer) {
            Ok(code) => code,
            Err(why) if attempt < figure::MAX_ATTEMPTS => {
                messages = figure::fix_messages(messages, &answer, &why);
                continue;
            }
            Err(_) => {
                return Err(ApiError::new(
                    ErrorCode::Unavailable,
                    "the AI did not produce a drawing; describe the figure differently",
                ));
            }
        };
        let _ = tx
            .send((
                "status",
                json!({ "stage": "compiling", "attempt": attempt }),
            ))
            .await;
        let compile =
            queue_preview(ctx, project, user, PREVIEW_FILE, &code.standalone(), &[]).await?;
        let compile = wait(ctx, project.id, compile).await?;
        let errors = errors_of(&compile);
        let built = compile.state == CompileState::Succeeded
            && compile
                .produced
                .as_ref()
                .is_some_and(|p| p.get("pdf").is_some_and(|v| !v.is_null()));
        let ok = built && errors.is_empty();
        if ok || attempt == figure::MAX_ATTEMPTS {
            let pdf_url = if built {
                Some(output_url(ctx, compile.id, OutputKind::Pdf).await?)
            } else {
                None
            };
            let errors = if ok {
                Vec::new()
            } else if errors.is_empty() {
                vec![
                    compile
                        .detail
                        .clone()
                        .unwrap_or_else(|| "the preview did not build".into()),
                ]
            } else {
                errors
            };
            return Ok(FigureResult {
                preamble: code.preamble,
                body: code.body,
                ok,
                errors,
                pdf_url,
                attempts: attempt,
                millicredits: spent,
                credits,
            });
        }
        let problems = if errors.is_empty() {
            compile
                .detail
                .clone()
                .unwrap_or_else(|| "no PDF was produced".into())
        } else {
            errors.join("\n")
        };
        messages = figure::fix_messages(messages, &answer, &problems);
    }
    Err(ApiError::new(
        ErrorCode::Unavailable,
        "the figure could not be drawn",
    ))
}

/// Waits for a compile to finish.
pub(crate) async fn wait(
    ctx: &ApiContext,
    project: Uuid,
    compile: Compile,
) -> Result<Compile, ApiError> {
    let deadline = tokio::time::Instant::now()
        + Duration::from_secs(u64::try_from(compile.timeout_secs).unwrap_or(240) + 120);
    let mut delay = Duration::from_millis(250);
    loop {
        tokio::time::sleep(delay).await;
        delay = (delay * 3 / 2).min(Duration::from_secs(2));
        let current = ctx.db.compiles().get(project, compile.id).await?;
        if current.state.is_finished() {
            return Ok(current);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(ApiError::new(
                ErrorCode::Unavailable,
                "the preview took too long to compile",
            ));
        }
    }
}

/// Error lines of a compile, for the model and the user.
fn errors_of(compile: &Compile) -> Vec<String> {
    let Some(Value::Array(entries)) = &compile.entries else {
        return Vec::new();
    };
    entries
        .iter()
        .filter(|e| e["level"].as_str() == Some("error"))
        .take(MAX_ERRORS)
        .map(|e| {
            let mut line = match e["line"].as_u64() {
                Some(n) => format!("line {n}: "),
                None => String::new(),
            };
            line.push_str(e["message"].as_str().unwrap_or("error"));
            if let Some(context) = e["context"].as_str() {
                let context: String = context.chars().take(200).collect();
                line.push_str(&format!(" ({context})"));
            }
            line
        })
        .collect()
}

/// Generates an image, stores it in the project's `images` folder and
/// streams where it is.
#[utoipa::path(post, path = "/api/v1/projects/{id}/ai/image", tag = "ai", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = ImageRequest,
    responses((status = 200, content_type = "text/event-stream", body = ImageResult),
        (status = 400, body = texink_contracts::ErrorBody), (status = 402, body = texink_contracts::ErrorBody),
        (status = 403, body = texink_contracts::ErrorBody), (status = 404, body = texink_contracts::ErrorBody),
        (status = 429, body = texink_contracts::ErrorBody), (status = 503, body = texink_contracts::ErrorBody)))]
pub async fn generate_image(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(request): Json<ImageRequest>,
) -> Result<Response, ApiError> {
    let user = principal.user_id();
    ctx.limits.check(Bucket::Ai, &user.to_string())?;
    principal.require_write()?;
    let project = member_project(&ctx, id, user).await?;
    if !ProjectRole::from(project.role).can_manage_files() {
        return Err(ApiError::new(
            ErrorCode::Forbidden,
            "only editors can add images",
        ));
    }
    let prompt = request.prompt.trim().to_owned();
    if prompt.is_empty() || prompt.chars().count() > MAX_PROMPT_CHARS {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            format!("describe the image in 1 to {MAX_PROMPT_CHARS} characters"),
        ));
    }
    let aspect = request.aspect_ratio.unwrap_or_else(|| "4:3".into());
    if !ASPECT_RATIOS.contains(&aspect.as_str()) {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            format!("aspect_ratio must be one of {}", ASPECT_RATIOS.join(", ")),
        ));
    }
    let references = reference_pictures(&ctx, project.id, &request.references).await?;
    let access = ctx.ai.authorize(user, project.workspace_id).await?;
    if ctx.ai.images_left(&access).await? == Some(0) {
        return Err(ApiError::limit(
            ErrorCode::LimitReached,
            "images_monthly",
            format!(
                "you have generated the {} images your plan allows this month",
                access.images_monthly
            ),
        ));
    }
    // Room for a typical image, checked again with the real size.
    check_storage(&ctx, &project, 1024 * 1024).await?;
    let (tx, rx) = mpsc::channel(8);
    tokio::spawn(async move {
        let _ = tx.send(("status", json!({ "stage": "generating" }))).await;
        let result = make_image(&ctx, &project, user, &access, &prompt, &aspect, &references).await;
        let _ = match result {
            Ok(done) => {
                tx.send(("done", serde_json::to_value(done).unwrap_or(Value::Null)))
                    .await
            }
            Err(error) => tx.send(("error", error_event(&error))).await,
        };
    });
    Ok(sse(rx))
}

/// Loads reference pictures from the project as `data:` URLs.
async fn reference_pictures(
    ctx: &ApiContext,
    project: Uuid,
    paths: &[String],
) -> Result<Vec<String>, ApiError> {
    use base64::Engine as _;
    if paths.is_empty() {
        return Ok(Vec::new());
    }
    if paths.len() > MAX_REFERENCES {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            format!("use at most {MAX_REFERENCES} reference pictures"),
        ));
    }
    let entries = ctx.db.files().list(project).await?;
    let by_path = crate::routes::compile::paths(&entries);
    let mut urls = Vec::with_capacity(paths.len());
    for path in paths {
        let bad = |why: &str| ApiError::new(ErrorCode::BadRequest, format!("{path}: {why}"));
        let entry = entries
            .iter()
            .find(|e| e.kind == EntryKind::File && by_path.get(&e.id) == Some(path))
            .ok_or_else(|| bad("not a picture of this project"))?;
        if entry.size > MAX_REFERENCE_BYTES {
            return Err(bad("reference pictures must be 10 MB or less"));
        }
        let hash = entry
            .blob_sha256
            .as_deref()
            .ok_or_else(|| bad("not a picture of this project"))?;
        let data = ctx
            .storage
            .get(&texink_storage::BlobHash::parse(hash).map_err(ApiError::internal)?)
            .await
            .map_err(ApiError::internal)?;
        let media_type = if data.starts_with(b"\x89PNG") {
            "image/png"
        } else if data.starts_with(&[0xFF, 0xD8, 0xFF]) {
            "image/jpeg"
        } else if data.len() > 12 && &data[..4] == b"RIFF" && &data[8..12] == b"WEBP" {
            "image/webp"
        } else {
            return Err(bad("reference pictures must be PNG, JPEG or WebP"));
        };
        let encoded = base64::engine::general_purpose::STANDARD.encode(&data);
        urls.push(format!("data:{media_type};base64,{encoded}"));
    }
    Ok(urls)
}

async fn make_image(
    ctx: &ApiContext,
    project: &MemberProject,
    user: Uuid,
    access: &texink_ai::Access,
    prompt: &str,
    aspect: &str,
    references: &[String],
) -> Result<ImageResult, ApiError> {
    let (image, millicredits, credits) = ctx
        .ai
        .image(access, project.id, prompt, aspect, references)
        .await?;
    let size = image.bytes.len() as i64;
    check_storage(ctx, project, size).await?;
    let extension = match image.media_type.as_str() {
        "image/jpeg" => "jpg",
        "image/webp" => "webp",
        _ => "png",
    };
    let entries = ctx.db.files().list(project.id).await?;
    let folder = match entries
        .iter()
        .find(|e| e.parent_id.is_none() && e.kind == EntryKind::Folder && e.name == IMAGE_FOLDER)
    {
        Some(folder) => folder.id,
        None => {
            ctx.db
                .files()
                .create(
                    texink_contracts::new_id(),
                    project.id,
                    None,
                    IMAGE_FOLDER,
                    user,
                    NewEntry::Folder,
                )
                .await?
                .id
        }
    };
    let taken: Vec<&str> = entries
        .iter()
        .filter(|e| e.parent_id == Some(folder))
        .map(|e| e.name.as_str())
        .collect();
    let stem = slug(prompt);
    let name = (1..)
        .map(|n| {
            if n == 1 {
                format!("{stem}.{extension}")
            } else {
                format!("{stem}-{n}.{extension}")
            }
        })
        .find(|candidate| !taken.contains(&candidate.as_str()))
        .unwrap_or_else(|| format!("{stem}.{extension}"));
    let hash = ctx
        .storage
        .put(image.bytes.into())
        .await
        .map_err(ApiError::internal)?;
    let entry = ctx
        .db
        .files()
        .create(
            texink_contracts::new_id(),
            project.id,
            Some(folder),
            &name,
            user,
            NewEntry::File {
                sha256: hash.as_str(),
                size,
            },
        )
        .await?;
    file_event(
        ctx,
        project.id,
        user,
        "file.created",
        json!({ "name": entry.name, "kind": "file", "generated": true }),
    )
    .await;
    let images_left = ctx.ai.images_left(access).await?;
    Ok(ImageResult {
        file_id: entry.id,
        path: format!("{IMAGE_FOLDER}/{name}"),
        size,
        millicredits,
        credits,
        images_left,
    })
}

/// A file name from the first words of a prompt: `a-red-panda-astronaut`.
fn slug(prompt: &str) -> String {
    let words: Vec<String> = prompt
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(5)
        .map(str::to_ascii_lowercase)
        .collect();
    let slug = words.join("-");
    if slug.is_empty() {
        "generated-image".into()
    } else {
        slug.chars().take(48).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::slug;

    #[test]
    fn slugs() {
        assert_eq!(
            slug("A red panda, astronaut in space!"),
            "a-red-panda-astronaut-in"
        );
        assert_eq!(slug("日本"), "generated-image");
    }
}
