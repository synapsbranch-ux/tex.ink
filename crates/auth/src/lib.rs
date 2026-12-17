//! Authentication: Zitadel access tokens validated locally against cached
//! signing keys, personal access tokens, and ban checks. Every request goes
//! through [`Authenticator::authenticate`].

mod jwt;
pub mod pat;
#[cfg(feature = "test-support")]
pub mod testing;

use std::sync::Arc;

use texink_config::AuthConfig;
use texink_contracts::{ApiError, ErrorCode};
use texink_db::Db;
use texink_db::tokens::TokenScope;
use texink_db::users::User;
use uuid::Uuid;

pub use jwt::{IdTokenClaims, JwtVerifier, SessionClaims, VerifyError};

/// Who is making a request, and how they proved it.
#[derive(Debug, Clone)]
pub struct Principal {
    pub user: User,
    pub via: AuthMethod,
}

#[derive(Debug, Clone)]
pub enum AuthMethod {
    /// A browser session with a Zitadel access token.
    Session {
        /// The user holds the platform `admin` role.
        admin: bool,
        /// The session was authenticated with a second factor.
        second_factor: bool,
    },
    /// A personal access token.
    Token { id: Uuid, scope: TokenScope },
    /// An operator seeing the app as this user, read-only, for a while.
    ViewAs {
        session: Uuid,
        admin_id: Uuid,
        expires_at: time::OffsetDateTime,
    },
}

/// Prefix of the tokens of "view as" sessions.
pub const VIEW_PREFIX: &str = "tview_";

impl Principal {
    pub fn user_id(&self) -> Uuid {
        self.user.id
    }

    /// True when this principal may write. Read-scoped tokens may not.
    pub fn can_write(&self) -> bool {
        !matches!(
            self.via,
            AuthMethod::Token {
                scope: TokenScope::Read,
                ..
            } | AuthMethod::ViewAs { .. }
        )
    }

    /// True for an operator's own browser session (admin role).
    pub fn is_operator(&self) -> bool {
        matches!(self.via, AuthMethod::Session { admin: true, .. })
    }

    /// True when an operator is looking through this user's eyes.
    pub fn is_view_as(&self) -> bool {
        matches!(self.via, AuthMethod::ViewAs { .. })
    }

    /// Admin routes need the admin role and a second factor in a browser
    /// session. Tokens never grant admin access.
    pub fn require_admin(&self) -> Result<(), ApiError> {
        match self.via {
            AuthMethod::Session {
                admin: true,
                second_factor: true,
            } => Ok(()),
            AuthMethod::Session {
                admin: true,
                second_factor: false,
            } => Err(ApiError::new(
                ErrorCode::Forbidden,
                "admin access requires a session signed in with a second factor",
            )),
            _ => Err(ApiError::forbidden()),
        }
    }

    pub fn require_write(&self) -> Result<(), ApiError> {
        if self.can_write() {
            Ok(())
        } else {
            Err(ApiError::new(
                ErrorCode::Forbidden,
                "this token is read-only",
            ))
        }
    }
}

/// Validates credentials and loads the user.
#[derive(Clone)]
pub struct Authenticator {
    inner: Arc<Inner>,
}

struct Inner {
    jwt: JwtVerifier,
    db: Db,
    /// Maintenance message, cached for a few seconds: read on every write.
    maintenance: std::sync::Mutex<Option<(std::time::Instant, Option<String>)>>,
}

/// Settings key of maintenance mode: `{"enabled": bool, "message": str}`.
pub const MAINTENANCE_KEY: &str = "maintenance";
/// Settings key of sign-up rules: `{"block_disposable": bool}`.
pub const SIGNUPS_KEY: &str = "signups";
const MAINTENANCE_TTL: std::time::Duration = std::time::Duration::from_secs(5);

impl Authenticator {
    pub fn new(config: &AuthConfig, db: Db) -> Self {
        Self {
            inner: Arc::new(Inner {
                jwt: JwtVerifier::new(config),
                db,
                maintenance: std::sync::Mutex::new(None),
            }),
        }
    }

    pub fn with_verifier(jwt: JwtVerifier, db: Db) -> Self {
        Self {
            inner: Arc::new(Inner {
                jwt,
                db,
                maintenance: std::sync::Mutex::new(None),
            }),
        }
    }

    /// The maintenance message when maintenance mode is on. Cached for a
    /// few seconds; [`Authenticator::forget_maintenance`] drops the cache.
    pub async fn maintenance(&self) -> Option<String> {
        if let Ok(cache) = self.inner.maintenance.lock()
            && let Some((at, value)) = cache.as_ref()
            && at.elapsed() < MAINTENANCE_TTL
        {
            return value.clone();
        }
        let value = match self.inner.db.ops().setting(MAINTENANCE_KEY).await {
            Ok(Some(v)) if v["enabled"].as_bool() == Some(true) => Some(
                v["message"]
                    .as_str()
                    .filter(|m| !m.trim().is_empty())
                    .unwrap_or("TexInk is under maintenance")
                    .to_owned(),
            ),
            Ok(_) => None,
            Err(error) => {
                tracing::warn!(%error, "could not read maintenance mode");
                None
            }
        };
        if let Ok(mut cache) = self.inner.maintenance.lock() {
            *cache = Some((std::time::Instant::now(), value.clone()));
        }
        value
    }

    pub fn forget_maintenance(&self) {
        if let Ok(mut cache) = self.inner.maintenance.lock() {
            *cache = None;
        }
    }

