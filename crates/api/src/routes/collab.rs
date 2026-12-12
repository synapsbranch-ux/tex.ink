//! Collaboration tokens for opening `/collab`.

use axum::extract::{Path, State};
use axum::routing::post;
use axum::{Json, Router};
use serde::Serialize;
use texink_contracts::{ApiError, ProjectRole};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::routes::projects::member_project;
use crate::{ApiContext, CurrentUser};

pub fn router() -> Router<ApiContext> {
    Router::new().route("/projects/{id}/collab-token", post(create_collab_token))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CollabToken {
    /// Pass as `token` in the `/collab` WebSocket URL.
    pub token: String,
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
    /// Role the socket opens with.
    pub role: ProjectRole,
}

/// Issues a short-lived token for the collaboration socket. Read-only API
/// tokens get a viewer socket.
#[utoipa::path(post, path = "/api/v1/projects/{id}/collab-token", tag = "collaboration",
    security(("bearer" = [])), params(("id" = Uuid, Path)),
    responses((status = 200, body = CollabToken), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn create_collab_token(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<CollabToken>, ApiError> {
    let project = member_project(&ctx, id, principal.user_id()).await?;
    let mut role = ProjectRole::from(project.role);
    if !principal.can_write() {
        role = ProjectRole::Viewer;
    }
    let (token, claims) = ctx.collab_tokens.issue(principal.user_id(), id, role);
    Ok(Json(CollabToken {
        token,
        expires_at: OffsetDateTime::from_unix_timestamp(claims.expires)
            .map_err(ApiError::internal)?,
        role,
    }))
}
