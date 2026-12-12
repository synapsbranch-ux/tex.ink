use axum::extract::{FromRef, FromRequestParts};
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use texink_auth::{Authenticator, Principal, bearer};
use texink_contracts::ApiError;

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
        let auth = Authenticator::from_ref(state);
        let principal = auth.authenticate(token).await?;
        if let texink_auth::AuthMethod::Token { id, .. } = principal.via {
            RateLimiter::from_ref(state).check(Bucket::TokenRequests, &id.to_string())?;
        }
        Ok(Self(principal))
    }
}
