use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Stable error codes returned by the API. Clients match on these, so a
/// code is never renamed once released.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    BadRequest,
    Unauthenticated,
    Forbidden,
    AccountBanned,
    NotFound,
    Conflict,
    NameTaken,
    PayloadTooLarge,
    RateLimited,
    LimitReached,
    FeatureNotInPlan,
    InsufficientCredits,
    Unavailable,
    Internal,
}

impl ErrorCode {
    pub fn status(self) -> StatusCode {
        match self {
            Self::BadRequest => StatusCode::BAD_REQUEST,
            Self::Unauthenticated => StatusCode::UNAUTHORIZED,
            Self::Forbidden | Self::AccountBanned | Self::FeatureNotInPlan => StatusCode::FORBIDDEN,
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::Conflict | Self::NameTaken => StatusCode::CONFLICT,
            Self::PayloadTooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            Self::RateLimited => StatusCode::TOO_MANY_REQUESTS,
            Self::LimitReached | Self::InsufficientCredits => StatusCode::PAYMENT_REQUIRED,
            Self::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
            Self::Internal => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }
}

/// The JSON body of every error response.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ErrorBody {
    pub error: ErrorDetail,
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ErrorDetail {
    pub code: ErrorCode,
    pub message: String,
    /// For `limit_reached` and `feature_not_in_plan`: the limit's name,
    /// such as `compile_timeout` or `github_sync`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<String>,
}

/// An error that a request handler returns. Internal errors are logged with
/// their cause and reach the client only as a generic message.
#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error("{message}")]
    Client {
        code: ErrorCode,
        message: String,
        limit: Option<String>,
    },
    #[error("internal error: {0}")]
    Internal(#[source] Box<dyn std::error::Error + Send + Sync>),
}

impl ApiError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self::Client {
            code,
            message: message.into(),
            limit: None,
        }
    }
    pub fn limit(code: ErrorCode, limit: impl Into<String>, message: impl Into<String>) -> Self {
        Self::Client {
            code,
            message: message.into(),
            limit: Some(limit.into()),
        }
    }
    pub fn internal(err: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> Self {
        Self::Internal(err.into())
    }
    pub fn not_found(what: &str) -> Self {
        Self::new(ErrorCode::NotFound, format!("{what} not found"))
    }
    pub fn forbidden() -> Self {
        Self::new(
            ErrorCode::Forbidden,
            "you do not have access to this resource",
        )
    }
    pub fn unauthenticated() -> Self {
        Self::new(ErrorCode::Unauthenticated, "sign-in required")
    }
    pub fn code(&self) -> ErrorCode {
        match self {
            Self::Client { code, .. } => *code,
            Self::Internal(_) => ErrorCode::Internal,
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (code, message, limit) = match self {
            Self::Client {
                code,
                message,
                limit,
            } => (code, message, limit),
            Self::Internal(source) => {
                tracing::error!(error = %source, "internal error");
                (
                    ErrorCode::Internal,
                    "an internal error occurred".to_owned(),
                    None,
                )
            }
        };
        (
            code.status(),
            Json(ErrorBody {
                error: ErrorDetail {
                    code,
                    message,
                    limit,
                },
            }),
        )
            .into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use http_body_util::BodyExt;

    #[tokio::test]
    async fn internal_errors_hide_their_cause() {
        let response = ApiError::internal("db password leaked").into_response();
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let text = String::from_utf8(body.to_vec()).unwrap();
        assert!(!text.contains("password"));
        assert!(text.contains("\"code\":\"internal\""));
    }

    #[tokio::test]
    async fn limit_errors_name_the_limit() {
        let response = ApiError::limit(ErrorCode::LimitReached, "storage", "storage limit reached")
            .into_response();
        assert_eq!(response.status(), StatusCode::PAYMENT_REQUIRED);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        let value: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(value["error"]["limit"], "storage");
    }
}
