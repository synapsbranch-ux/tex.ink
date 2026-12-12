use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use texink_contracts::{ApiError, ErrorCode};
use texink_db::preferences::Preferences;
use texink_entitlements::Entitlements;

use crate::{ApiContext, CurrentUser};

pub fn router() -> Router<ApiContext> {
    Router::new()
        .route("/me", get(get_me).delete(delete_me))
        .route("/me/entitlements", get(get_entitlements))
        .route("/me/usage", get(get_usage))
        .route("/me/preferences", get(get_preferences).put(put_preferences))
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

/// What the caller's personal workspace uses, to show against the limits in
/// `/me/entitlements`.
#[derive(Debug, Serialize, ToSchema)]
pub struct Usage {
    /// Projects the caller owns.
    pub projects: i64,
    /// Bytes stored by the personal workspace's projects.
    pub storage_bytes: i64,
    /// Personal access tokens that are not revoked.
    pub personal_access_tokens: i64,
}

#[utoipa::path(get, path = "/api/v1/me/usage", tag = "account",
    security(("bearer" = [])),
    responses((status = 200, body = Usage), (status = 401, body = texink_contracts::ErrorBody)))]
pub async fn get_usage(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<Usage>, ApiError> {
    let user = principal.user_id();
    let workspace = ctx.db.users().personal_workspace(user).await?;
    let projects = ctx.db.projects().count_owned(user).await?;
    let storage_bytes = ctx.db.files().workspace_usage(workspace).await?;
    let tokens = ctx.db.tokens().list_active(user).await?;
    Ok(Json(Usage {
        projects,
        storage_bytes,
        personal_access_tokens: i64::try_from(tokens.len()).unwrap_or(i64::MAX),
    }))
}

/// The caller's editor and appearance preferences.
#[utoipa::path(get, path = "/api/v1/me/preferences", tag = "account",
    security(("bearer" = [])),
    responses((status = 200, body = Preferences), (status = 401, body = texink_contracts::ErrorBody)))]
pub async fn get_preferences(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<Preferences>, ApiError> {
    Ok(Json(ctx.db.preferences().get(principal.user_id()).await?))
}

/// Replaces the caller's preferences.
#[utoipa::path(put, path = "/api/v1/me/preferences", tag = "account",
    security(("bearer" = [])), request_body = Preferences,
    responses((status = 200, body = Preferences), (status = 400, body = texink_contracts::ErrorBody)))]
pub async fn put_preferences(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Json(body): Json<Preferences>,
) -> Result<Json<Preferences>, ApiError> {
    principal.require_write()?;
    if let Some(field) = body.invalid_field() {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            format!("{field} has a value that is not allowed"),
        ));
    }
    ctx.db.preferences().put(principal.user_id(), &body).await?;
    Ok(Json(body))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct DeleteAccount {
    /// The account's email address, typed again to confirm.
    pub confirm_email: String,
}

/// Deletes the caller's account and every project it owns, for good. Only a
/// browser session can do this, and it must repeat the account's email.
#[utoipa::path(delete, path = "/api/v1/me", tag = "account",
    security(("bearer" = [])), request_body = DeleteAccount,
    responses((status = 204), (status = 400, body = texink_contracts::ErrorBody),
              (status = 403, body = texink_contracts::ErrorBody)))]
pub async fn delete_me(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Json(body): Json<DeleteAccount>,
) -> Result<StatusCode, ApiError> {
    if matches!(principal.via, texink_auth::AuthMethod::Token { .. }) {
        return Err(ApiError::new(
            ErrorCode::Forbidden,
            "an account can only be deleted from a browser session",
        ));
    }
    if !body
        .confirm_email
        .trim()
        .eq_ignore_ascii_case(principal.user.email.trim())
    {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            "the email does not match this account",
        ));
    }
    let owned = ctx.db.projects().owned_ids(principal.user_id()).await?;
    let outputs = ctx.db.compiles().stored_outputs(&owned).await?;
    let projects = ctx.db.users().delete_account(principal.user_id()).await?;
    crate::delete_outputs(&ctx, outputs).await;
    tracing::info!(user = %principal.user_id(), projects = projects.len(), "account deleted");
    Ok(StatusCode::NO_CONTENT)
}
