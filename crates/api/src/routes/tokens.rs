use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use texink_auth::pat;
use texink_contracts::{ApiError, ErrorCode};
use texink_db::tokens::{AccessToken, NewAccessToken, TokenScope};
use texink_entitlements::Feature;
use time::{Duration, OffsetDateTime};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{ApiContext, CurrentUser};

const MAX_EXPIRY_DAYS: i64 = 366;

pub fn router() -> Router<ApiContext> {
    Router::new()
        .route("/me/tokens", get(list_tokens).post(create_token))
        .route("/me/tokens/{id}", delete(revoke_token))
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    Read,
    Write,
}

impl From<Scope> for TokenScope {
    fn from(s: Scope) -> Self {
        match s {
            Scope::Read => TokenScope::Read,
            Scope::Write => TokenScope::Write,
        }
    }
}

impl From<TokenScope> for Scope {
    fn from(s: TokenScope) -> Self {
        match s {
            TokenScope::Read => Scope::Read,
            TokenScope::Write => Scope::Write,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TokenInfo {
    pub id: Uuid,
    pub name: String,
    pub scope: Scope,
    /// First characters of the token, to tell tokens apart.
    pub prefix: String,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub expires_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub last_used_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
}

impl From<AccessToken> for TokenInfo {
    fn from(t: AccessToken) -> Self {
        Self {
            id: t.id,
            name: t.name,
            scope: t.scope.into(),
            prefix: t.prefix,
            expires_at: t.expires_at,
            last_used_at: t.last_used_at,
            created_at: t.created_at,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateToken {
    pub name: String,
    pub scope: Scope,
    /// Days until the token expires, 1 to 366. Omit for no expiry.
    pub expires_in_days: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CreatedToken {
    #[serde(flatten)]
    pub info: TokenInfo,
    /// The token itself. It is shown only in this response.
    pub token: String,
}

/// The caller's personal access tokens that are not revoked.
#[utoipa::path(get, path = "/api/v1/me/tokens", tag = "account", security(("bearer" = [])),
    responses((status = 200, body = Vec<TokenInfo>), (status = 401, body = texink_contracts::ErrorBody)))]
pub async fn list_tokens(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<Vec<TokenInfo>>, ApiError> {
    let tokens = ctx.db.tokens().list_active(principal.user_id()).await?;
    Ok(Json(tokens.into_iter().map(TokenInfo::from).collect()))
}

/// Creates a personal access token. The number of tokens and the write
/// scope depend on the plan.
#[utoipa::path(post, path = "/api/v1/me/tokens", tag = "account", security(("bearer" = [])),
    request_body = CreateToken,
    responses((status = 201, body = CreatedToken), (status = 400, body = texink_contracts::ErrorBody),
              (status = 402, body = texink_contracts::ErrorBody), (status = 403, body = texink_contracts::ErrorBody)))]
pub async fn create_token(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Json(body): Json<CreateToken>,
) -> Result<(StatusCode, Json<CreatedToken>), ApiError> {
    // A token cannot mint more tokens: only a browser session can.
    if matches!(principal.via, texink_auth::AuthMethod::Token { .. }) {
        return Err(ApiError::new(
            ErrorCode::Forbidden,
            "tokens cannot create tokens",
        ));
    }
    ctx.limits
        .check(crate::Bucket::TokenAdmin, &principal.user_id().to_string())?;
    let name = body.name.trim();
    if name.is_empty() || name.chars().count() > 100 {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            "name must be 1 to 100 characters",
        ));
    }
    let expires_at = match body.expires_in_days {
        None => None,
        Some(days) if (1..=MAX_EXPIRY_DAYS).contains(&days) => {
            Some(OffsetDateTime::now_utc() + Duration::days(days))
        }
        Some(_) => {
            return Err(ApiError::new(
                ErrorCode::BadRequest,
                format!("expires_in_days must be between 1 and {MAX_EXPIRY_DAYS}"),
            ));
        }
    };

    let entitlements = texink_entitlements::resolve_for_user(&ctx.db, principal.user_id()).await?;
    if body.scope == Scope::Write {
        entitlements.require(Feature::McpWrite)?;
    }
    let active = ctx.db.tokens().list_active(principal.user_id()).await?;
    let now = OffsetDateTime::now_utc();
    let usable = active.iter().filter(|t| t.is_usable(now)).count() as i64;
    entitlements.check_limit(
        "personal_access_tokens",
        usable,
        1,
        Some(i64::from(entitlements.personal_access_tokens)),
    )?;

    let generated = pat::generate().map_err(|e| ApiError::internal(e.to_string()))?;
    let stored = ctx
        .db
        .tokens()
        .create(NewAccessToken {
            user_id: principal.user_id(),
            name,
            scope: body.scope.into(),
            prefix: &generated.display_prefix,
            token_hash: &generated.hash,
            expires_at,
        })
        .await?;
    Ok((
        StatusCode::CREATED,
        Json(CreatedToken {
            info: stored.into(),
            token: generated.token,
        }),
    ))
}

/// Revokes one of the caller's tokens. Takes effect on the next request.
#[utoipa::path(delete, path = "/api/v1/me/tokens/{id}", tag = "account", security(("bearer" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 204), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn revoke_token(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    // Like creating one, revoking a token needs a browser session.
    if matches!(principal.via, texink_auth::AuthMethod::Token { .. }) {
        return Err(ApiError::new(
            ErrorCode::Forbidden,
            "tokens cannot revoke tokens",
        ));
    }
    ctx.limits
        .check(crate::Bucket::TokenAdmin, &principal.user_id().to_string())?;
    ctx.db.tokens().revoke(principal.user_id(), id).await?;
    Ok(StatusCode::NO_CONTENT)
}
