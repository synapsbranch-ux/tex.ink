//! Personal access tokens: `tink_` followed by 32 random bytes in base64url.
//! Only the SHA-256 hash is stored.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};

pub const PREFIX: &str = "tink_";
const DISPLAY_PREFIX_LEN: usize = PREFIX.len() + 6;

pub struct GeneratedToken {
    /// The full token, shown to the user once.
    pub token: String,
    /// The first characters, kept to tell tokens apart in lists.
    pub display_prefix: String,
    pub hash: Vec<u8>,
}

pub fn generate() -> Result<GeneratedToken, getrandom::Error> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)?;
    let token = format!("{PREFIX}{}", URL_SAFE_NO_PAD.encode(bytes));
    Ok(GeneratedToken {
        display_prefix: token[..DISPLAY_PREFIX_LEN].to_owned(),
        hash: hash(&token),
        token,
    })
}

/// A token for an operator's "view as" session: (token, hash).
pub fn generate_view() -> Result<(String, Vec<u8>), getrandom::Error> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes)?;
    let token = format!("{}{}", crate::VIEW_PREFIX, URL_SAFE_NO_PAD.encode(bytes));
    let hash = hash(&token);
    Ok((token, hash))
}

pub fn hash(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

pub fn looks_like_token(value: &str) -> bool {
    value.starts_with(PREFIX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_unique_and_hash_stably() {
        let a = generate().unwrap();
        let b = generate().unwrap();
        assert_ne!(a.token, b.token);
        assert!(looks_like_token(&a.token));
        assert_eq!(a.token.len(), PREFIX.len() + 43);
        assert_eq!(hash(&a.token), a.hash);
        assert!(a.token.starts_with(&a.display_prefix));
    }
}
