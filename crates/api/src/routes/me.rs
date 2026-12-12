use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get};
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
        .route(
            "/me/dictionary",
            get(get_dictionary).post(add_dictionary_word),
        )
        .route("/me/dictionary/{word}", delete(remove_dictionary_word))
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

/// Most words a personal dictionary holds.
const MAX_DICTIONARY_WORDS: i64 = 5000;

#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct Dictionary {
    /// Words the spellchecker accepts for this user, sorted.
    pub words: Vec<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DictionaryWord {
    pub word: String,
}

fn dictionary_word(word: &str) -> Result<String, ApiError> {
    let word = word.trim();
    let n = word.chars().count();
    if n == 0 || n > 64 || word.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            "a dictionary word is 1 to 64 characters without spaces",
        ));
    }
    Ok(word.to_owned())
}

/// The caller's personal spellcheck dictionary.
#[utoipa::path(get, path = "/api/v1/me/dictionary", tag = "account",
    security(("bearer" = [])),
    responses((status = 200, body = Dictionary), (status = 401, body = texink_contracts::ErrorBody)))]
pub async fn get_dictionary(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<Dictionary>, ApiError> {
    Ok(Json(Dictionary {
        words: ctx.db.preferences().dictionary(principal.user_id()).await?,
    }))
}

/// Adds a word to the caller's personal dictionary (up to 5000 words).
#[utoipa::path(post, path = "/api/v1/me/dictionary", tag = "account",
    security(("bearer" = [])), request_body = DictionaryWord,
    responses((status = 204), (status = 400, body = texink_contracts::ErrorBody),
        (status = 402, body = texink_contracts::ErrorBody)))]
pub async fn add_dictionary_word(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Json(body): Json<DictionaryWord>,
) -> Result<StatusCode, ApiError> {
    principal.require_write()?;
    let word = dictionary_word(&body.word)?;
    if !ctx
        .db
        .preferences()
        .add_word(principal.user_id(), &word, MAX_DICTIONARY_WORDS)
        .await?
    {
        return Err(ApiError::limit(
            ErrorCode::LimitReached,
            "dictionary_words",
            "the personal dictionary is full (5000 words)",
        ));
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Removes a word from the caller's personal dictionary.
#[utoipa::path(delete, path = "/api/v1/me/dictionary/{word}", tag = "account",
    security(("bearer" = [])), params(("word" = String, Path)),
    responses((status = 204), (status = 400, body = texink_contracts::ErrorBody)))]
pub async fn remove_dictionary_word(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(word): Path<String>,
) -> Result<StatusCode, ApiError> {
    principal.require_write()?;
    let word = dictionary_word(&word)?;
    ctx.db
        .preferences()
        .remove_word(principal.user_id(), &word)
        .await?;
    Ok(StatusCode::NO_CONTENT)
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
