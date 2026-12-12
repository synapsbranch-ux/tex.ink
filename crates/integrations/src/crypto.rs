//! Encryption at rest for integration tokens (GitHub, Zotero).
//!
//! AES-256-GCM with a random 96-bit nonce per value. The stored form is
//! `version byte || nonce || ciphertext and tag`. Each value is bound to a
//! context string (such as `github:access:<user id>`) through the associated
//! data, so a ciphertext copied to another row does not decrypt.

use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Nonce};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;

const VERSION: u8 = 1;
const NONCE_LEN: usize = 12;

#[derive(Debug, thiserror::Error)]
pub enum CipherError {
    #[error("the encryption key must be 32 bytes encoded in base64")]
    BadKey,
    #[error("no random bytes: {0}")]
    Random(String),
    #[error("the value could not be decrypted")]
    Decrypt,
}

/// Encrypts and decrypts tokens with the configured key.
#[derive(Clone)]
pub struct TokenCipher {
    cipher: Aes256Gcm,
}

impl std::fmt::Debug for TokenCipher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TokenCipher(..)")
    }
}

impl TokenCipher {
    /// A cipher from a base64 key of 32 bytes (`security.encryption_key`).
    pub fn from_base64(key: &str) -> Result<Self, CipherError> {
        let bytes = STANDARD
            .decode(key.trim())
            .map_err(|_| CipherError::BadKey)?;
        Self::from_bytes(&bytes)
    }

    /// A cipher whose key is derived from a master secret for one purpose
    /// (HMAC-SHA256), so the secret that signs URLs never encrypts tokens.
    pub fn derived(secret: &[u8], purpose: &str) -> Result<Self, CipherError> {
        use hmac::{Hmac, KeyInit as _, Mac};
        let mut mac =
            Hmac::<sha2::Sha256>::new_from_slice(secret).map_err(|_| CipherError::BadKey)?;
        mac.update(purpose.as_bytes());
        Self::from_bytes(&mac.finalize().into_bytes())
    }

    pub fn from_bytes(key: &[u8]) -> Result<Self, CipherError> {
        if key.len() != 32 {
            return Err(CipherError::BadKey);
        }
        let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| CipherError::BadKey)?;
        Ok(Self { cipher })
    }

    pub fn encrypt(&self, context: &str, plaintext: &[u8]) -> Result<Vec<u8>, CipherError> {
        let mut nonce = [0u8; NONCE_LEN];
        getrandom::fill(&mut nonce).map_err(|e| CipherError::Random(e.to_string()))?;
        let sealed = self
            .cipher
            .encrypt(
                &Nonce::from(nonce),
                Payload {
                    msg: plaintext,
                    aad: context.as_bytes(),
                },
            )
            .map_err(|_| CipherError::Decrypt)?;
        let mut out = Vec::with_capacity(1 + NONCE_LEN + sealed.len());
        out.push(VERSION);
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&sealed);
        Ok(out)
    }

    pub fn decrypt(&self, context: &str, stored: &[u8]) -> Result<Vec<u8>, CipherError> {
        let Some((&VERSION, rest)) = stored.split_first() else {
            return Err(CipherError::Decrypt);
        };
        if rest.len() < NONCE_LEN {
            return Err(CipherError::Decrypt);
        }
        let (nonce, sealed) = rest.split_at(NONCE_LEN);
        let nonce: [u8; NONCE_LEN] = nonce.try_into().map_err(|_| CipherError::Decrypt)?;
        self.cipher
            .decrypt(
                &Nonce::from(nonce),
                Payload {
                    msg: sealed,
                    aad: context.as_bytes(),
                },
            )
            .map_err(|_| CipherError::Decrypt)
    }

    pub fn encrypt_str(&self, context: &str, plaintext: &str) -> Result<Vec<u8>, CipherError> {
        self.encrypt(context, plaintext.as_bytes())
    }

    pub fn decrypt_str(&self, context: &str, stored: &[u8]) -> Result<String, CipherError> {
        String::from_utf8(self.decrypt(context, stored)?).map_err(|_| CipherError::Decrypt)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    fn cipher() -> TokenCipher {
        TokenCipher::from_bytes(&[7u8; 32]).unwrap()
    }

    #[test]
    fn round_trip_with_context() {
        let c = cipher();
        let sealed = c.encrypt_str("github:access:a", "ghu_secret").unwrap();
        assert!(!sealed.windows(10).any(|w| w == b"ghu_secret"));
        assert_eq!(
            c.decrypt_str("github:access:a", &sealed).unwrap(),
            "ghu_secret"
        );
        // Another row's context does not open it.
        assert!(c.decrypt_str("github:access:b", &sealed).is_err());
        // Nonces differ, so equal tokens do not look equal.
        assert_ne!(
            sealed,
            c.encrypt_str("github:access:a", "ghu_secret").unwrap()
        );
    }

    #[test]
    fn tampering_and_bad_keys_fail() {
        let c = cipher();
        let mut sealed = c.encrypt_str("x", "token").unwrap();
        let last = sealed.len() - 1;
        sealed[last] ^= 1;
        assert!(c.decrypt_str("x", &sealed).is_err());
        assert!(c.decrypt_str("x", &[]).is_err());
        assert!(TokenCipher::from_base64("c2hvcnQ=").is_err());
        let other = TokenCipher::derived(&[7u8; 32], "tokens").unwrap();
        let sealed = c.encrypt_str("x", "token").unwrap();
        assert!(other.decrypt_str("x", &sealed).is_err());
    }
}
