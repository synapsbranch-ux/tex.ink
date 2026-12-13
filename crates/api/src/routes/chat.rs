//! Project chat (R3): one conversation per project with history, mentions
//! and unread counters, delivered live as `chat` events on the
//! collaboration socket.
//!
//! Every member can read and write, viewers included. Members edit their
//! own messages; the author or the owner deletes one.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::json;
use texink_contracts::{ApiError, ErrorCode, ProjectRole};
use texink_db::DbError;
use texink_db::chat::{ChatMessage, ChatUnread, Page};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::ratelimit::Bucket;
use crate::routes::comments::mentions;
use crate::routes::projects::member_project;
use crate::{ApiContext, CurrentUser, notify};

const MAX_BODY: usize = 4_000;
const PAGE: i64 = 50;

pub fn router() -> Router<ApiContext> {
    Router::new()
        .route("/projects/{id}/chat", get(list).post(send))
        .route("/projects/{id}/chat/unread", get(unread))
        .route("/projects/{id}/chat/read", post(read))
        .route("/projects/{id}/chat/{message}", patch(edit).delete(delete))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ChatQuery {
    /// Messages before this position (scrolling back).
    pub before: Option<i64>,
    /// Messages after this position (catching up after a `chat` event).
    pub after: Option<i64>,
    /// At most 200; 50 by default.
    pub limit: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ChatPage {
    /// Oldest first.
    pub messages: Vec<ChatMessage>,
    /// More messages exist before the first one.
    pub more: bool,
    pub unread: ChatUnread,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ChatInput {
    pub body: String,
    /// Members mentioned with `@`.
    #[serde(default)]
    pub mentions: Vec<Uuid>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ChatRead {
    /// The newest message seen.
    pub seq: i64,
}

fn body(text: &str) -> Result<&str, ApiError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(ApiError::new(ErrorCode::BadRequest, "write a message"));
    }
    if text.chars().count() > MAX_BODY {
        return Err(ApiError::new(
            ErrorCode::PayloadTooLarge,
            "a chat message holds at most 4,000 characters",
        ));
    }
    Ok(text)
}

fn full(error: DbError) -> ApiError {
    match error {
        DbError::Conflict(what) => ApiError::new(ErrorCode::LimitReached, what),
        other => other.into(),
    }
}

async fn announce(ctx: &ApiContext, project_id: Uuid, message: &ChatMessage, deleted: bool) {
    let event = json!({
        "type": "chat",
        "message_id": message.id,
        "seq": message.seq,
        "author_id": message.author_id,
        "deleted": deleted,
    });
    if let Err(error) = ctx.db.comments().notify(project_id, &event).await {
        tracing::warn!(%error, "could not announce a chat message");
    }
}

/// A page of the project's chat with the caller's unread state.
#[utoipa::path(get, path = "/api/v1/projects/{id}/chat", tag = "chat",
    security(("bearer" = [])), params(("id" = Uuid, Path), ChatQuery),
    responses((status = 200, body = ChatPage), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn list(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Query(query): Query<ChatQuery>,
) -> Result<Json<ChatPage>, ApiError> {
    let user = principal.user_id();
    member_project(&ctx, id, user).await?;
    let limit = query.limit.unwrap_or(PAGE).clamp(1, 200);
    let chat = ctx.db.chat();
    let messages = chat
        .page(
            id,
            Page {
                before: query.before,
                after: query.after,
                limit,
            },
        )
        .await?;
    let more = match (query.after, messages.first()) {
        (None, Some(first)) => !chat
            .page(
                id,
                Page {
                    before: Some(first.seq),
                    after: None,
                    limit: 1,
                },
            )
            .await?
            .is_empty(),
        _ => false,
    };
    let unread = chat.unread(id, user).await?;
    Ok(Json(ChatPage {
        messages,
        more,
        unread,
    }))
}

/// The caller's unread count, for badges.
#[utoipa::path(get, path = "/api/v1/projects/{id}/chat/unread", tag = "chat",
    security(("bearer" = [])), params(("id" = Uuid, Path)),
    responses((status = 200, body = ChatUnread), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn unread(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<ChatUnread>, ApiError> {
    let user = principal.user_id();
    member_project(&ctx, id, user).await?;
    Ok(Json(ctx.db.chat().unread(id, user).await?))
}

/// Marks messages up to `seq` as read.
#[utoipa::path(post, path = "/api/v1/projects/{id}/chat/read", tag = "chat",
    security(("bearer" = [])), params(("id" = Uuid, Path)), request_body = ChatRead,
    responses((status = 200, body = ChatUnread), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn read(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(input): Json<ChatRead>,
) -> Result<Json<ChatUnread>, ApiError> {
    let user = principal.user_id();
    member_project(&ctx, id, user).await?;
    ctx.db.chat().mark_read(id, user, input.seq.max(0)).await?;
    Ok(Json(ctx.db.chat().unread(id, user).await?))
}

/// Sends a message to everyone in the project.
#[utoipa::path(post, path = "/api/v1/projects/{id}/chat", tag = "chat",
    security(("bearer" = [])), params(("id" = Uuid, Path)), request_body = ChatInput,
    responses((status = 201, body = ChatMessage), (status = 400, body = texink_contracts::ErrorBody),
        (status = 402, body = texink_contracts::ErrorBody), (status = 404, body = texink_contracts::ErrorBody),
        (status = 413, body = texink_contracts::ErrorBody), (status = 429, body = texink_contracts::ErrorBody)))]
pub async fn send(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(input): Json<ChatInput>,
) -> Result<(StatusCode, Json<ChatMessage>), ApiError> {
    principal.require_write()?;
    let user = principal.user_id();
    ctx.limits.check(Bucket::Chat, &user.to_string())?;
    let project = member_project(&ctx, id, user).await?;
    let text = body(&input.body)?;
    let mentioned = mentions(&ctx, id, &input.mentions).await?;
    let message = ctx
        .db
        .chat()
        .post(id, user, text, &mentioned)
        .await
        .map_err(full)?;
    announce(&ctx, id, &message, false).await;
    notify::mentions(
        &ctx,
        &mentioned,
        (user, &principal.user.display_name),
        (id, &project.name),
        "the chat",
        text,
        &format!("/project/{id}?panel=chat"),
    )
    .await;
    Ok((StatusCode::CREATED, Json(message)))
}

/// Changes the text of one's own message.
#[utoipa::path(patch, path = "/api/v1/projects/{id}/chat/{message}", tag = "chat",
    security(("bearer" = [])), params(("id" = Uuid, Path), ("message" = Uuid, Path)), request_body = ChatInput,
    responses((status = 200, body = ChatMessage), (status = 400, body = texink_contracts::ErrorBody),
        (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn edit(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, message)): Path<(Uuid, Uuid)>,
    Json(input): Json<ChatInput>,
) -> Result<Json<ChatMessage>, ApiError> {
    principal.require_write()?;
    let user = principal.user_id();
    ctx.limits.check(Bucket::Chat, &user.to_string())?;
    member_project(&ctx, id, user).await?;
    let text = body(&input.body)?;
    let mentioned = mentions(&ctx, id, &input.mentions).await?;
    let message = ctx
        .db
        .chat()
        .edit(id, message, user, text, &mentioned)
        .await?;
    announce(&ctx, id, &message, false).await;
    Ok(Json(message))
}

/// Deletes a message: one's own, or any as the owner.
#[utoipa::path(delete, path = "/api/v1/projects/{id}/chat/{message}", tag = "chat",
    security(("bearer" = [])), params(("id" = Uuid, Path), ("message" = Uuid, Path)),
    responses((status = 204), (status = 403, body = texink_contracts::ErrorBody),
        (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn delete(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, message)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    principal.require_write()?;
    let user = principal.user_id();
    let project = member_project(&ctx, id, user).await?;
    let chat = ctx.db.chat();
    let found = chat.message(id, message).await?;
    let owner = ProjectRole::from(project.role).can_manage_project();
    if found.author_id != Some(user) && !owner {
        return Err(ApiError::new(
            ErrorCode::Forbidden,
            "only the author or the owner can delete a message",
        ));
    }
    chat.delete(id, message).await?;
    announce(&ctx, id, &found, true).await;
    Ok(StatusCode::NO_CONTENT)
}
