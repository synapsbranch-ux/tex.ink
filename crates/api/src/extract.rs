use axum::extract::{FromRef, FromRequestParts};
use axum::http::Method;
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use texink_auth::{Authenticator, Principal, bearer};
use texink_contracts::{ApiError, ErrorCode};

use crate::{Bucket, RateLimiter};

/// The authenticated caller. Rejects the request with `unauthenticated` or
/// `account_banned` before the handler runs.
pub struct CurrentUser(pub Principal);

impl<S> FromRequestParts<S> for CurrentUser
where
    Authenticator: FromRef<S>,
    RateLimiter: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let header = parts
            .headers
            .get(AUTHORIZATION)
            .and_then(|v| v.to_str().ok());
        let token = bearer(header).ok_or_else(ApiError::unauthenticated)?;
        let id_token = parts
            .headers
            .get("x-id-token")
            .and_then(|v| v.to_str().ok());
        let auth = Authenticator::from_ref(state);
        let principal = auth.authenticate_with_id_token(token, id_token).await?;
        if let texink_auth::AuthMethod::Token { id, .. } = principal.via {
            RateLimiter::from_ref(state).check(Bucket::TokenRequests, &id.to_string())?;
        }
        if principal.is_view_as() {
            if !view_allowed(&parts.method, parts.uri.path()) {
                return Err(ApiError::new(
                    ErrorCode::Forbidden,
                    "you are viewing this account read-only",
                ));
            }
        } else if !principal.can_write() && !read_allowed(&parts.method, parts.uri.path()) {
            return Err(ApiError::new(
                ErrorCode::Forbidden,
                "this token is read-only",
            ));
        }
        // Maintenance mode: changes wait, reading and compiling go on.
        if !principal.is_operator()
            && !read_allowed(&parts.method, parts.uri.path())
            && let Some(message) = auth.maintenance().await
        {
            return Err(ApiError::new(ErrorCode::Unavailable, message));
        }
        Ok(Self(principal))
    }
}

/// Requests a read-only token may make: reads, plus actions that change
/// nothing in the project (a compile, a viewer socket, a print quote). Routes
/// still check write access themselves; this is the backstop.
fn read_allowed(method: &Method, path: &str) -> bool {
    if matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS) {
        return true;
    }
    *method == Method::POST
        && path.contains("/projects/")
        && ["/compile", "/compile/stop", "/collab-token", "/print/quote"]
            .iter()
            .any(|suffix| path.ends_with(suffix))
}

/// Requests an operator viewing an account may make: reads, a viewer
/// socket, and ending the view. No compiles: they spend the customer's
/// quota.
fn view_allowed(method: &Method, path: &str) -> bool {
    if matches!(*method, Method::GET | Method::HEAD | Method::OPTIONS) {
        return true;
    }
    (*method == Method::POST && path.contains("/projects/") && path.ends_with("/collab-token"))
        || (*method == Method::DELETE && matches!(path, "/view-as" | "/api/v1/view-as"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_tokens_only_read() {
        let p = "/api/v1/projects/0b7c/compile";
        assert!(read_allowed(&Method::GET, "/api/v1/me/tokens"));
        assert!(read_allowed(&Method::POST, p));
        assert!(read_allowed(
            &Method::POST,
            "/api/v1/projects/0b7c/collab-token"
        ));
        assert!(!read_allowed(&Method::POST, "/api/v1/projects/0b7c/files"));
        assert!(!read_allowed(&Method::DELETE, "/api/v1/me/tokens/0b7c"));
        assert!(!read_allowed(&Method::PUT, "/api/v1/me/ai-key"));
    }

    #[test]
    fn views_only_look() {
        assert!(view_allowed(&Method::GET, "/api/v1/projects"));
        assert!(view_allowed(
            &Method::POST,
            "/api/v1/projects/0b7c/collab-token"
        ));
        assert!(view_allowed(&Method::DELETE, "/api/v1/view-as"));
        assert!(!view_allowed(
            &Method::POST,
            "/api/v1/projects/0b7c/compile"
        ));
        assert!(!view_allowed(&Method::POST, "/api/v1/support/tickets"));
        assert!(!view_allowed(&Method::DELETE, "/api/v1/me"));
    }
}
