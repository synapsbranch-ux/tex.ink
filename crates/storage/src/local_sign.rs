//! Presigned URLs for the local-disk backend. They point at the server's
//! `/api/v1/blobs/{hash}` endpoint and carry an HMAC over the method, hash,
//! size and expiry.

use std::time::Duration;

use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use subtle::ConstantTimeEq;
use time::OffsetDateTime;

use crate::BlobHash;

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignedRequest {
    Put {
        hash: BlobHash,
        size: u64,
    },
    Get {
        hash: BlobHash,
    },
    PutOutput {
        compile: uuid::Uuid,
        kind: crate::OutputKind,
    },
    GetOutput {
        compile: uuid::Uuid,
        kind: crate::OutputKind,
    },
}

#[derive(Clone)]
pub struct LocalSigner {
    base: String,
    key: Vec<u8>,
}

impl std::fmt::Debug for LocalSigner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalSigner")
            .field("base", &self.base)
            .finish_non_exhaustive()
    }
}

impl LocalSigner {
    pub fn new(public_url: &str, secret: &[u8]) -> Self {
        Self {
            base: public_url.trim_end_matches('/').to_owned(),
            key: secret.to_vec(),
        }
    }

    fn mac(&self, message: &str) -> String {
        // HMAC takes keys of any length, so this only fails on a broken
        // build; an empty signature is then rejected by `verify`.
        let Ok(mut mac) = HmacSha256::new_from_slice(&self.key) else {
            return String::new();
        };
        mac.update(message.as_bytes());
        hex::encode(mac.finalize().into_bytes())
    }

    fn message(request: &SignedRequest, expires: i64) -> String {
        match request {
            SignedRequest::Put { hash, size } => format!("PUT\n{hash}\n{size}\n{expires}"),
            SignedRequest::Get { hash } => format!("GET\n{hash}\n\n{expires}"),
            SignedRequest::PutOutput { compile, kind } => {
                format!("OUTPUT-PUT\n{compile}/{}\n\n{expires}", kind.name())
            }
            SignedRequest::GetOutput { compile, kind } => {
                format!("OUTPUT-GET\n{compile}/{}\n\n{expires}", kind.name())
            }
        }
    }

    pub fn sign(&self, request: SignedRequest, ttl: Duration) -> String {
        let expires = OffsetDateTime::now_utc().unix_timestamp() + ttl.as_secs() as i64;
        let sig = self.mac(&Self::message(&request, expires));
        match &request {
            SignedRequest::Put { hash, size } => format!(
                "{}/api/v1/blobs/{hash}?op=put&size={size}&expires={expires}&sig={sig}",
                self.base
            ),
            SignedRequest::Get { hash } => {
                format!(
                    "{}/api/v1/blobs/{hash}?op=get&expires={expires}&sig={sig}",
                    self.base
                )
            }
            SignedRequest::PutOutput { compile, kind } => format!(
                "{}/api/v1/outputs/{compile}/{}?op=put&expires={expires}&sig={sig}",
                self.base,
                kind.name()
            ),
            SignedRequest::GetOutput { compile, kind } => format!(
                "{}/api/v1/outputs/{compile}/{}?op=get&expires={expires}&sig={sig}",
                self.base,
                kind.name()
            ),
        }
    }

    /// Checks a signed request's parameters. Returns the request when the
    /// signature is valid and unexpired.
    pub fn verify(
        &self,
        hash: &str,
        op: &str,
        size: Option<u64>,
        expires: i64,
        sig: &str,
    ) -> Option<SignedRequest> {
        if expires < OffsetDateTime::now_utc().unix_timestamp() {
            return None;
        }
        let hash = BlobHash::parse(hash).ok()?;
        let request = match (op, size) {
            ("put", Some(size)) => SignedRequest::Put { hash, size },
            ("get", None) => SignedRequest::Get { hash },
            _ => return None,
        };
        let expected = self.mac(&Self::message(&request, expires));
        if expected.is_empty() || sig.is_empty() {
            return None;
        }
        bool::from(expected.as_bytes().ct_eq(sig.as_bytes())).then_some(request)
    }

    /// Checks a signed output request.
    pub fn verify_output(
        &self,
        compile: uuid::Uuid,
        kind: crate::OutputKind,
        op: &str,
        expires: i64,
        sig: &str,
    ) -> Option<SignedRequest> {
        if expires < OffsetDateTime::now_utc().unix_timestamp() || sig.is_empty() {
            return None;
        }
        let request = match op {
            "put" => SignedRequest::PutOutput { compile, kind },
            "get" => SignedRequest::GetOutput { compile, kind },
            _ => return None,
        };
        let expected = self.mac(&Self::message(&request, expires));
        bool::from(expected.as_bytes().ct_eq(sig.as_bytes())).then_some(request)
    }

    /// Verifies a full URL produced by [`LocalSigner::sign`].
    pub fn verify_url(&self, url: &str) -> Option<SignedRequest> {
        let url = url::Url::parse(url).ok()?;
        let hash = url.path().rsplit('/').next()?.to_owned();
        let get = |k: &str| {
            url.query_pairs()
                .find(|(n, _)| n == k)
                .map(|(_, v)| v.into_owned())
        };
        self.verify(
            &hash,
            &get("op")?,
            get("size").and_then(|s| s.parse().ok()),
            get("expires")?.parse().ok()?,
            &get("sig")?,
        )
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn tampering_and_expiry_are_rejected() {
        let signer = LocalSigner::new("http://x", b"k");
        let hash = BlobHash::of(b"a");
        let url = signer.sign(
            SignedRequest::Put {
                hash: hash.clone(),
                size: 1,
            },
            Duration::from_secs(60),
        );
        assert!(signer.verify_url(&url).is_some());
        assert!(
            signer
                .verify_url(&url.replace("size=1", "size=2"))
                .is_none()
        );
        let other = LocalSigner::new("http://x", b"other-key");
        assert!(other.verify_url(&url).is_none());
        let expired = signer.verify(hash.as_str(), "get", None, 1, "00");
        assert!(expired.is_none());
    }
}
