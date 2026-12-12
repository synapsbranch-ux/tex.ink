use axum::extract::{FromRef, FromRequestParts};
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use texink_auth::{Authenticator, Principal, bearer};
use texink_contracts::ApiError;

/// The authenticated caller. Rejects the request with `unauthenticated` or
/// `account_banned` before the handler runs.
pub struct CurrentUser(pub Principal);

impl<S> FromRequestParts<S> for CurrentUser
where
    Authenticator: FromRef<S>,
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
        Ok(Self(auth.authenticate(token).await?))
    }
}
