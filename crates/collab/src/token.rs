//! Collaboration tokens: short-lived, HMAC-signed, bound to one user, one
//! project and one role. A browser fetches one from the API right before it
//! opens `/collab`, because browsers cannot set headers on a WebSocket.
//! The socket re-checks membership and bans when it opens and whenever
//! access changes, so revocation does not wait for expiry.

use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use texink_contracts::ProjectRole;
use time::OffsetDateTime;
use uuid::Uuid;

type HmacSha256 = Hmac<Sha256>;

/// How long a token can be used to open a socket.
pub const TOKEN_TTL: Duration = Duration::from_secs(60);

const PREFIX: &str = "ctk1";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollabClaims {
    #[serde(rename = "u")]
    pub user_id: Uuid,
    #[serde(rename = "p")]
    pub project_id: Uuid,
    #[serde(rename = "r")]
    pub role: ProjectRole,
    /// Expiry, Unix seconds.
    #[serde(rename = "e")]
    pub expires: i64,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum TokenError {
    #[error("malformed collaboration token")]
    Malformed,
    #[error("invalid collaboration token signature")]
    Signature,
    #[error("collaboration token expired")]
    Expired,
}

/// Issues and verifies collaboration tokens.
#[derive(Clone)]
pub struct CollabTokens {
    mac: HmacSha256,
}

impl std::fmt::Debug for CollabTokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CollabTokens").finish_non_exhaustive()
    }
}

impl CollabTokens {
    /// Derives the token key from the server signing secret, so it differs
    /// from every other key made from that secret.
    pub fn new(secret: &[u8]) -> Self {
        let mut key = [0u8; 32];
        if let Ok(mut mac) = HmacSha256::new_from_slice(secret) {
            mac.update(b"texink collab token key v1");
            key.copy_from_slice(&mac.finalize().into_bytes());
        }
        // HMAC accepts keys of any length, so the fallback is never taken.
        let mac = match HmacSha256::new_from_slice(&key) {
            Ok(mac) => mac,
            Err(_) => HmacSha256::new(&Default::default()),
        };
        Self { mac }
    }

    fn mac(&self) -> HmacSha256 {
        self.mac.clone()
    }

    /// Issues a token valid for [`TOKEN_TTL`].
    pub fn issue(
        &self,
        user_id: Uuid,
        project_id: Uuid,
        role: ProjectRole,
    ) -> (String, CollabClaims) {
        let now = OffsetDateTime::now_utc().unix_timestamp();
        let claims = CollabClaims {
            user_id,
            project_id,
            role,
            expires: now + TOKEN_TTL.as_secs() as i64,
        };
        (self.encode(&claims), claims)
    }

    fn encode(&self, claims: &CollabClaims) -> String {
        let body = serde_json::to_vec(claims).unwrap_or_default();
        let body = URL_SAFE_NO_PAD.encode(body);
        let signed = format!("{PREFIX}.{body}");
        let mut mac = self.mac();
        mac.update(signed.as_bytes());
        let sig = URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes());
        format!("{signed}.{sig}")
    }

    /// Checks the signature and expiry.
    pub fn verify(&self, token: &str) -> Result<CollabClaims, TokenError> {
        self.verify_at(token, OffsetDateTime::now_utc().unix_timestamp())
    }

    fn verify_at(&self, token: &str, now: i64) -> Result<CollabClaims, TokenError> {
        let (signed, sig) = token.rsplit_once('.').ok_or(TokenError::Malformed)?;
        let (prefix, body) = signed.split_once('.').ok_or(TokenError::Malformed)?;
        if prefix != PREFIX {
            return Err(TokenError::Malformed);
        }
        let sig = URL_SAFE_NO_PAD
            .decode(sig)
            .map_err(|_| TokenError::Malformed)?;
        let mut mac = self.mac();
        mac.update(signed.as_bytes());
        mac.verify_slice(&sig).map_err(|_| TokenError::Signature)?;
        let body = URL_SAFE_NO_PAD
            .decode(body)
            .map_err(|_| TokenError::Malformed)?;
        let claims: CollabClaims =
            serde_json::from_slice(&body).map_err(|_| TokenError::Malformed)?;
        if claims.expires <= now {
            return Err(TokenError::Expired);
        }
        Ok(claims)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn round_trip_and_rejections() {
        let tokens = CollabTokens::new(b"secret");
        let user = Uuid::now_v7();
        let project = Uuid::now_v7();
        let (token, claims) = tokens.issue(user, project, ProjectRole::Editor);
        assert_eq!(tokens.verify(&token).unwrap(), claims);
        assert_eq!(claims.role, ProjectRole::Editor);

        // Another secret, a changed body, or a late use all fail.
        let other = CollabTokens::new(b"other secret");
        assert_eq!(other.verify(&token), Err(TokenError::Signature));
        let forged = CollabClaims {
            role: ProjectRole::Owner,
            ..claims
        };
        let forged_body = URL_SAFE_NO_PAD.encode(serde_json::to_vec(&forged).unwrap());
        let sig = token.rsplit_once('.').unwrap().1;
        let tampered = format!("{PREFIX}.{forged_body}.{sig}");
        assert_eq!(tokens.verify(&tampered), Err(TokenError::Signature));
        assert_eq!(
            tokens.verify_at(&token, claims.expires),
            Err(TokenError::Expired)
        );
        assert_eq!(tokens.verify("nonsense"), Err(TokenError::Malformed));
    }
}
