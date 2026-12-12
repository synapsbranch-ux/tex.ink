//! Real-time collaboration: `yrs` documents, the y-sync protocol, leases
//! and relays between replicas.

pub mod text;

use texink_db::{Db, DbError};
use uuid::Uuid;
use yrs::Doc;

#[derive(Debug, thiserror::Error)]
pub enum CollabError {
    #[error(transparent)]
    Db(#[from] DbError),
    #[error(transparent)]
    Text(#[from] text::TextError),
}

impl From<CollabError> for texink_contracts::ApiError {
    fn from(error: CollabError) -> Self {
        match error {
            CollabError::Db(db) => db.into(),
            other => texink_contracts::ApiError::internal(other),
        }
    }
}

/// Loads a project's text document from storage (snapshot and log).
pub async fn load_project_doc(db: &Db, project_id: Uuid) -> Result<(Doc, i64), CollabError> {
    let (stored, snapshot_id) = db.collab().load(project_id).await?;
    let last = stored.last_id(snapshot_id);
    let doc = text::load(
        stored.snapshot.as_deref(),
        stored.updates.iter().map(|(_, d)| d.as_slice()),
    )?;
    Ok((doc, last))
}
