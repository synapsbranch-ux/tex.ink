//! Zitadel access token validation against signing keys fetched from the
//! issuer's discovery document and cached.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use jsonwebtoken::jwk::JwkSet;
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header};
use serde::Deserialize;
use texink_config::AuthConfig;
use texink_db::users::IdentityClaims;
use tokio::sync::RwLock;

/// Minimum time between two key refreshes triggered by an unknown key id,
/// so forged tokens cannot make the server hammer the issuer.
const MIN_REFRESH_INTERVAL: Duration = Duration::from_secs(30);
/// Platform role that opens the admin console.
pub const ADMIN_ROLE: &str = "admin";

#[derive(Debug, thiserror::Error)]
pub enum VerifyError {
    #[error("malformed token: {0}")]
    Malformed(String),
    #[error("unknown signing key")]
    UnknownKey,
    #[error("invalid token: {0}")]
    Invalid(String),
    #[error("could not load signing keys: {0}")]
    Keys(String),
}

/// Claims TexInk reads from a Zitadel access token. Zitadel's JWT access
/// tokens carry no profile and no `amr`; those come from the ID token the
/// browser sends next to it (see [`IdTokenClaims`] and docs/deploy.md).
#[derive(Debug, Clone, Deserialize)]
pub struct SessionClaims {
    pub sub: String,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub email_verified: Option<bool>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub preferred_username: Option<String>,
    #[serde(default)]
    pub picture: Option<String>,
    /// Authentication methods, such as `pwd`, `mfa`, `otp`, `u2f`.
    #[serde(default)]
    pub amr: Vec<String>,
    /// Issue time, seconds since the epoch.
    #[serde(default)]
    pub iat: Option<i64>,
    #[serde(rename = "urn:zitadel:iam:org:project:roles", default)]
    pub roles: HashMap<String, serde_json::Value>,
}

/// Claims read from the ID token a browser sends in `x-id-token` beside its
/// access token: the profile and how the user signed in (`amr`). Zitadel
/// puts both in the ID token only.
#[derive(Debug, Clone, Deserialize)]
pub struct IdTokenClaims {
    pub sub: String,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub email_verified: Option<bool>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub preferred_username: Option<String>,
    #[serde(default)]
    pub picture: Option<String>,
    #[serde(default)]
    pub amr: Vec<String>,
}

impl SessionClaims {
    /// Fills what the access token lacks from an ID token of the same user.
    /// Values the access token carries win.
    pub fn merge_id_token(&mut self, id: IdTokenClaims) {
        if id.sub != self.sub {
            return;
        }
        if self.email.as_deref().is_none_or(str::is_empty) {
            self.email = id.email;
            self.email_verified = id.email_verified;
        }
        self.name = self.name.take().or(id.name);
        self.preferred_username = self.preferred_username.take().or(id.preferred_username);
        self.picture = self.picture.take().or(id.picture);
        for method in id.amr {
            if !self.amr.contains(&method) {
                self.amr.push(method);
            }
        }
    }

    pub fn is_admin(&self) -> bool {
        self.roles.contains_key(ADMIN_ROLE)
    }

    pub fn has_second_factor(&self) -> bool {
        self.amr
            .iter()
            .any(|m| matches!(m.as_str(), "mfa" | "otp" | "u2f" | "hwk" | "swk"))
    }

    pub fn identity(&self) -> IdentityClaims {
        let email = self.email.clone().unwrap_or_default();
        let display_name = self
            .name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .or_else(|| self.preferred_username.clone())
            .or_else(|| email.split('@').next().map(str::to_owned))
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "TexInk user".to_owned());
        IdentityClaims {
            subject: self.sub.clone(),
            email,
            email_verified: self.email_verified.unwrap_or(false),
            display_name,
            avatar_url: self.picture.clone(),
            issued_at: self
                .iat
                .and_then(|t| time::OffsetDateTime::from_unix_timestamp(t).ok()),
        }
    }
}

#[derive(Clone)]
pub struct JwtVerifier {
    inner: Arc<Inner>,
}

struct Inner {
    issuer: String,
    audiences: Vec<String>,
    /// The web client id: the audience of ID tokens.
    client_id: String,
    ttl: Duration,
    min_refresh: Duration,
    source: KeySource,
    cache: RwLock<Option<CachedKeys>>,
}

enum KeySource {
    Discovery(reqwest::Client),
    Static,
}

struct CachedKeys {
    keys: JwkSet,
    fetched_at: Instant,
}

#[derive(Deserialize)]
struct Discovery {
    jwks_uri: String,
}

impl JwtVerifier {
    pub fn new(config: &AuthConfig) -> Self {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self::build(config, KeySource::Discovery(client), None)
    }

    /// A verifier with fixed keys, for tests and offline tools.
    pub fn with_keys(config: &AuthConfig, keys: JwkSet) -> Self {
        Self::build(
            config,
            KeySource::Static,
            Some(CachedKeys {
                keys,
                fetched_at: Instant::now(),
            }),
        )
    }

