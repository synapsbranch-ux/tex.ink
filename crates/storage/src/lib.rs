//! Content-addressed blob storage over `object_store`. Every binary file is
//! stored once under its SHA-256, so copies and versions never duplicate a
//! blob. Browsers and compile workers move bytes directly with presigned
//! URLs whose size (and, on S3, checksum) is part of the signature.

mod local_sign;
mod outputs;

use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use http::{HeaderName, HeaderValue, Method};
use object_store::aws::AmazonS3Builder;
use object_store::local::LocalFileSystem;
use object_store::path::Path;
use object_store::signer::{SignedUrlOptions, Signer};
use object_store::{ObjectStore, ObjectStoreExt, PutPayload};
use sha2::{Digest, Sha256};
use texink_config::{StorageBackend, StorageConfig};

pub use local_sign::{LocalSigner, SignedRequest};
pub use outputs::OutputKind;

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("invalid blob hash")]
    BadHash,
    #[error("blob not found")]
    NotFound,
    #[error("content does not match its hash")]
    HashMismatch,
    #[error("storage configuration: {0}")]
    Config(String),
    #[error(transparent)]
    Store(#[from] object_store::Error),
}

pub type StorageResult<T> = Result<T, StorageError>;

/// A lowercase hex SHA-256, checked on construction.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct BlobHash(String);

impl BlobHash {
    pub fn parse(hex: &str) -> StorageResult<Self> {
        let valid = hex.len() == 64
            && hex
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        if valid {
            Ok(Self(hex.to_owned()))
        } else {
            Err(StorageError::BadHash)
        }
    }

    pub fn of(data: &[u8]) -> Self {
        Self(hex::encode(Sha256::digest(data)))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    fn raw(&self) -> Vec<u8> {
        hex::decode(&self.0).unwrap_or_default()
    }

    fn path(&self) -> Path {
        Path::from(format!("blobs/{}/{}", &self.0[..2], self.0))
    }
}

impl std::fmt::Display for BlobHash {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// How a client performs a presigned request: the URL, and headers it must
/// send exactly as given.
#[derive(Debug, Clone)]
pub struct PresignedRequest {
    pub method: &'static str,
    pub url: String,
    pub headers: Vec<(String, String)>,
}

#[derive(Clone)]
pub struct Storage {
    store: Arc<dyn ObjectStore>,
    backend: Backend,
}

#[derive(Clone)]
enum Backend {
    S3(Arc<object_store::aws::AmazonS3>),
    /// Local disk: presigned URLs point at the server's own blob endpoint.
    Local(LocalSigner),
}

impl Storage {
    /// Builds the store from configuration. `public_url` is the server
    /// origin, used for local-disk presigned URLs; `secret` signs them.
    pub fn from_config(
        config: &StorageConfig,
        public_url: &str,
        secret: &[u8],
    ) -> StorageResult<Self> {
        match config.backend {
            StorageBackend::Local => {
                std::fs::create_dir_all(&config.local_path).map_err(|e| {
                    StorageError::Config(format!("{}: {e}", config.local_path.display()))
                })?;
                let store = LocalFileSystem::new_with_prefix(&config.local_path)?;
                Ok(Self {
                    store: Arc::new(store),
                    backend: Backend::Local(LocalSigner::new(public_url, secret)),
                })
            }
            StorageBackend::S3 => {
                let s3 = &config.s3;
                let mut builder = AmazonS3Builder::new()
                    .with_bucket_name(&s3.bucket)
                    .with_region(&s3.region)
                    .with_access_key_id(&s3.access_key_id)
                    .with_secret_access_key(&s3.secret_access_key)
                    .with_virtual_hosted_style_request(!s3.force_path_style);
                if let Some(endpoint) = &s3.endpoint {
                    builder = builder
                        .with_endpoint(endpoint)
                        .with_allow_http(endpoint.starts_with("http://"));
                }
                let store = Arc::new(builder.build()?);
                Ok(Self {
                    store: store.clone(),
                    backend: Backend::S3(store),
                })
            }
        }
    }

