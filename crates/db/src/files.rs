//! Project file trees, document state, blobs and pending uploads.

use serde::{Deserialize, Serialize};
use sqlx::{PgPool, Postgres, Transaction};
use texink_contracts::new_id;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{DbError, DbResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(type_name = "entry_kind", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum EntryKind {
    Folder,
    Doc,
    File,
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub id: Uuid,
    pub project_id: Uuid,
    pub parent_id: Option<Uuid>,
    pub kind: EntryKind,
    pub name: String,
    pub blob_sha256: Option<String>,
    pub size: i64,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

pub enum NewEntry<'a> {
    Folder,
    /// A text document with its initial yrs state and text size.
    Doc {
        state: &'a [u8],
        size: i64,
    },
    /// A binary file already stored as a blob.
    File {
        sha256: &'a str,
        size: i64,
    },
}

#[derive(Debug, Clone)]
pub struct Upload {
    pub id: Uuid,
    pub user_id: Uuid,
    /// `None` for a zip import, which creates its project on confirmation.
    pub project_id: Option<Uuid>,
    pub parent_id: Option<Uuid>,
    pub name: String,
    pub sha256: String,
    pub size: i64,
    pub replace: bool,
    pub expires_at: OffsetDateTime,
}

pub struct NewUpload<'a> {
    pub user_id: Uuid,
    pub project_id: Option<Uuid>,
    pub parent_id: Option<Uuid>,
    pub name: &'a str,
    pub sha256: &'a str,
    pub size: i64,
    pub replace: bool,
    pub expires_at: OffsetDateTime,
}

pub struct Files<'a> {
    pub(crate) pool: &'a PgPool,
}

fn map_unique(error: sqlx::Error) -> DbError {
    match &error {
        sqlx::Error::Database(db) if db.code().as_deref() == Some("23505") => DbError::NameTaken,
        _ => DbError::Sqlx(error),
    }
}

