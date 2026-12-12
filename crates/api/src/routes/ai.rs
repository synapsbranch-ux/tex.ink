//! AI in a project: availability and credits, and quick actions streamed as
//! server-sent events.

use std::convert::Infallible;
use std::time::Duration;

use axum::extract::{Path, State};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use texink_ai::quick::QuickRequest;
use texink_ai::{AiStatus, QuickEvent};
use texink_contracts::{ApiError, ErrorCode, ProjectRole};
use uuid::Uuid;

use crate::ratelimit::Bucket;
use crate::routes::projects::member_project;
use crate::{ApiContext, CurrentUser};

pub fn router() -> Router<ApiContext> {
    Router::new()
        .route("/projects/{id}/ai", get(ai_status))
        .route("/projects/{id}/ai/quick", post(quick_action))
}

/// Whether AI can be used in this project now, and the credits that pay
/// for it (the team's pool for a team project, otherwise the caller's own).
#[utoipa::path(get, path = "/api/v1/projects/{id}/ai", tag = "ai", security(("bearer" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, body = AiStatus), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn ai_status(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<AiStatus>, ApiError> {
    let project = member_project(&ctx, id, principal.user_id()).await?;
    Ok(Json(
        ctx.ai
            .status(principal.user_id(), project.workspace_id)
            .await?,
    ))
}

/// Runs a quick action with the small model and streams the answer as
/// server-sent events: `delta` events (`{"type":"delta","text":…}`), then
/// one `done` (`text`, `millicredits`, `credits`) or `error` (`code`,
/// `message`). Actions that change the text need edit or suggest rights;
/// the editor shows their result for the user to accept.
#[utoipa::path(post, path = "/api/v1/projects/{id}/ai/quick", tag = "ai", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = QuickRequest,
    responses((status = 200, content_type = "text/event-stream", body = String),
        (status = 400, body = texink_contracts::ErrorBody), (status = 402, body = texink_contracts::ErrorBody),
        (status = 403, body = texink_contracts::ErrorBody), (status = 404, body = texink_contracts::ErrorBody),
        (status = 429, body = texink_contracts::ErrorBody), (status = 503, body = texink_contracts::ErrorBody)))]
pub async fn quick_action(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(request): Json<QuickRequest>,
) -> Result<Response, ApiError> {
    let user = principal.user_id();
    ctx.limits.check(Bucket::Ai, &user.to_string())?;
    let project = member_project(&ctx, id, user).await?;
    if request.action.edits() {
        principal.require_write()?;
        if !ProjectRole::from(project.role).can_suggest() {
            return Err(ApiError::new(
                ErrorCode::Forbidden,
                "viewers can ask and get explanations, not change the text",
            ));
        }
    }
    request.validate()?;
    let access = ctx.ai.authorize(user, project.workspace_id).await?;
    let rx = ctx.ai.quick(access, id, request).await?;
    let events = futures_util::stream::unfold(rx, |mut rx| async move {
        let event = rx.recv().await?;
        let name = match &event {
            QuickEvent::Delta { .. } => "delta",
            QuickEvent::Done { .. } => "done",
            QuickEvent::Error { .. } => "error",
        };
        let sse = Event::default()
            .event(name)
            .json_data(&event)
            .unwrap_or_else(|_| Event::default().event("error"));
        Some((Ok::<_, Infallible>(sse), rx))
    });
    Ok(Sse::new(events)
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
        .into_response())
}