    /// A plain object store for `config`, without content addressing or
    /// presigned URLs (database backups use it).
    pub fn object_store(config: &StorageConfig) -> StorageResult<Arc<dyn ObjectStore>> {
        Ok(match config.backend {
            StorageBackend::Local => {
                std::fs::create_dir_all(&config.local_path).map_err(|e| {
                    StorageError::Config(format!("{}: {e}", config.local_path.display()))
                })?;
                Arc::new(LocalFileSystem::new_with_prefix(&config.local_path)?)
            }
            StorageBackend::S3 => {
                let s3 = &config.s3;
                let mut builder = AmazonS3Builder::new()
                    .with_bucket_name(&s3.bucket)
                    .with_region(&s3.region)
                    .with_access_key_id(&s3.access_key_id)
                    .with_secret_access_key(&s3.secret_access_key)
                    .with_virtual_hosted_style_request(!s3.force_path_style);
                if let Some(endpoint) = &s3.endpoint {
                    builder = builder
                        .with_endpoint(endpoint)
                        .with_allow_http(endpoint.starts_with("http://"));
                }
                Arc::new(builder.build()?)
            }
        })
    }

    /// A local-disk store with its own signing secret, for tests.
    pub fn local(root: &std::path::Path, public_url: &str, secret: &[u8]) -> StorageResult<Self> {
        let config = StorageConfig {
            backend: StorageBackend::Local,
            local_path: root.to_path_buf(),
            s3: Default::default(),
        };
        Self::from_config(&config, public_url, secret)
    }

    pub fn local_signer(&self) -> Option<&LocalSigner> {
        match &self.backend {
            Backend::Local(signer) => Some(signer),
            Backend::S3(_) => None,
        }
    }

    /// Stores bytes under their hash. Idempotent.
    pub async fn put(&self, data: Bytes) -> StorageResult<BlobHash> {
        let hash = BlobHash::of(&data);
        self.store
            .put(&hash.path(), PutPayload::from_bytes(data))
            .await?;
        Ok(hash)
    }

    /// Stores bytes that must match `expected`.
    pub async fn put_verified(&self, expected: &BlobHash, data: Bytes) -> StorageResult<()> {
        if &BlobHash::of(&data) != expected {
            return Err(StorageError::HashMismatch);
        }
        self.store
            .put(&expected.path(), PutPayload::from_bytes(data))
            .await?;
        Ok(())
    }

    pub async fn get(&self, hash: &BlobHash) -> StorageResult<Bytes> {
        match self.store.get(&hash.path()).await {
            Ok(result) => Ok(result.bytes().await?),
            Err(object_store::Error::NotFound { .. }) => Err(StorageError::NotFound),
            Err(e) => Err(e.into()),
        }
    }