impl Files<'_> {
    pub async fn list(&self, project_id: Uuid) -> DbResult<Vec<Entry>> {
        Ok(sqlx::query_as!(
            Entry,
            r#"SELECT id, project_id, parent_id, kind AS "kind: EntryKind", name, blob_sha256,
                      size, created_at, updated_at
               FROM project_entries WHERE project_id = $1 ORDER BY kind, lower(name)"#,
            project_id
        )
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn get(&self, project_id: Uuid, id: Uuid) -> DbResult<Entry> {
        sqlx::query_as!(
            Entry,
            r#"SELECT id, project_id, parent_id, kind AS "kind: EntryKind", name, blob_sha256,
                      size, created_at, updated_at
               FROM project_entries WHERE project_id = $1 AND id = $2"#,
            project_id,
            id
        )
        .fetch_optional(self.pool)
        .await?
        .ok_or(DbError::NotFound("file"))
    }

    /// Finds an entry by name inside a folder (`None` is the root).
    pub async fn find_child(
        &self,
        project_id: Uuid,
        parent_id: Option<Uuid>,
        name: &str,
    ) -> DbResult<Option<Entry>> {
        Ok(sqlx::query_as!(
            Entry,
            r#"SELECT id, project_id, parent_id, kind AS "kind: EntryKind", name, blob_sha256,
                      size, created_at, updated_at
               FROM project_entries
               WHERE project_id = $1 AND parent_id IS NOT DISTINCT FROM $2 AND name = $3"#,
            project_id,
            parent_id,
            name
        )
        .fetch_optional(self.pool)
        .await?)
    }

    /// Creates an entry. The parent must be a folder of the same project.
    pub async fn create(
        &self,
        project_id: Uuid,
        parent_id: Option<Uuid>,
        name: &str,
        created_by: Uuid,
        new: NewEntry<'_>,
    ) -> DbResult<Entry> {
        let mut tx = self.pool.begin().await?;
        let entry = create_in(&mut tx, project_id, parent_id, name, created_by, new).await?;
        tx.commit().await?;
        Ok(entry)
    }

    /// Renames and/or moves an entry. Moving a folder into itself or one of
    /// its descendants is refused.
    pub async fn rename_move(
        &self,
        project_id: Uuid,
        id: Uuid,
        name: &str,
        parent_id: Option<Uuid>,
    ) -> DbResult<Entry> {
        let mut tx = self.pool.begin().await?;
        if let Some(parent) = parent_id {
            check_folder(&mut tx, project_id, parent).await?;
            let cycle = sqlx::query_scalar!(
                r#"WITH RECURSIVE ancestors(id, parent_id) AS (
                     SELECT id, parent_id FROM project_entries WHERE id = $1
                     UNION ALL
                     SELECT e.id, e.parent_id FROM project_entries e
                     JOIN ancestors a ON e.id = a.parent_id
                   )
                   SELECT EXISTS (SELECT 1 FROM ancestors WHERE id = $2) AS "cycle!""#,
                parent,
                id
            )
            .fetch_one(&mut *tx)
            .await?;
            if cycle {
                return Err(DbError::Conflict("a folder cannot move inside itself"));
            }
        }
        let entry = sqlx::query_as!(
            Entry,
            r#"UPDATE project_entries SET name = $3, parent_id = $4, updated_at = now()
               WHERE project_id = $1 AND id = $2
               RETURNING id, project_id, parent_id, kind AS "kind: EntryKind", name,
                         blob_sha256, size, created_at, updated_at"#,
            project_id,
            id,
            name,
            parent_id
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_unique)?
        .ok_or(DbError::NotFound("file"))?;
        tx.commit().await?;
        Ok(entry)
    }

    /// Deletes an entry and everything below it, releasing blob references.
    pub async fn delete(&self, project_id: Uuid, id: Uuid) -> DbResult<()> {
        let mut tx = self.pool.begin().await?;
        let blobs = sqlx::query_scalar!(
            r#"WITH RECURSIVE subtree(id) AS (
                 SELECT id FROM project_entries WHERE project_id = $1 AND id = $2
                 UNION ALL
                 SELECT e.id FROM project_entries e JOIN subtree s ON e.parent_id = s.id
               )
               SELECT e.blob_sha256 AS "sha!" FROM project_entries e
               JOIN subtree s ON s.id = e.id WHERE e.blob_sha256 IS NOT NULL"#,
            project_id,
            id
        )
        .fetch_all(&mut *tx)
        .await?;
        let deleted = sqlx::query!(
            "DELETE FROM project_entries WHERE project_id = $1 AND id = $2",
            project_id,
            id
        )
        .execute(&mut *tx)
        .await?;
        if deleted.rows_affected() == 0 {
            return Err(DbError::NotFound("file"));
        }
        for sha in blobs {
            release_blob(&mut tx, &sha).await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Replaces a file's content with another blob.
    pub async fn replace_blob(
        &self,
        project_id: Uuid,
        id: Uuid,
        sha256: &str,
        size: i64,
    ) -> DbResult<Entry> {
        let mut tx = self.pool.begin().await?;
        retain_blob(&mut tx, sha256, size).await?;
        let old = sqlx::query_scalar!(
            "SELECT blob_sha256 FROM project_entries WHERE project_id = $1 AND id = $2 AND kind = 'file' FOR UPDATE",
            project_id,
            id
        )
        .fetch_optional(&mut *tx)
        .await?
        .flatten()
        .ok_or(DbError::NotFound("file"))?;
        let entry = sqlx::query_as!(
            Entry,
            r#"UPDATE project_entries SET blob_sha256 = $3, size = $4, updated_at = now()
               WHERE project_id = $1 AND id = $2
               RETURNING id, project_id, parent_id, kind AS "kind: EntryKind", name,
                         blob_sha256, size, created_at, updated_at"#,
            project_id,
            id,
            sha256,
            size
        )
        .fetch_one(&mut *tx)
        .await?;
        release_blob(&mut tx, &old).await?;
        tx.commit().await?;
        Ok(entry)
    }

    pub async fn doc_state(&self, doc_id: Uuid) -> DbResult<Vec<u8>> {
        sqlx::query_scalar!("SELECT state FROM doc_states WHERE doc_id = $1", doc_id)
            .fetch_optional(self.pool)
            .await?
            .ok_or(DbError::NotFound("document"))
    }

    /// Bytes used by every project of a workspace.
    pub async fn workspace_usage(&self, workspace_id: Uuid) -> DbResult<i64> {
        Ok(sqlx::query_scalar!(
            r#"SELECT COALESCE(sum(e.size), 0)::bigint AS "bytes!"
               FROM project_entries e JOIN projects p ON p.id = e.project_id
               WHERE p.workspace_id = $1"#,
            workspace_id
        )
        .fetch_one(self.pool)
        .await?)
    }

    pub async fn create_upload(&self, new: NewUpload<'_>) -> DbResult<Upload> {
        Ok(sqlx::query_as!(
            Upload,
            r#"INSERT INTO uploads (id, user_id, project_id, parent_id, name, sha256, size, replace, expires_at, purpose)
               VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, CASE WHEN $3::uuid IS NULL THEN 'import' ELSE 'file' END)
               RETURNING id, user_id, project_id, parent_id, name, sha256, size, replace, expires_at"#,
            new_id(),
            new.user_id,
            new.project_id,
            new.parent_id,
            new.name,
            new.sha256,
            new.size,
            new.replace,
            new.expires_at,
        )
        .fetch_one(self.pool)
        .await?)
    }

    /// Takes a pending upload (deleting it) if it belongs to `user_id` and
    /// has not expired.
    pub async fn take_upload(&self, id: Uuid, user_id: Uuid) -> DbResult<Upload> {
        sqlx::query_as!(
            Upload,
            r#"DELETE FROM uploads WHERE id = $1 AND user_id = $2 AND expires_at > now()
               RETURNING id, user_id, project_id, parent_id, name, sha256, size, replace, expires_at"#,
            id,
            user_id
        )
        .fetch_optional(self.pool)
        .await?
        .ok_or(DbError::NotFound("upload"))
    }

    /// Whether a pending upload expects these bytes. The local blob
    /// endpoint refuses bytes nobody asked to upload.
    pub async fn upload_pending(&self, sha256: &str, size: i64) -> DbResult<bool> {
        Ok(sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM uploads WHERE sha256 = $1 AND size = $2 AND expires_at > now()) AS "e!""#,
            sha256,
            size
        )
        .fetch_one(self.pool)
        .await?)
    }

    /// Registers a blob that nothing references, such as an imported
    /// archive once it has been unpacked. The sweeper deletes it later.
    pub async fn register_orphan(&self, sha256: &str, size: i64) -> DbResult<()> {
        sqlx::query!(
            "INSERT INTO blobs (sha256, size, refcount, orphaned_at) VALUES ($1, $2, 0, now())
             ON CONFLICT (sha256) DO UPDATE
               SET orphaned_at = CASE WHEN blobs.refcount = 0 THEN now() ELSE blobs.orphaned_at END",
            sha256,
            size
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Creates many entries at once under the root, making folders along
    /// each path. All or nothing.
    pub async fn create_tree(
        &self,
        project_id: Uuid,
        created_by: Uuid,
        items: &[TreeItem],
    ) -> DbResult<Vec<(String, Entry)>> {
        let mut tx = self.pool.begin().await?;
        let created = insert_tree(&mut tx, project_id, created_by, items).await?;
        tx.commit().await?;
        Ok(created)
    }

    /// Deletes expired uploads. Returns how many were removed.
    pub async fn purge_expired_uploads(&self) -> DbResult<u64> {
        Ok(
            sqlx::query!("DELETE FROM uploads WHERE expires_at <= now()")
                .execute(self.pool)
                .await?
                .rows_affected(),
        )
    }

    pub async fn blob_known(&self, sha256: &str) -> DbResult<Option<i64>> {
        Ok(
            sqlx::query_scalar!("SELECT size FROM blobs WHERE sha256 = $1", sha256)
                .fetch_optional(self.pool)
                .await?,
        )
    }

    /// Blobs without references for longer than `grace`, for the sweeper.
    pub async fn orphaned_blobs(&self, grace_secs: i64, limit: i64) -> DbResult<Vec<String>> {
        Ok(sqlx::query_scalar!(
            "SELECT sha256 FROM blobs
             WHERE refcount = 0 AND orphaned_at < now() - make_interval(secs => $1)
               AND NOT EXISTS (SELECT 1 FROM uploads u WHERE u.sha256 = blobs.sha256)
             ORDER BY orphaned_at LIMIT $2",
            grace_secs as f64,
            limit
        )
        .fetch_all(self.pool)
        .await?)
    }

    /// Removes a blob row if it is still unreferenced. Returns true when the
    /// caller should delete the object from storage.
    pub async fn forget_blob(&self, sha256: &str) -> DbResult<bool> {
        Ok(sqlx::query!(
            "DELETE FROM blobs WHERE sha256 = $1 AND refcount = 0",
            sha256
        )
        .execute(self.pool)
        .await?
        .rows_affected()
            == 1)
    }
}

async fn check_folder(
    tx: &mut Transaction<'_, Postgres>,
    project_id: Uuid,
    id: Uuid,
) -> DbResult<()> {
    let kind = sqlx::query_scalar!(
        r#"SELECT kind AS "kind: EntryKind" FROM project_entries WHERE project_id = $1 AND id = $2"#,
        project_id,
        id
    )
    .fetch_optional(&mut **tx)
    .await?;
    match kind {
        Some(EntryKind::Folder) => Ok(()),
        Some(_) => Err(DbError::Conflict("the parent is not a folder")),
        None => Err(DbError::NotFound("folder")),
    }
}

/// Adds a reference to a blob, registering it on first use.
pub(crate) async fn retain_blob(
    tx: &mut Transaction<'_, Postgres>,
    sha256: &str,
    size: i64,
) -> DbResult<()> {
    sqlx::query!(
        "INSERT INTO blobs (sha256, size, refcount) VALUES ($1, $2, 1)
         ON CONFLICT (sha256) DO UPDATE SET refcount = blobs.refcount + 1, orphaned_at = NULL",
        sha256,
        size
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

pub(crate) async fn release_blob(tx: &mut Transaction<'_, Postgres>, sha256: &str) -> DbResult<()> {
    sqlx::query!(
        "UPDATE blobs SET refcount = refcount - 1,
                          orphaned_at = CASE WHEN refcount = 1 THEN now() ELSE orphaned_at END
         WHERE sha256 = $1 AND refcount > 0",
        sha256
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}

pub(crate) async fn create_in(
    tx: &mut Transaction<'_, Postgres>,
    project_id: Uuid,
    parent_id: Option<Uuid>,
    name: &str,
    created_by: Uuid,
    new: NewEntry<'_>,
) -> DbResult<Entry> {
    if let Some(parent) = parent_id {
        check_folder(tx, project_id, parent).await?;
    }
    let (kind, sha, size) = match &new {
        NewEntry::Folder => (EntryKind::Folder, None, 0),
        NewEntry::Doc { size, .. } => (EntryKind::Doc, None, *size),
        NewEntry::File { sha256, size } => (EntryKind::File, Some(*sha256), *size),
    };
    if let NewEntry::File { sha256, size } = &new {
        retain_blob(tx, sha256, *size).await?;
    }
    let entry = sqlx::query_as!(
        Entry,
        r#"INSERT INTO project_entries (id, project_id, parent_id, kind, name, blob_sha256, size, created_by)
           VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
           RETURNING id, project_id, parent_id, kind AS "kind: EntryKind", name, blob_sha256,
                     size, created_at, updated_at"#,
        new_id(),
        project_id,
        parent_id,
        kind as EntryKind,
        name,
        sha,
        size,
        created_by
    )
    .fetch_one(&mut **tx)
    .await
    .map_err(map_unique)?;
    if let NewEntry::Doc { state, .. } = new {
        sqlx::query!(
            "INSERT INTO doc_states (doc_id, state) VALUES ($1, $2)",
            entry.id,
            state
        )
        .execute(&mut **tx)
        .await?;
    }
    sqlx::query!(
        "UPDATE projects SET last_activity_at = now() WHERE id = $1",
        project_id
    )
    .execute(&mut **tx)
    .await?;
    Ok(entry)
}

/// One file of a tree created in bulk.
pub struct TreeItem {
    /// Path components from the project root; the last one is the name.
    pub path: Vec<String>,
    pub content: TreeContent,
}

pub enum TreeContent {
    Doc { state: Vec<u8>, size: i64 },
    File { sha256: String, size: i64 },
}

pub(crate) async fn insert_tree(
    tx: &mut Transaction<'_, Postgres>,
    project_id: Uuid,
    created_by: Uuid,
    items: &[TreeItem],
) -> DbResult<Vec<(String, Entry)>> {
    let mut folders: std::collections::HashMap<Vec<String>, Uuid> =
        std::collections::HashMap::new();
    let mut created = Vec::with_capacity(items.len());
    for item in items {
        let Some((name, dirs)) = item.path.split_last() else {
            continue;
        };
        let mut parent: Option<Uuid> = None;
        for depth in 1..=dirs.len() {
            let key = dirs[..depth].to_vec();
            if let Some(id) = folders.get(&key) {
                parent = Some(*id);
                continue;
            }
            let folder = create_in(
                tx,
                project_id,
                parent,
                &dirs[depth - 1],
                created_by,
                NewEntry::Folder,
            )
            .await?;
            folders.insert(key, folder.id);
            parent = Some(folder.id);
        }
        let new = match &item.content {
            TreeContent::Doc { state, size } => NewEntry::Doc { state, size: *size },
            TreeContent::File { sha256, size } => NewEntry::File {
                sha256,
                size: *size,
            },
        };
        let entry = create_in(tx, project_id, parent, name, created_by, new).await?;
        created.push((item.path.join("/"), entry));
    }
    Ok(created)
}