    /// Like [`JwtVerifier::new`] with a custom minimum interval between key
    /// refreshes. Tests use zero to exercise key rotation without waiting.
    pub fn with_min_refresh(config: &AuthConfig, min_refresh: Duration) -> Self {
        let mut verifier = Self::new(config);
        if let Some(inner) = Arc::get_mut(&mut verifier.inner) {
            inner.min_refresh = min_refresh;
        }
        verifier
    }

    fn build(config: &AuthConfig, source: KeySource, cache: Option<CachedKeys>) -> Self {
        Self {
            inner: Arc::new(Inner {
                issuer: config.issuer.trim_end_matches('/').to_owned(),
                audiences: config.audiences.clone(),
                client_id: config.web_client_id.trim().to_owned(),
                ttl: Duration::from_secs(config.jwks_cache_secs),
                min_refresh: MIN_REFRESH_INTERVAL,
                source,
                cache: RwLock::new(cache),
            }),
        }
    }

    pub async fn verify(&self, token: &str) -> Result<SessionClaims, VerifyError> {
        let audiences = self.inner.audiences.clone();
        self.decode(token, &audiences).await
    }

    /// Verifies an ID token issued to the web client: same issuer and keys
    /// as access tokens, audience the web client id. Refused when no web
    /// client id is configured.
    pub async fn verify_id_token(&self, token: &str) -> Result<IdTokenClaims, VerifyError> {
        if self.inner.client_id.is_empty() {
            return Err(VerifyError::Invalid("no web client id configured".into()));
        }
        let audiences = [self.inner.client_id.clone()];
        self.decode(token, &audiences).await
    }

    async fn decode<T: serde::de::DeserializeOwned>(
        &self,
        token: &str,
        audiences: &[String],
    ) -> Result<T, VerifyError> {
        let header = decode_header(token).map_err(|e| VerifyError::Malformed(e.to_string()))?;
        let kid = header
            .kid
            .ok_or_else(|| VerifyError::Malformed("missing kid".into()))?;
        if !matches!(
            header.alg,
            Algorithm::RS256 | Algorithm::ES256 | Algorithm::EdDSA
        ) {
            return Err(VerifyError::Invalid(format!(
                "algorithm {:?} not accepted",
                header.alg
            )));
        }
        let key = self.key_for(&kid).await?;

        let mut validation = Validation::new(header.alg);
        validation.set_issuer(&[&self.inner.issuer]);
        if audiences.is_empty() {
            validation.validate_aud = false;
        } else {
            validation.set_audience(audiences);
        }
        validation.set_required_spec_claims(&["exp", "iss", "sub"]);
        validation.leeway = 30;
        decode::<T>(token, &key, &validation)
            .map(|data| data.claims)
            .map_err(|e| VerifyError::Invalid(e.to_string()))
    }

    async fn key_for(&self, kid: &str) -> Result<DecodingKey, VerifyError> {
        let is_static = matches!(self.inner.source, KeySource::Static);
        {
            let cache = self.inner.cache.read().await;
            if let Some(cached) = cache.as_ref() {
                let fresh = is_static || cached.fetched_at.elapsed() < self.inner.ttl;
                if let (true, Some(jwk)) = (fresh, cached.keys.find(kid)) {
                    return DecodingKey::from_jwk(jwk)
                        .map_err(|e| VerifyError::Keys(e.to_string()));
                }
            }
        }
        if is_static {
            return Err(VerifyError::UnknownKey);
        }
        // Expired cache or an unknown key id (the issuer may have rotated).
        let keys = self.refresh().await?;
        let jwk = keys.find(kid).ok_or(VerifyError::UnknownKey)?;
        DecodingKey::from_jwk(jwk).map_err(|e| VerifyError::Keys(e.to_string()))
    }

    async fn refresh(&self) -> Result<JwkSet, VerifyError> {
        let KeySource::Discovery(client) = &self.inner.source else {
            return Err(VerifyError::UnknownKey);
        };
        let mut cache = self.inner.cache.write().await;
        // Another request may have refreshed while this one waited.
        if let Some(cached) = cache.as_ref()
            && cached.fetched_at.elapsed() < self.inner.min_refresh
        {
            return Ok(cached.keys.clone());
        }
        let url = format!("{}/.well-known/openid-configuration", self.inner.issuer);
        let discovery: Discovery = fetch_json(client, &url).await?;
        let keys: JwkSet = fetch_json(client, &discovery.jwks_uri).await?;
        tracing::info!(
            count = keys.keys.len(),
            "loaded identity provider signing keys"
        );
        *cache = Some(CachedKeys {
            keys: keys.clone(),
            fetched_at: Instant::now(),
        });
        Ok(keys)
    }
}

async fn fetch_json<T: serde::de::DeserializeOwned>(
    client: &reqwest::Client,
    url: &str,
) -> Result<T, VerifyError> {
    client
        .get(url)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|e| VerifyError::Keys(format!("{url}: {e}")))?
        .json()
        .await
        .map_err(|e| VerifyError::Keys(format!("{url}: {e}")))
}
