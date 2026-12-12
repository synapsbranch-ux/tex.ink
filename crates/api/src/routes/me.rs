use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use serde::Serialize;
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use texink_contracts::ApiError;
use texink_entitlements::Entitlements;

use crate::{ApiContext, CurrentUser};

pub fn router() -> Router<ApiContext> {
    Router::new()
        .route("/me", get(get_me))
        .route("/me/entitlements", get(get_entitlements))
}

/// The signed-in user's own profile.
#[derive(Debug, Serialize, ToSchema)]
pub struct Me {
    pub id: Uuid,
    pub email: String,
    pub email_verified: bool,
    pub display_name: String,
    pub avatar_url: Option<String>,
    /// The caller may open the admin console in this session.
    pub admin: bool,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
}

/// Returns the signed-in user. The first call after sign-up creates the
/// account from the identity token.
#[utoipa::path(get, path = "/api/v1/me", tag = "account",
    security(("bearer" = [])),
    responses((status = 200, body = Me), (status = 401, body = texink_contracts::ErrorBody),
              (status = 403, body = texink_contracts::ErrorBody)))]
pub async fn get_me(CurrentUser(principal): CurrentUser) -> Json<Me> {
    let admin = principal.require_admin().is_ok();
    let user = principal.user;
    Json(Me {
        id: user.id,
        email: user.email,
        email_verified: user.email_verified,
        display_name: user.display_name,
        avatar_url: user.avatar_url,
        admin,
        created_at: user.created_at,
    })
}

/// The plan that applies to the caller's personal workspace, where it comes
/// from, and its effective limits.
#[utoipa::path(get, path = "/api/v1/me/entitlements", tag = "account",
    security(("bearer" = [])),
    responses((status = 200, body = Entitlements), (status = 401, body = texink_contracts::ErrorBody)))]
pub async fn get_entitlements(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<Entitlements>, ApiError> {
    Ok(Json(
        texink_entitlements::resolve_for_user(&ctx.db, principal.user_id()).await?,
    ))
}
