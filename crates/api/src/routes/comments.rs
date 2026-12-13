//! Review comments (R1): threads anchored to a range of a document, with
//! replies, resolve and reopen, assignment, mentions, edit and delete.
//!
//! Reviewers, editors and owners comment; viewers read. Members edit their
//! own comments; the owner can delete anyone's. Every change is announced to
//! the project's live editors as a `comment` event on the collaboration
//! socket.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;
use texink_contracts::{ApiError, ErrorCode, ProjectRole};
use texink_db::DbError;
use texink_db::comments::{CommentThread, Deleted, NewThread};
use texink_db::projects::{MemberProject, ProjectMember};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::routes::projects::member_project;
use crate::{ApiContext, CurrentUser, notify};
use texink_db::notifications::Kind;

const MAX_BODY: usize = 10_000;
const MAX_QUOTE: usize = 1_000;
const MAX_ANCHOR: usize = 512;
const MAX_MENTIONS: usize = 20;

pub fn router() -> Router<ApiContext> {
    Router::new()
        .route("/projects/{id}/members", get(list_members))
        .route(
            "/projects/{id}/comments",
            get(list_threads).post(create_thread),
        )
        .route(
            "/projects/{id}/comments/{thread}",
            get(get_thread).patch(update_thread).delete(delete_thread),
        )
        .route("/projects/{id}/comments/{thread}/replies", post(reply))
        .route(
            "/projects/{id}/comments/{thread}/replies/{comment}",
            patch(edit_comment).delete(delete_comment),
        )
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewCommentThread {
    pub file_id: Uuid,
    /// Base64 Yjs relative position of the range start.
    pub start: String,
    /// Base64 Yjs relative position of the range end.
    pub end: String,
    /// The commented text (cut to 1,000 characters).
    #[serde(default)]
    pub quote: String,
    /// The suggestion this thread discusses.
    #[serde(default)]
    pub suggestion_id: Option<Uuid>,
    pub body: String,
    /// Members mentioned with `@`.
    #[serde(default)]
    pub mentions: Vec<Uuid>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CommentBody {
    pub body: String,
    #[serde(default)]
    pub mentions: Vec<Uuid>,
}

/// Fields to change; absent fields stay as they are.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ThreadUpdate {
    #[serde(default)]
    pub resolved: Option<bool>,
    /// A member's id, or `null` to unassign.
    #[serde(default, deserialize_with = "present")]
    #[schema(value_type = Option<Uuid>)]
    pub assignee_id: Option<Option<Uuid>>,
}

/// Tells `"assignee_id": null` (unassign) from an absent field.
fn present<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<Uuid>>, D::Error> {
    Option::<Uuid>::deserialize(d).map(Some)
}

async fn project(ctx: &ApiContext, id: Uuid, user_id: Uuid) -> Result<MemberProject, ApiError> {
    member_project(ctx, id, user_id).await
}

fn require_comment(project: &MemberProject) -> Result<(), ApiError> {
    if ProjectRole::from(project.role).can_comment() {
        Ok(())
    } else {
        Err(ApiError::new(
            ErrorCode::Forbidden,
            "viewers cannot comment",
        ))
    }
}

fn is_owner(project: &MemberProject) -> bool {
    ProjectRole::from(project.role).can_manage_project()
}

fn limit(error: DbError) -> ApiError {
    match error {
        DbError::Conflict(what) => ApiError::new(ErrorCode::LimitReached, what),
        other => other.into(),
    }
}

fn body(text: &str) -> Result<&str, ApiError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(ApiError::new(ErrorCode::BadRequest, "write a comment"));
    }
    if text.chars().count() > MAX_BODY {
        return Err(ApiError::new(
            ErrorCode::PayloadTooLarge,
            "a comment holds at most 10,000 characters",
        ));
    }
    Ok(text)
}

/// Mentions must name members of the project; duplicates are dropped.
pub(crate) async fn mentions(
    ctx: &ApiContext,
    project_id: Uuid,
    ids: &[Uuid],
) -> Result<Vec<Uuid>, ApiError> {
    let mut out: Vec<Uuid> = Vec::new();
    for id in ids {
        if !out.contains(id) {
            out.push(*id);
        }
    }
    if out.len() > MAX_MENTIONS {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            "mention at most 20 people",
        ));
    }
    if out.is_empty() {
        return Ok(out);
    }
    let members = ctx.db.projects().members(project_id).await?;
    if out
        .iter()
        .any(|id| !members.iter().any(|m| m.user_id == *id))
    {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            "only members of the project can be mentioned",
        ));
    }
    Ok(out)
}

fn anchor(value: &str) -> Result<&str, ApiError> {
    let ok = !value.is_empty()
        && value.len() <= MAX_ANCHOR
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='));
    if ok {
        Ok(value)
    } else {
        Err(ApiError::new(ErrorCode::BadRequest, "invalid anchor"))
    }
}

/// Opens the project at the thread.
fn thread_url(project: Uuid, thread: Uuid) -> String {
    format!("/project/{project}?panel=review&thread={thread}")
}

