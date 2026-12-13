//! AI in a project: availability and credits, and quick actions streamed as
//! server-sent events.

use std::convert::Infallible;
use std::time::Duration;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use texink_ai::models::{ModelChoices, ModelSettings};
use texink_ai::quick::QuickRequest;
use texink_ai::{AiStatus, OwnKeyStatus, QuickEvent};
use texink_contracts::{ApiError, ErrorCode, ProjectRole};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::ratelimit::Bucket;
use crate::routes::projects::member_project;
use crate::{ApiContext, CurrentUser};

pub fn router() -> Router<ApiContext> {
    Router::new()
        .route("/projects/{id}/ai", get(ai_status))
        .route("/projects/{id}/ai/quick", post(quick_action))
        .route(
            "/me/ai-key",
            get(own_key)
                .put(save_own_key)
                .patch(set_own_key)
                .delete(delete_own_key),
        )
        .route("/me/ai-key/test", post(test_own_key))
        .route("/me/ai-models", get(ai_models).put(save_ai_models))
}

/// The models you can choose for the assistant, quick edits and images,
/// with your choices and what your calls use now.
#[utoipa::path(get, path = "/api/v1/me/ai-models", tag = "ai", security(("bearer" = [])),
    responses((status = 200, body = ModelSettings), (status = 401, body = texink_contracts::ErrorBody)))]
pub async fn ai_models(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<ModelSettings>, ApiError> {
    Ok(Json(ctx.ai.model_settings(principal.user_id()).await?))
}

/// Chooses your models; `null` goes back to the default. With your own
/// OpenRouter key on, any OpenRouter model id is accepted.
#[utoipa::path(put, path = "/api/v1/me/ai-models", tag = "ai", security(("bearer" = [])),
    request_body = ModelChoices,
    responses((status = 200, body = ModelSettings), (status = 400, body = texink_contracts::ErrorBody),
        (status = 403, body = texink_contracts::ErrorBody)))]
pub async fn save_ai_models(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Json(choices): Json<ModelChoices>,
) -> Result<Json<ModelSettings>, ApiError> {
    principal.require_write()?;
    Ok(Json(
        ctx.ai.save_models(principal.user_id(), &choices).await?,
    ))
}

/// Keys are managed from a browser session only: a personal access token
/// (and so an MCP client) can neither read nor replace one.
fn require_session(principal: &texink_auth::Principal) -> Result<(), ApiError> {
    if matches!(principal.via, texink_auth::AuthMethod::Token { .. }) {
        return Err(ApiError::new(
            ErrorCode::Forbidden,
            "AI keys are managed from the account page",
        ));
    }
    Ok(())
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SaveOwnKey {
    /// The OpenRouter key (`sk-or-…`). Checked with OpenRouter before it is
    /// saved; it is stored encrypted and never shown again.
    pub key: String,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetOwnKey {
    /// Use the key for your AI calls (off: the workspace's credits pay).
    pub enabled: bool,
}

/// Your own AI key: whether one is saved, its last characters and state.
#[utoipa::path(get, path = "/api/v1/me/ai-key", tag = "ai", security(("bearer" = [])),
    responses((status = 200, body = OwnKeyStatus), (status = 403, body = texink_contracts::ErrorBody)))]
pub async fn own_key(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<OwnKeyStatus>, ApiError> {
    require_session(&principal)?;
    Ok(Json(ctx.ai.own_key_status(principal.user_id()).await?))
}

/// Saves your own OpenRouter key after OpenRouter accepts it. From then on
/// your AI calls use it and spend no credits.
#[utoipa::path(put, path = "/api/v1/me/ai-key", tag = "ai", security(("bearer" = [])),
    request_body = SaveOwnKey,
    responses((status = 200, body = OwnKeyStatus), (status = 400, body = texink_contracts::ErrorBody),
        (status = 403, body = texink_contracts::ErrorBody), (status = 429, body = texink_contracts::ErrorBody),
        (status = 503, body = texink_contracts::ErrorBody)))]
pub async fn save_own_key(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Json(body): Json<SaveOwnKey>,
) -> Result<Json<OwnKeyStatus>, ApiError> {
    require_session(&principal)?;
    let user = principal.user_id();
    ctx.limits.check(Bucket::TokenAdmin, &user.to_string())?;
    Ok(Json(ctx.ai.save_own_key(user, &body.key).await?))
}

/// Turns your saved key on or off.
#[utoipa::path(patch, path = "/api/v1/me/ai-key", tag = "ai", security(("bearer" = [])),
    request_body = SetOwnKey,
    responses((status = 200, body = OwnKeyStatus), (status = 403, body = texink_contracts::ErrorBody),
        (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn set_own_key(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Json(body): Json<SetOwnKey>,
) -> Result<Json<OwnKeyStatus>, ApiError> {
    require_session(&principal)?;
    Ok(Json(
        ctx.ai
            .set_own_key_enabled(principal.user_id(), body.enabled)
            .await?,
    ))
}

/// Asks OpenRouter whether your saved key still works.
#[utoipa::path(post, path = "/api/v1/me/ai-key/test", tag = "ai", security(("bearer" = [])),
    responses((status = 200, body = OwnKeyStatus), (status = 403, body = texink_contracts::ErrorBody),
        (status = 404, body = texink_contracts::ErrorBody), (status = 429, body = texink_contracts::ErrorBody)))]
pub async fn test_own_key(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<OwnKeyStatus>, ApiError> {
    require_session(&principal)?;
    let user = principal.user_id();
    ctx.limits.check(Bucket::TokenAdmin, &user.to_string())?;
    Ok(Json(ctx.ai.test_own_key(user).await?))
}

/// Deletes your saved key; your AI calls go back to credits.
#[utoipa::path(delete, path = "/api/v1/me/ai-key", tag = "ai", security(("bearer" = [])),
    responses((status = 204), (status = 403, body = texink_contracts::ErrorBody)))]
pub async fn delete_own_key(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<StatusCode, ApiError> {
    require_session(&principal)?;
    ctx.ai.delete_own_key(principal.user_id()).await?;
    Ok(StatusCode::NO_CONTENT)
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
