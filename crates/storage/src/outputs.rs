//! Compile outputs: the PDF, SyncTeX file and logs of one compile, stored
//! under `outputs/<compile id>/` and moved with presigned URLs. Unlike
//! project files they are not known by hash before they exist, and they
//! expire.

use std::time::Duration;

use bytes::Bytes;
use http::Method;
use object_store::ObjectStoreExt;
use object_store::path::Path;
use object_store::signer::Signer;
use uuid::Uuid;

use crate::{Backend, PresignedRequest, SignedRequest, Storage, StorageError, StorageResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OutputKind {
    Pdf,
    Synctex,
    Log,
    /// BibTeX or Biber log.
    Blg,
}

impl OutputKind {
    pub const ALL: [OutputKind; 4] = [Self::Pdf, Self::Synctex, Self::Log, Self::Blg];

    pub fn name(self) -> &'static str {
        match self {
            Self::Pdf => "pdf",
            Self::Synctex => "synctex",
            Self::Log => "log",
            Self::Blg => "blg",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.name() == name)
    }

    pub fn content_type(self) -> &'static str {
        match self {
            Self::Pdf => "application/pdf",
            Self::Synctex => "application/gzip",
            Self::Log | Self::Blg => "text/plain; charset=utf-8",
        }
    }
}

pub(crate) fn output_path(compile: Uuid, kind: OutputKind) -> Path {
    Path::from(format!("outputs/{compile}/{}", kind.name()))
}

impl Storage {
    /// A URL a worker uploads one output to.
    pub async fn presign_output_put(
        &self,
        compile: Uuid,
        kind: OutputKind,
        ttl: Duration,
    ) -> StorageResult<PresignedRequest> {
        let url = match &self.backend {
            Backend::S3(s3) => s3
                .signed_url(Method::PUT, &output_path(compile, kind), ttl)
                .await?
                .to_string(),
            Backend::Local(signer) => signer.sign(SignedRequest::PutOutput { compile, kind }, ttl),
        };
        Ok(PresignedRequest {
            method: "PUT",
            url,
            headers: Vec::new(),
        })
    }

    /// A URL to download one output.
    pub async fn presign_output_get(
        &self,
        compile: Uuid,
        kind: OutputKind,
        ttl: Duration,
    ) -> StorageResult<String> {
        match &self.backend {
            Backend::S3(s3) => Ok(s3
                .signed_url(Method::GET, &output_path(compile, kind), ttl)
                .await?
                .to_string()),
            Backend::Local(signer) => {
                Ok(signer.sign(SignedRequest::GetOutput { compile, kind }, ttl))
            }
        }
    }

    pub async fn put_output(
        &self,
        compile: Uuid,
        kind: OutputKind,
        data: Bytes,
    ) -> StorageResult<()> {
        self.store
            .put(&output_path(compile, kind), data.into())
            .await?;
        Ok(())
    }

    pub async fn get_output(&self, compile: Uuid, kind: OutputKind) -> StorageResult<Bytes> {
        match self.store.get(&output_path(compile, kind)).await {
            Ok(result) => Ok(result.bytes().await?),
            Err(object_store::Error::NotFound { .. }) => Err(StorageError::NotFound),
            Err(e) => Err(e.into()),
        }
    }

    /// Deletes every output of a compile.
    pub async fn delete_outputs(&self, compile: Uuid) -> StorageResult<()> {
        for kind in OutputKind::ALL {
            match self.store.delete(&output_path(compile, kind)).await {
                Ok(()) | Err(object_store::Error::NotFound { .. }) => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }
}