async fn announce(ctx: &ApiContext, project_id: Uuid, thread_id: Uuid, deleted: bool) {
    let event = json!({ "type": "comment", "thread_id": thread_id, "deleted": deleted });
    if let Err(error) = ctx.db.comments().notify(project_id, &event).await {
        tracing::warn!(%error, "could not announce a comment change");
    }
}

/// Members of the project, for mentions and assignment.
#[utoipa::path(get, path = "/api/v1/projects/{id}/members", tag = "comments",
    security(("bearer" = [])), params(("id" = Uuid, Path)),
    responses((status = 200, body = Vec<ProjectMember>), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn list_members(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<ProjectMember>>, ApiError> {
    project(&ctx, id, principal.user_id()).await?;
    Ok(Json(ctx.db.projects().members(id).await?))
}

#[utoipa::path(get, path = "/api/v1/projects/{id}/comments", tag = "comments",
    security(("bearer" = [])), params(("id" = Uuid, Path)),
    responses((status = 200, body = Vec<CommentThread>), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn list_threads(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<CommentThread>>, ApiError> {
    project(&ctx, id, principal.user_id()).await?;
    Ok(Json(ctx.db.comments().threads(id).await?))
}

#[utoipa::path(get, path = "/api/v1/projects/{id}/comments/{thread}", tag = "comments",
    security(("bearer" = [])), params(("id" = Uuid, Path), ("thread" = Uuid, Path)),
    responses((status = 200, body = CommentThread), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn get_thread(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, thread)): Path<(Uuid, Uuid)>,
) -> Result<Json<CommentThread>, ApiError> {
    project(&ctx, id, principal.user_id()).await?;
    Ok(Json(ctx.db.comments().thread(id, thread).await?))
}

#[utoipa::path(post, path = "/api/v1/projects/{id}/comments", tag = "comments",
    security(("bearer" = [])), params(("id" = Uuid, Path)), request_body = NewCommentThread,
    responses((status = 201, body = CommentThread), (status = 400, body = texink_contracts::ErrorBody),
        (status = 402, body = texink_contracts::ErrorBody), (status = 403, body = texink_contracts::ErrorBody),
        (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn create_thread(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(new): Json<NewCommentThread>,
) -> Result<(StatusCode, Json<CommentThread>), ApiError> {
    principal.require_write()?;
    let project = project(&ctx, id, principal.user_id()).await?;
    require_comment(&project)?;
    let text = body(&new.body)?;
    let mentioned = mentions(&ctx, id, &new.mentions).await?;
    let quote: String = new.quote.chars().take(MAX_QUOTE).collect();
    let thread_id = ctx
        .db
        .comments()
        .create_thread(NewThread {
            project_id: id,
            file_id: new.file_id,
            start: anchor(&new.start)?,
            end: anchor(&new.end)?,
            quote: &quote,
            suggestion_id: new.suggestion_id,
            author_id: principal.user_id(),
            body: text,
            mentions: &mentioned,
        })
        .await
        .map_err(limit)?;
    announce(&ctx, id, thread_id, false).await;
    notify::mentions(
        &ctx,
        &mentioned,
        (principal.user_id(), &principal.user.display_name),
        (id, &project.name),
        "a comment",
        text,
        &thread_url(id, thread_id),
    )
    .await;
    let thread = ctx.db.comments().thread(id, thread_id).await?;
    Ok((StatusCode::CREATED, Json(thread)))
}

#[utoipa::path(post, path = "/api/v1/projects/{id}/comments/{thread}/replies", tag = "comments",
    security(("bearer" = [])), params(("id" = Uuid, Path), ("thread" = Uuid, Path)), request_body = CommentBody,
    responses((status = 201, body = CommentThread), (status = 400, body = texink_contracts::ErrorBody),
        (status = 402, body = texink_contracts::ErrorBody), (status = 403, body = texink_contracts::ErrorBody),
        (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn reply(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, thread)): Path<(Uuid, Uuid)>,
    Json(input): Json<CommentBody>,
) -> Result<(StatusCode, Json<CommentThread>), ApiError> {
    principal.require_write()?;
    let project = project(&ctx, id, principal.user_id()).await?;
    require_comment(&project)?;
    let text = body(&input.body)?;
    let mentioned = mentions(&ctx, id, &input.mentions).await?;
    ctx.db
        .comments()
        .reply(id, thread, principal.user_id(), text, &mentioned)
        .await
        .map_err(limit)?;
    announce(&ctx, id, thread, false).await;
    notify::mentions(
        &ctx,
        &mentioned,
        (principal.user_id(), &principal.user.display_name),
        (id, &project.name),
        "a comment",
        text,
        &thread_url(id, thread),
    )
    .await;
    let thread = ctx.db.comments().thread(id, thread).await?;
    Ok((StatusCode::CREATED, Json(thread)))
}

#[utoipa::path(patch, path = "/api/v1/projects/{id}/comments/{thread}", tag = "comments",
    security(("bearer" = [])), params(("id" = Uuid, Path), ("thread" = Uuid, Path)), request_body = ThreadUpdate,
    responses((status = 200, body = CommentThread), (status = 400, body = texink_contracts::ErrorBody),
        (status = 403, body = texink_contracts::ErrorBody), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn update_thread(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, thread)): Path<(Uuid, Uuid)>,
    Json(update): Json<ThreadUpdate>,
) -> Result<Json<CommentThread>, ApiError> {
    principal.require_write()?;
    let project = project(&ctx, id, principal.user_id()).await?;
    require_comment(&project)?;
    let comments = ctx.db.comments();
    if let Some(assignee) = update.assignee_id {
        if let Some(user) = assignee {
            let members = ctx.db.projects().members(id).await?;
            if !members.iter().any(|m| m.user_id == user) {
                return Err(ApiError::new(
                    ErrorCode::BadRequest,
                    "only members of the project can be assigned",
                ));
            }
        }
        comments.set_assignee(id, thread, assignee).await?;
        if let Some(to) = assignee {
            let quote = comments.thread(id, thread).await?.quote;
            notify::send(
                &ctx,
                notify::Notice {
                    to,
                    kind: Kind::Assigned,
                    project_id: Some(id),
                    actor_id: principal.user_id(),
                    title: format!(
                        "{} assigned you a comment in “{}”",
                        principal.user.display_name, project.name
                    ),
                    body: &quote,
                    url: thread_url(id, thread),
                },
            )
            .await;
        }
    }
    if let Some(resolved) = update.resolved {
        let by = resolved.then(|| principal.user_id());
        comments.set_resolved(id, thread, by).await?;
    }
    announce(&ctx, id, thread, false).await;
    Ok(Json(comments.thread(id, thread).await?))
}

#[utoipa::path(delete, path = "/api/v1/projects/{id}/comments/{thread}", tag = "comments",
    security(("bearer" = [])), params(("id" = Uuid, Path), ("thread" = Uuid, Path)),
    responses((status = 204), (status = 403, body = texink_contracts::ErrorBody),
        (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn delete_thread(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, thread)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    principal.require_write()?;
    let project = project(&ctx, id, principal.user_id()).await?;
    require_comment(&project)?;
    let author = ctx.db.comments().thread_author(id, thread).await?;
    if author != Some(principal.user_id()) && !is_owner(&project) {
        return Err(ApiError::new(
            ErrorCode::Forbidden,
            "only the person who started a thread, or the project owner, can delete it",
        ));
    }
    ctx.db.comments().delete_thread(id, thread).await?;
    announce(&ctx, id, thread, true).await;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(patch, path = "/api/v1/projects/{id}/comments/{thread}/replies/{comment}", tag = "comments",
    security(("bearer" = [])), params(("id" = Uuid, Path), ("thread" = Uuid, Path), ("comment" = Uuid, Path)),
    request_body = CommentBody,
    responses((status = 200, body = CommentThread), (status = 400, body = texink_contracts::ErrorBody),
        (status = 403, body = texink_contracts::ErrorBody), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn edit_comment(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, thread, comment)): Path<(Uuid, Uuid, Uuid)>,
    Json(input): Json<CommentBody>,
) -> Result<Json<CommentThread>, ApiError> {
    principal.require_write()?;
    let project = project(&ctx, id, principal.user_id()).await?;
    require_comment(&project)?;
    let (owner_thread, author) = ctx.db.comments().comment_owner(id, comment).await?;
    if owner_thread != thread {
        return Err(ApiError::not_found("comment"));
    }
    if author != Some(principal.user_id()) {
        return Err(ApiError::new(
            ErrorCode::Forbidden,
            "only its author can edit a comment",
        ));
    }
    let text = body(&input.body)?;
    let mentioned = mentions(&ctx, id, &input.mentions).await?;
    ctx.db
        .comments()
        .edit(id, comment, principal.user_id(), text, &mentioned)
        .await?;
    announce(&ctx, id, thread, false).await;
    Ok(Json(ctx.db.comments().thread(id, thread).await?))
}

#[utoipa::path(delete, path = "/api/v1/projects/{id}/comments/{thread}/replies/{comment}", tag = "comments",
    security(("bearer" = [])), params(("id" = Uuid, Path), ("thread" = Uuid, Path), ("comment" = Uuid, Path)),
    responses((status = 204), (status = 403, body = texink_contracts::ErrorBody),
        (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn delete_comment(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, thread, comment)): Path<(Uuid, Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    principal.require_write()?;
    let project = project(&ctx, id, principal.user_id()).await?;
    require_comment(&project)?;
    let (owner_thread, author) = ctx.db.comments().comment_owner(id, comment).await?;
    if owner_thread != thread {
        return Err(ApiError::not_found("comment"));
    }
    if author != Some(principal.user_id()) && !is_owner(&project) {
        return Err(ApiError::new(
            ErrorCode::Forbidden,
            "only its author, or the project owner, can delete a comment",
        ));
    }
    let deleted = ctx.db.comments().delete_comment(id, comment).await?;
    announce(&ctx, id, thread, matches!(deleted, Deleted::Thread { .. })).await;
    Ok(StatusCode::NO_CONTENT)
}
