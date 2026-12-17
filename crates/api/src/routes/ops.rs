//! The public status page, the caller's features and their personal data
//! exports.

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Serialize;
use texink_contracts::{ApiError, ErrorCode};
use texink_db::ops::PrivacyRequest;
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::ops::StatusPage;
use crate::{ApiContext, CurrentUser};

pub fn router() -> Router<ApiContext> {
    Router::new()
        .route("/status", get(status))
        .route("/me/features", get(my_features))
        .route("/me/privacy", get(my_privacy))
        .route("/me/privacy/export", post(request_export))
        .route("/me/privacy/{id}/download", get(download_export))
}

/// Personal data is only handed to the person, in their own browser.
fn require_session(principal: &texink_auth::Principal) -> Result<(), ApiError> {
    if matches!(principal.via, texink_auth::AuthMethod::Session { .. }) {
        Ok(())
    } else {
        Err(ApiError::new(
            ErrorCode::Forbidden,
            "manage your data from the TexInk website",
        ))
    }
}

/// The public status page: components, uptime and incidents.
#[utoipa::path(get, operation_id = "ops_status", path = "/api/v1/status", tag = "status",
    responses((status = 200, body = StatusPage)))]
pub async fn status(State(ctx): State<ApiContext>) -> Result<Json<StatusPage>, ApiError> {
    Ok(Json(crate::ops::load_status_page(&ctx).await?))
}

/// Features turned on for the caller.
#[derive(Debug, Serialize, ToSchema)]
pub struct MyFeatures {
    pub flags: Vec<String>,
}

#[utoipa::path(get, operation_id = "ops_my_features", path = "/api/v1/me/features", tag = "account", security(("bearer" = [])),
    responses((status = 200, body = MyFeatures)))]
pub async fn my_features(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<MyFeatures>, ApiError> {
    let plan = texink_entitlements::resolve_for_user(&ctx.db, principal.user_id())
        .await?
        .plan;
    let flags = ctx.db.ops().flags_for(principal.user_id(), &plan).await?;
    Ok(Json(MyFeatures { flags }))
}

/// The caller's data requests.
#[derive(Debug, Serialize, ToSchema)]
pub struct MyPrivacy {
    pub requests: Vec<PrivacyRequest>,
    /// Days an archive stays downloadable.
    pub export_days: i32,
}

#[utoipa::path(get, operation_id = "ops_my_privacy", path = "/api/v1/me/privacy", tag = "account", security(("bearer" = [])),
    responses((status = 200, body = MyPrivacy)))]
pub async fn my_privacy(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<MyPrivacy>, ApiError> {
    let requests = ctx
        .db
        .ops()
        .user_privacy_requests(principal.user_id())
        .await?;
    Ok(Json(MyPrivacy {
        requests,
        export_days: crate::ops::EXPORT_DAYS,
    }))
}

/// Asks for a copy of the caller's data. The archive is built in the
/// background and the caller gets an email when it is ready.
#[utoipa::path(post, operation_id = "ops_request_export", path = "/api/v1/me/privacy/export", tag = "account", security(("bearer" = [])),
    responses((status = 202, body = PrivacyRequest), (status = 429, body = texink_contracts::ErrorBody)))]
pub async fn request_export(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<(StatusCode, Json<PrivacyRequest>), ApiError> {
    require_session(&principal)?;
    principal.require_write()?;
    let ops = ctx.db.ops();
    let mine = ops.user_privacy_requests(principal.user_id()).await?;
    let exports = mine.iter().filter(|r| r.kind == "export");
    for r in exports {
        if matches!(r.status.as_str(), "open" | "processing") {
            return Ok((StatusCode::ACCEPTED, Json(r.clone())));
        }
        if r.status == "done"
            && r.created_at > OffsetDateTime::now_utc() - time::Duration::hours(24)
        {
            return Err(ApiError::limit(
                ErrorCode::RateLimited,
                "privacy_export",
                "you can ask for one copy of your data a day",
            ));
        }
    }
    let request = ops
        .create_privacy_request(
            Some(principal.user_id()),
            &principal.user.email,
            "export",
            "user",
            "",
            None,
        )
        .await?;
    Ok((StatusCode::ACCEPTED, Json(request)))
}

/// A request's archive, as a zip, while it is available.
pub async fn archive_response(
    ctx: &ApiContext,
    request: &PrivacyRequest,
) -> Result<Response, ApiError> {
    let gone = || ApiError::new(ErrorCode::NotFound, "this download has expired");
    let sha = request.blob_sha256.as_deref().ok_or_else(gone)?;
    if request
        .expires_at
        .is_some_and(|at| at < OffsetDateTime::now_utc())
    {
        return Err(gone());
    }
    let bytes = crate::ops::export_archive(ctx, sha).await?;
    let fmt = time::macros::format_description!("[year]-[month]-[day]");
    let day = request
        .completed_at
        .unwrap_or(request.created_at)
        .format(&fmt)
        .unwrap_or_default();
    let disposition = format!("attachment; filename=\"texink-data-{day}.zip\"");
    Ok((
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/zip"),
            ),
            (
                header::CONTENT_DISPOSITION,
                HeaderValue::from_str(&disposition).map_err(ApiError::internal)?,
            ),
        ],
        Body::from(bytes),
    )
        .into_response())
}

#[utoipa::path(get, operation_id = "ops_download_export", path = "/api/v1/me/privacy/{id}/download", tag = "account", security(("bearer" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, content_type = "application/zip", body = Vec<u8>), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn download_export(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Response, ApiError> {
    require_session(&principal)?;
    let request = ctx
        .db
        .ops()
        .privacy_request(id)
        .await?
        .filter(|r| r.user_id == Some(principal.user_id()) && r.kind == "export")
        .ok_or_else(|| ApiError::not_found("export"))?;
    archive_response(&ctx, &request).await
}
