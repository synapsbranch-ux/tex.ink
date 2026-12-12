//! Project history (R4): versions of the whole project, the people who
//! edited since the last version, and the activity feed.
//!
//! A version lists every document and file with its path. Document text is
//! stored once per content in `history_texts`; files point at their blob,
//! which the version keeps alive through `blobs.refcount`.

use std::collections::HashMap;

use serde::Serialize;
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::files::{EntryKind, retain_blob};
use crate::{DbError, DbResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, sqlx::Type, utoipa::ToSchema)]
#[sqlx(type_name = "version_kind", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum VersionKind {
    /// Saved automatically while people work.
    Auto,
    /// Saved on request with a label.
    Label,
    /// Saved after a restore.
    Restore,
    /// Saved before a Git pull.
    Pull,
    /// The project's first content (import or creation).
    Import,
}

#[derive(Debug, Clone)]
pub struct Version {
    pub id: Uuid,
    pub project_id: Uuid,
    pub number: i32,
    pub kind: VersionKind,
    pub label: Option<String>,
    pub authors: Vec<Uuid>,
    pub created_by: Option<Uuid>,
    pub digest: String,
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone)]
pub struct VersionEntry {
    pub path: String,
    pub entry_id: Uuid,
    pub kind: EntryKind,
    pub text_sha256: Option<String>,
    pub blob_sha256: Option<String>,
    pub size: i64,
}

/// One document or file of a version being saved.
#[derive(Debug, Clone)]
pub struct NewVersionEntry {
    pub path: String,
    pub entry_id: Uuid,
    pub content: VersionContent,
    pub size: i64,
}

#[derive(Debug, Clone)]
pub enum VersionContent {
    /// Document text and its SHA-256.
    Text { sha256: String, body: String },
    /// A stored blob.
    Blob { sha256: String },
}

pub struct NewVersion<'a> {
    pub project_id: Uuid,
    pub kind: VersionKind,
    pub label: Option<&'a str>,
    pub created_by: Option<Uuid>,
    pub digest: &'a str,
    /// Save even when nothing changed since the last version (labels,
    /// restores, pulls).
    pub force: bool,
    pub entries: &'a [NewVersionEntry],
}

#[derive(Debug, Clone)]
pub struct Event {
    pub id: i64,
    pub user_id: Option<Uuid>,
    pub kind: String,
    pub data: serde_json::Value,
    pub created_at: OffsetDateTime,
}

pub struct History<'a> {
    pub(crate) pool: &'a PgPool,
}

/// Longest label, in characters.
pub const MAX_LABEL: usize = 200;