    /// Size of a stored blob, or `None` when absent.
    pub async fn size(&self, hash: &BlobHash) -> StorageResult<Option<u64>> {
        match self.store.head(&hash.path()).await {
            Ok(meta) => Ok(Some(meta.size)),
            Err(object_store::Error::NotFound { .. }) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub async fn delete(&self, hash: &BlobHash) -> StorageResult<()> {
        match self.store.delete(&hash.path()).await {
            Ok(()) | Err(object_store::Error::NotFound { .. }) => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    /// A URL that lets the holder upload exactly `size` bytes hashing to
    /// `hash`, for `ttl`.
    pub async fn presign_put(
        &self,
        hash: &BlobHash,
        size: u64,
        ttl: Duration,
    ) -> StorageResult<PresignedRequest> {
        match &self.backend {
            Backend::S3(s3) => {
                let checksum = STANDARD.encode(hash.raw());
                // The signed SHA-256 checksum pins the exact bytes, and so
                // their size: S3 rejects any other body. (`content-length` is
                // set by the signer itself and cannot be bound here.)
                let options = SignedUrlOptions::new().with_signed_header(
                    HeaderName::from_static("x-amz-checksum-sha256"),
                    HeaderValue::from_str(&checksum)
                        .map_err(|e| StorageError::Config(e.to_string()))?,
                );
                let url = s3
                    .signed_url_opts(Method::PUT, &hash.path(), ttl, &options)
                    .await?;
                Ok(PresignedRequest {
                    method: "PUT",
                    url: url.to_string(),
                    headers: vec![
                        ("content-length".into(), size.to_string()),
                        ("x-amz-checksum-sha256".into(), checksum),
                    ],
                })
            }
            Backend::Local(signer) => Ok(PresignedRequest {
                method: "PUT",
                url: signer.sign(
                    SignedRequest::Put {
                        hash: hash.clone(),
                        size,
                    },
                    ttl,
                ),
                headers: vec![("content-length".into(), size.to_string())],
            }),
        }
    }

    /// A URL that lets the holder download a blob for `ttl`.
    pub async fn presign_get(&self, hash: &BlobHash, ttl: Duration) -> StorageResult<String> {
        match &self.backend {
            Backend::S3(s3) => Ok(s3
                .signed_url(Method::GET, &hash.path(), ttl)
                .await?
                .to_string()),
            Backend::Local(signer) => {
                Ok(signer.sign(SignedRequest::Get { hash: hash.clone() }, ttl))
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("texink-storage-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn hashes_are_validated() {
        assert!(BlobHash::parse(&"a".repeat(64)).is_ok());
        assert!(BlobHash::parse(&"A".repeat(64)).is_err());
        assert!(BlobHash::parse("../etc/passwd").is_err());
        assert_eq!(
            BlobHash::of(b"").as_str(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[tokio::test]
    async fn local_round_trip_and_presign() {
        let dir = temp_dir("rt");
        let storage = Storage::local(&dir, "http://localhost:8080", b"secret").unwrap();
        let hash = storage.put(Bytes::from_static(b"hello")).await.unwrap();
        assert_eq!(
            storage.get(&hash).await.unwrap(),
            Bytes::from_static(b"hello")
        );
        assert_eq!(storage.size(&hash).await.unwrap(), Some(5));
        assert!(
            storage
                .put_verified(&hash, Bytes::from_static(b"other"))
                .await
                .is_err()
        );

        let put = storage
            .presign_put(&hash, 5, Duration::from_secs(60))
            .await
            .unwrap();
        assert!(put.url.starts_with("http://localhost:8080/api/v1/blobs/"));
        let request = storage
            .local_signer()
            .unwrap()
            .verify_url(&put.url)
            .unwrap();
        assert_eq!(
            request,
            SignedRequest::Put {
                hash: hash.clone(),
                size: 5
            }
        );

        storage.delete(&hash).await.unwrap();
        assert_eq!(storage.size(&hash).await.unwrap(), None);
        assert!(matches!(
            storage.get(&hash).await,
            Err(StorageError::NotFound)
        ));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn s3_presigned_put_signs_size_and_checksum() {
        let config = StorageConfig {
            backend: StorageBackend::S3,
            local_path: Default::default(),
            s3: texink_config::S3Config {
                bucket: "texink".into(),
                region: "us-east-1".into(),
                endpoint: Some("http://localhost:9000".into()),
                access_key_id: "key".into(),
                secret_access_key: "secret".into(),
                force_path_style: true,
            },
        };
        let storage = Storage::from_config(&config, "http://localhost:8080", b"s").unwrap();
        let hash = BlobHash::of(b"data");
        let put = storage
            .presign_put(&hash, 4, Duration::from_secs(60))
            .await
            .unwrap();
        assert!(put.url.contains("X-Amz-Signature="));
        let signed = url::Url::parse(&put.url)
            .unwrap()
            .query_pairs()
            .find(|(k, _)| k == "X-Amz-SignedHeaders")
            .map(|(_, v)| v.into_owned())
            .unwrap();
        assert!(signed.contains("x-amz-checksum-sha256"));
        assert!(
            put.headers
                .iter()
                .any(|(k, v)| k == "content-length" && v == "4")
        );
    }
}