    /// Refuses a brand-new account from a blocked email domain, or from a
    /// throwaway-address service when blocking is on. The account is kept,
    /// banned, so the abuse page lists it.
    async fn check_new_account(&self, user: &User) -> Result<(), ApiError> {
        let fresh = time::OffsetDateTime::now_utc() - user.created_at < time::Duration::seconds(10);
        if !fresh || user.is_banned() {
            return Ok(());
        }
        let ops = self.inner.db.ops();
        let domain = texink_db::ops::email_domain(&user.email);
        if domain.is_empty() {
            return Ok(());
        }
        let blocked = ops.is_blocked_domain(&domain).await?
            || (texink_db::ops::is_disposable(&domain)
                && ops
                    .setting(SIGNUPS_KEY)
                    .await?
                    .is_some_and(|v| v["block_disposable"].as_bool() == Some(true)));
        if blocked {
            self.inner
                .db
                .users()
                .set_ban(user.id, Some("Sign-up from a blocked email domain"))
                .await?;
            tracing::info!(user = %user.id, %domain, "sign-up refused");
            return Err(ApiError::new(
                ErrorCode::Forbidden,
                "sign-ups from this email domain are not accepted",
            ));
        }
        Ok(())
    }

    pub fn verifier(&self) -> &JwtVerifier {
        &self.inner.jwt
    }

    /// Authenticates a bearer credential: a personal access token when it
    /// carries the TexInk prefix, otherwise a Zitadel JWT. Banned users are
    /// refused here, so every route and socket refuses them.
    pub async fn authenticate(&self, bearer: &str) -> Result<Principal, ApiError> {
        self.authenticate_with_id_token(bearer, None).await
    }

    /// Like [`Authenticator::authenticate`], with the ID token the browser
    /// holds for the same session. Zitadel puts the profile and `amr` in ID
    /// tokens only; an invalid or foreign ID token is ignored.
    pub async fn authenticate_with_id_token(
        &self,
        bearer: &str,
        id_token: Option<&str>,
    ) -> Result<Principal, ApiError> {
        // An operator may look at a suspended account, so no ban check.
        if bearer.starts_with(VIEW_PREFIX) {
            return self.authenticate_view(bearer).await;
        }
        let principal = if pat::looks_like_token(bearer) {
            self.authenticate_token(bearer).await?
        } else {
            self.authenticate_session(bearer, id_token).await?
        };
        if principal.user.is_banned() {
            return Err(ApiError::new(
                ErrorCode::AccountBanned,
                "this account is suspended",
            ));
        }
        Ok(principal)
    }

    async fn authenticate_session(
        &self,
        jwt: &str,
        id_token: Option<&str>,
    ) -> Result<Principal, ApiError> {
        let mut claims = self
            .inner
            .jwt
            .verify(jwt)
            .await
            .map_err(|error| match error {
                VerifyError::Keys(source) => ApiError::internal(source),
                other => {
                    tracing::debug!(error = %other, "rejected access token");
                    ApiError::unauthenticated()
                }
            })?;
        if let Some(id_token) = id_token.map(str::trim).filter(|t| !t.is_empty()) {
            match self.inner.jwt.verify_id_token(id_token).await {
                Ok(id) => claims.merge_id_token(id),
                Err(error) => tracing::debug!(error = %error, "ignored ID token"),
            }
        }
        let identity = claims.identity();
        // A token issued before its account was deleted must not bring the
        // account back. One without `iat` is refused too while a tombstone
        // exists.
        if let Some(deleted_at) = self.inner.db.users().deleted_at(&identity.subject).await?
            && identity.issued_at.is_none_or(|iat| iat <= deleted_at)
        {
            return Err(ApiError::unauthenticated());
        }
        let user = self.inner.db.users().upsert_from_claims(&identity).await?;
        self.check_new_account(&user).await?;
        Ok(Principal {
            user,
            via: AuthMethod::Session {
                admin: claims.is_admin(),
                second_factor: claims.has_second_factor(),
            },
        })
    }

    async fn authenticate_view(&self, raw: &str) -> Result<Principal, ApiError> {
        let view = self
            .inner
            .db
            .support()
            .live_view(&pat::hash(raw))
            .await?
            .ok_or_else(ApiError::unauthenticated)?;
        let user = self.inner.db.users().by_id(view.user_id).await?;
        Ok(Principal {
            user,
            via: AuthMethod::ViewAs {
                session: view.id,
                admin_id: view.admin_id,
                expires_at: view.expires_at,
            },
        })
    }

    async fn authenticate_token(&self, raw: &str) -> Result<Principal, ApiError> {
        let hash = pat::hash(raw);
        let token = self
            .inner
            .db
            .tokens()
            .use_by_hash(&hash)
            .await?
            .filter(|t| t.is_usable(time::OffsetDateTime::now_utc()))
            .ok_or_else(ApiError::unauthenticated)?;
        let user = self.inner.db.users().by_id(token.user_id).await?;
        Ok(Principal {
            user,
            via: AuthMethod::Token {
                id: token.id,
                scope: token.scope,
            },
        })
    }
}

/// Extracts the credential from an `Authorization: Bearer` header value.
pub fn bearer(header: Option<&str>) -> Option<&str> {
    let value = header?.trim();
    let (scheme, token) = value.split_once(' ')?;
    scheme
        .eq_ignore_ascii_case("bearer")
        .then(|| token.trim())
        .filter(|t| !t.is_empty())
}

#[cfg(test)]
mod tests {
    use super::bearer;

    #[test]
    fn parses_bearer_headers() {
        assert_eq!(bearer(Some("Bearer abc")), Some("abc"));
        assert_eq!(bearer(Some("bearer  abc ")), Some("abc"));
        assert_eq!(bearer(Some("Basic abc")), None);
        assert_eq!(bearer(Some("Bearer ")), None);
        assert_eq!(bearer(None), None);
    }
}