impl History<'_> {
    /// Records that people edited a project, for the next version's authors
    /// and for the automatic version schedule.
    pub async fn note_edit(&self, project_id: Uuid, users: &[Uuid]) -> DbResult<()> {
        if users.is_empty() {
            return Ok(());
        }
        sqlx::query!(
            "INSERT INTO history_pending (project_id, user_id)
             SELECT $1, u FROM unnest($2::uuid[]) AS u
             WHERE EXISTS (SELECT 1 FROM projects WHERE id = $1)
             ON CONFLICT (project_id, user_id) DO UPDATE SET last_at = now()",
            project_id,
            users
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Projects due for an automatic version: nobody edited for `idle_secs`,
    /// or the first unsaved edit is older than `max_age_secs`.
    pub async fn due(&self, idle_secs: i64, max_age_secs: i64, limit: i64) -> DbResult<Vec<Uuid>> {
        Ok(sqlx::query_scalar!(
            r#"SELECT project_id AS "id!" FROM history_pending
               GROUP BY project_id
               HAVING max(last_at) < now() - make_interval(secs => $1::float8)
                   OR min(first_at) < now() - make_interval(secs => $2::float8)
               ORDER BY min(first_at) LIMIT $3"#,
            idle_secs as f64,
            max_age_secs as f64,
            limit
        )
        .fetch_all(self.pool)
        .await?)
    }

    /// Saves a version. Returns `None` when nothing changed since the last
    /// one and `force` is off; the pending authors are cleared either way.
    pub async fn create(&self, new: NewVersion<'_>) -> DbResult<Option<Version>> {
        let mut tx = self.pool.begin().await?;
        // One version at a time per project.
        sqlx::query!(
            "SELECT id FROM projects WHERE id = $1 FOR UPDATE",
            new.project_id
        )
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(DbError::NotFound("project"))?;
        let last = sqlx::query!(
            "SELECT number, digest FROM project_versions WHERE project_id = $1
             ORDER BY number DESC LIMIT 1",
            new.project_id
        )
        .fetch_optional(&mut *tx)
        .await?;
        let mut authors = sqlx::query_scalar!(
            "DELETE FROM history_pending WHERE project_id = $1 RETURNING user_id",
            new.project_id
        )
        .fetch_all(&mut *tx)
        .await?;
        if !new.force && last.as_ref().is_some_and(|l| l.digest == new.digest) {
            tx.commit().await?;
            return Ok(None);
        }
        if let Some(by) = new.created_by
            && !authors.contains(&by)
            && new.kind != VersionKind::Auto
        {
            authors.push(by);
        }
        authors.sort();
        let number = last.map_or(1, |l| l.number + 1);
        let version = sqlx::query_as!(
            Version,
            r#"INSERT INTO project_versions
                 (id, project_id, number, kind, label, authors, created_by, digest)
               VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
               RETURNING id, project_id, number, kind AS "kind: VersionKind", label,
                         authors, created_by, digest, created_at"#,
            Uuid::now_v7(),
            new.project_id,
            number,
            new.kind as VersionKind,
            new.label,
            &authors,
            new.created_by,
            new.digest
        )
        .fetch_one(&mut *tx)
        .await?;
        for entry in new.entries {
            let (kind, text, blob) = match &entry.content {
                VersionContent::Text { sha256, body } => {
                    sqlx::query!(
                        "INSERT INTO history_texts (sha256, body) VALUES ($1, $2)
                         ON CONFLICT (sha256) DO NOTHING",
                        sha256,
                        body
                    )
                    .execute(&mut *tx)
                    .await?;
                    (EntryKind::Doc, Some(sha256.as_str()), None)
                }
                VersionContent::Blob { sha256 } => {
                    retain_blob(&mut tx, sha256, entry.size).await?;
                    (EntryKind::File, None, Some(sha256.as_str()))
                }
            };
            sqlx::query!(
                "INSERT INTO version_entries
                   (version_id, path, entry_id, kind, text_sha256, blob_sha256, size)
                 VALUES ($1, $2, $3, $4, $5, $6, $7)",
                version.id,
                entry.path,
                entry.entry_id,
                kind as EntryKind,
                text,
                blob,
                entry.size
            )
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(Some(version))
    }

    /// Versions newest first, not older than `since`, below `before` (a
    /// version number) when paging.
    pub async fn list(
        &self,
        project_id: Uuid,
        since: Option<OffsetDateTime>,
        before: Option<i32>,
        limit: i64,
    ) -> DbResult<Vec<Version>> {
        Ok(sqlx::query_as!(
            Version,
            r#"SELECT id, project_id, number, kind AS "kind: VersionKind", label, authors,
                      created_by, digest, created_at
               FROM project_versions
               WHERE project_id = $1
                 AND ($2::timestamptz IS NULL OR created_at >= $2)
                 AND ($3::int IS NULL OR number < $3)
               ORDER BY number DESC LIMIT $4"#,
            project_id,
            since,
            before,
            limit
        )
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn get(&self, project_id: Uuid, id: Uuid) -> DbResult<Version> {
        sqlx::query_as!(
            Version,
            r#"SELECT id, project_id, number, kind AS "kind: VersionKind", label, authors,
                      created_by, digest, created_at
               FROM project_versions WHERE project_id = $1 AND id = $2"#,
            project_id,
            id
        )
        .fetch_optional(self.pool)
        .await?
        .ok_or(DbError::NotFound("version"))
    }

    /// The version just before `number`, if any.
    pub async fn previous(&self, project_id: Uuid, number: i32) -> DbResult<Option<Version>> {
        Ok(sqlx::query_as!(
            Version,
            r#"SELECT id, project_id, number, kind AS "kind: VersionKind", label, authors,
                      created_by, digest, created_at
               FROM project_versions WHERE project_id = $1 AND number < $2
               ORDER BY number DESC LIMIT 1"#,
            project_id,
            number
        )
        .fetch_optional(self.pool)
        .await?)
    }

    pub async fn entries(&self, version_id: Uuid) -> DbResult<Vec<VersionEntry>> {
        Ok(sqlx::query_as!(
            VersionEntry,
            r#"SELECT path, entry_id, kind AS "kind: EntryKind", text_sha256, blob_sha256, size
               FROM version_entries WHERE version_id = $1 ORDER BY path"#,
            version_id
        )
        .fetch_all(self.pool)
        .await?)
    }

    /// Texts by their hash.
    pub async fn texts(&self, hashes: &[String]) -> DbResult<HashMap<String, String>> {
        Ok(sqlx::query!(
            "SELECT sha256, body FROM history_texts WHERE sha256 = ANY($1)",
            hashes
        )
        .fetch_all(self.pool)
        .await?
        .into_iter()
        .map(|r| (r.sha256, r.body))
        .collect())
    }

    /// Sets or clears a version's label.
    pub async fn set_label(
        &self,
        project_id: Uuid,
        id: Uuid,
        label: Option<&str>,
    ) -> DbResult<Version> {
        sqlx::query_as!(
            Version,
            r#"UPDATE project_versions SET label = $3 WHERE project_id = $1 AND id = $2
               RETURNING id, project_id, number, kind AS "kind: VersionKind", label, authors,
                         created_by, digest, created_at"#,
            project_id,
            id,
            label
        )
        .fetch_optional(self.pool)
        .await?
        .ok_or(DbError::NotFound("version"))
    }

    /// Adds an event to the project's activity feed.
    pub async fn log(
        &self,
        project_id: Uuid,
        user_id: Option<Uuid>,
        kind: &str,
        data: serde_json::Value,
    ) -> DbResult<()> {
        sqlx::query!(
            "INSERT INTO project_events (project_id, user_id, kind, data) VALUES ($1, $2, $3, $4)",
            project_id,
            user_id,
            kind,
            data
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Events newest first, not older than `since`, below `before` (an
    /// event id) when paging.
    pub async fn events(
        &self,
        project_id: Uuid,
        since: Option<OffsetDateTime>,
        before: Option<i64>,
        limit: i64,
    ) -> DbResult<Vec<Event>> {
        Ok(sqlx::query_as!(
            Event,
            r#"SELECT id, user_id, kind, data, created_at FROM project_events
               WHERE project_id = $1
                 AND ($2::timestamptz IS NULL OR created_at >= $2)
                 AND ($3::bigint IS NULL OR id < $3)
               ORDER BY id DESC LIMIT $4"#,
            project_id,
            since,
            before,
            limit
        )
        .fetch_all(self.pool)
        .await?)
    }

    /// Display names of users, for authors and the feed.
    pub async fn names(&self, ids: &[Uuid]) -> DbResult<HashMap<Uuid, String>> {
        Ok(
            sqlx::query!("SELECT id, display_name FROM users WHERE id = ANY($1)", ids)
                .fetch_all(self.pool)
                .await?
                .into_iter()
                .map(|r| (r.id, r.display_name))
                .collect(),
        )
    }
}
