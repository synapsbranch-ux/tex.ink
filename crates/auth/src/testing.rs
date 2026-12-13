//! A local token issuer for tests, behind the `test-support` feature. It
//! signs tokens with an Ed25519 key generated at run time, so no private
//! key is ever committed.

use jsonwebtoken::jwk::{Jwk, JwkSet};
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use serde_json::{Value, json};
use texink_config::AuthConfig;

use crate::JwtVerifier;

pub const ISSUER: &str = "https://auth.texink.test";
pub const AUDIENCE: &str = "texink-project";

pub struct TestIssuer {
    key: EncodingKey,
    kid: String,
    pub jwk: Jwk,
}

impl TestIssuer {
    pub fn new(kid: &str) -> Self {
        let mut seed = [0u8; 32];
        getrandom::fill(&mut seed).unwrap_or_else(|e| panic!("random seed: {e}"));
        // PKCS#8 v1 wrapper for an Ed25519 private key.
        let mut der = vec![
            0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22,
            0x04, 0x20,
        ];
        der.extend_from_slice(&seed);
        let key = EncodingKey::from_ed_der(&der);
        let mut jwk =
            Jwk::from_encoding_key(&key, Algorithm::EdDSA).unwrap_or_else(|e| panic!("jwk: {e}"));
        jwk.common.key_id = Some(kid.to_owned());
        Self {
            key,
            kid: kid.to_owned(),
            jwk,
        }
    }

    pub fn config() -> AuthConfig {
        AuthConfig {
            issuer: ISSUER.into(),
            audiences: vec![AUDIENCE.into()],
            web_client_id: "texink-web".into(),
            jwks_cache_secs: 600,
            management_token: String::new(),
            management_url: String::new(),
            dns_resolver_url: String::new(),
        }
    }

    /// A verifier that trusts this issuer's key.
    pub fn verifier(&self) -> JwtVerifier {
        JwtVerifier::with_keys(
            &Self::config(),
            JwkSet {
                keys: vec![self.jwk.clone()],
            },
        )
    }

    pub fn sign(&self, claims: &Value) -> String {
        let mut header = Header::new(Algorithm::EdDSA);
        header.kid = Some(self.kid.clone());
        encode(&header, claims, &self.key).unwrap_or_else(|e| panic!("sign: {e}"))
    }

    /// Standard claims for a signed-in user.
    pub fn claims(subject: &str, name: &str) -> Value {
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        json!({
            "iss": ISSUER, "aud": [AUDIENCE], "sub": subject, "iat": now, "exp": now + 600,
            "email": format!("{subject}@example.com"), "email_verified": true,
            "name": name, "amr": ["pwd"],
        })
    }

    /// A signed token for a regular user.
    pub fn token_for(&self, subject: &str, name: &str) -> String {
        self.sign(&Self::claims(subject, name))
    }
}
