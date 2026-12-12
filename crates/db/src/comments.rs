//! Review comments: threads anchored to a range of a document, with replies.
//!
//! Anchors are Yjs relative positions (base64) made by the editor, so the
//! server stores them as opaque strings. Every change is announced on
//! [`PROJECT_EVENTS_CHANNEL`] so live editors refresh the thread.

use std::collections::HashMap;

use serde::Serialize;
use serde_json::Value;
use sqlx::PgPool;
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{DbError, DbResult};

/// Notifications for live editors: `{"project_id": "...", "event": {...}}`.
pub const PROJECT_EVENTS_CHANNEL: &str = "texink_project_events";
/// Threads (open or resolved) per project.
pub const MAX_THREADS: i64 = 10_000;
/// Comments per thread.
pub const MAX_COMMENTS: i64 = 500;

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Comment {
    pub id: Uuid,
    /// `None` once the author deleted their account.
    pub author_id: Option<Uuid>,
    pub author_name: Option<String>,
    pub body: String,
    /// Members mentioned with `@`.
    pub mentions: Vec<Uuid>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub edited_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct CommentThread {
    pub id: Uuid,
    pub file_id: Uuid,
    /// Base64 Yjs relative position of the range start.
    pub start: String,
    /// Base64 Yjs relative position of the range end.
    pub end: String,
    /// The commented text when the thread started.
    pub quote: String,
    /// The suggestion this thread discusses, if any.
    pub suggestion_id: Option<Uuid>,
    pub author_id: Option<Uuid>,
    pub assignee_id: Option<Uuid>,
    pub assignee_name: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub resolved_at: Option<OffsetDateTime>,
    pub resolved_by_name: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
    /// Oldest first; the first one opened the thread.
    pub comments: Vec<Comment>,
}

pub struct NewThread<'a> {
    pub project_id: Uuid,
    pub file_id: Uuid,
    pub start: &'a str,
    pub end: &'a str,
    pub quote: &'a str,
    pub suggestion_id: Option<Uuid>,
    pub author_id: Uuid,
    pub body: &'a str,
    pub mentions: &'a [Uuid],
}

/// What a deletion removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Deleted {
    Comment {
        thread_id: Uuid,
    },
    /// The last comment went, and its thread with it.
    Thread {
        thread_id: Uuid,
    },
}

pub struct Comments<'a> {
    pub(crate) pool: &'a PgPool,
}

struct ThreadRow {
    id: Uuid,
    file_id: Uuid,
    anchor_start: String,
    anchor_end: String,
    quote: String,
    suggestion_id: Option<Uuid>,
    author_id: Option<Uuid>,
    assignee_id: Option<Uuid>,
    assignee_name: Option<String>,
    resolved_at: Option<OffsetDateTime>,
    resolved_by_name: Option<String>,
    created_at: OffsetDateTime,
}

impl Comments<'_> {
    /// Every thread of the project, oldest first, with its comments.
    pub async fn threads(&self, project_id: Uuid) -> DbResult<Vec<CommentThread>> {
        let rows = sqlx::query_as!(
            ThreadRow,
            r#"SELECT t.id AS "id!", t.file_id AS "file_id!", t.anchor_start AS "anchor_start!",
                      t.anchor_end AS "anchor_end!", t.quote AS "quote!", t.suggestion_id,
                      t.author_id, t.assignee_id, a.display_name AS "assignee_name?",
                      t.resolved_at, r.display_name AS "resolved_by_name?",
                      t.created_at AS "created_at!"
               FROM comment_threads t
               LEFT JOIN users a ON a.id = t.assignee_id
               LEFT JOIN users r ON r.id = t.resolved_by
               WHERE t.project_id = $1
               ORDER BY t.created_at, t.id"#,
            project_id
        )
        .fetch_all(self.pool)
        .await?;
        let ids: Vec<Uuid> = rows.iter().map(|r| r.id).collect();
        let mut comments = self.comments_of(&ids).await?;
        Ok(rows
            .into_iter()
            .map(|r| {
                let list = comments.remove(&r.id).unwrap_or_default();
                thread_of(r, list)
            })
            .collect())
    }

    pub async fn thread(&self, project_id: Uuid, thread_id: Uuid) -> DbResult<CommentThread> {
        let row = sqlx::query_as!(
            ThreadRow,
            r#"SELECT t.id AS "id!", t.file_id AS "file_id!", t.anchor_start AS "anchor_start!",
                      t.anchor_end AS "anchor_end!", t.quote AS "quote!", t.suggestion_id,
                      t.author_id, t.assignee_id, a.display_name AS "assignee_name?",
                      t.resolved_at, r.display_name AS "resolved_by_name?",
                      t.created_at AS "created_at!"
               FROM comment_threads t
               LEFT JOIN users a ON a.id = t.assignee_id
               LEFT JOIN users r ON r.id = t.resolved_by
               WHERE t.project_id = $1 AND t.id = $2"#,
            project_id,
            thread_id
        )
        .fetch_optional(self.pool)
        .await?
        .ok_or(DbError::NotFound("comment thread"))?;
        let mut comments = self.comments_of(&[row.id]).await?;
        let list = comments.remove(&row.id).unwrap_or_default();
        Ok(thread_of(row, list))
    }

    async fn comments_of(&self, threads: &[Uuid]) -> DbResult<HashMap<Uuid, Vec<Comment>>> {
        let rows = sqlx::query!(
            r#"SELECT c.id, c.thread_id, c.author_id, u.display_name AS "author_name?",
                      c.body, c.mentions, c.created_at, c.edited_at
               FROM comments c
               LEFT JOIN users u ON u.id = c.author_id
               WHERE c.thread_id = ANY($1)
               ORDER BY c.created_at, c.id"#,
            threads
        )
        .fetch_all(self.pool)
        .await?;
        let mut out: HashMap<Uuid, Vec<Comment>> = HashMap::new();
        for r in rows {
            out.entry(r.thread_id).or_default().push(Comment {
                id: r.id,
                author_id: r.author_id,
                author_name: r.author_name,
                body: r.body,
                mentions: r.mentions,
                created_at: r.created_at,
                edited_at: r.edited_at,
            });
        }
        Ok(out)
    }

    /// Starts a thread with its first comment. Fails with `Conflict` when
    /// the project has [`MAX_THREADS`] threads, and `NotFound` when the file
    /// is not a document of the project.
    pub async fn create_thread(&self, new: NewThread<'_>) -> DbResult<Uuid> {
        let mut tx = self.pool.begin().await?;
        // Serialises thread creation per project, so the limit holds.
        sqlx::query!(
            "SELECT id FROM projects WHERE id = $1 FOR UPDATE",
            new.project_id
        )
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(DbError::NotFound("project"))?;
        let count = sqlx::query_scalar!(
            r#"SELECT count(*) AS "n!" FROM comment_threads WHERE project_id = $1"#,
            new.project_id
        )
        .fetch_one(&mut *tx)
        .await?;
        if count >= MAX_THREADS {
            return Err(DbError::Conflict(
                "this project has too many comment threads",
            ));
        }
        let doc = sqlx::query_scalar!(
            "SELECT id FROM project_entries WHERE project_id = $1 AND id = $2 AND kind = 'doc'",
            new.project_id,
            new.file_id
        )
        .fetch_optional(&mut *tx)
        .await?;
        if doc.is_none() {
            return Err(DbError::NotFound("document"));
        }
        let id = Uuid::now_v7();
        sqlx::query!(
            "INSERT INTO comment_threads
                 (id, project_id, file_id, anchor_start, anchor_end, quote, suggestion_id, author_id)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
            id,
            new.project_id,
            new.file_id,
            new.start,
            new.end,
            new.quote,
            new.suggestion_id,
            new.author_id
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query!(
            "INSERT INTO comments (id, thread_id, author_id, body, mentions)
             VALUES ($1, $2, $3, $4, $5)",
            Uuid::now_v7(),
            id,
            new.author_id,
            new.body,
            new.mentions
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(id)
    }

    /// Adds a reply. Fails with `Conflict` past [`MAX_COMMENTS`].
    pub async fn reply(
        &self,
        project_id: Uuid,
        thread_id: Uuid,
        author_id: Uuid,
        body: &str,
        mentions: &[Uuid],
    ) -> DbResult<Uuid> {
        let mut tx = self.pool.begin().await?;
        sqlx::query!(
            "SELECT id FROM comment_threads WHERE project_id = $1 AND id = $2 FOR UPDATE",
            project_id,
            thread_id
        )
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(DbError::NotFound("comment thread"))?;
        let count = sqlx::query_scalar!(
            r#"SELECT count(*) AS "n!" FROM comments WHERE thread_id = $1"#,
            thread_id
        )
        .fetch_one(&mut *tx)
        .await?;
        if count >= MAX_COMMENTS {
            return Err(DbError::Conflict("this thread has too many comments"));
        }
        let id = Uuid::now_v7();
        sqlx::query!(
            "INSERT INTO comments (id, thread_id, author_id, body, mentions)
             VALUES ($1, $2, $3, $4, $5)",
            id,
            thread_id,
            author_id,
            body,
            mentions
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query!(
            "UPDATE comment_threads SET updated_at = now() WHERE id = $1",
            thread_id
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(id)
    }

    /// The thread and author of a comment of the project.
    pub async fn comment_owner(
        &self,
        project_id: Uuid,
        comment_id: Uuid,
    ) -> DbResult<(Uuid, Option<Uuid>)> {
        let row = sqlx::query!(
            "SELECT c.thread_id, c.author_id FROM comments c
             JOIN comment_threads t ON t.id = c.thread_id
             WHERE t.project_id = $1 AND c.id = $2",
            project_id,
            comment_id
        )
        .fetch_optional(self.pool)
        .await?
        .ok_or(DbError::NotFound("comment"))?;
        Ok((row.thread_id, row.author_id))
    }

    /// Changes the text of a comment; only its author may.
    pub async fn edit(
        &self,
        project_id: Uuid,
        comment_id: Uuid,
        author_id: Uuid,
        body: &str,
        mentions: &[Uuid],
    ) -> DbResult<Uuid> {
        sqlx::query_scalar!(
            "UPDATE comments c SET body = $4, mentions = $5, edited_at = now()
             FROM comment_threads t
             WHERE t.id = c.thread_id AND t.project_id = $1 AND c.id = $2 AND c.author_id = $3
             RETURNING c.thread_id",
            project_id,
            comment_id,
            author_id,
            body,
            mentions
        )
        .fetch_optional(self.pool)
        .await?
        .ok_or(DbError::NotFound("comment"))
    }

    /// Deletes a comment (the caller checked who may), and its thread when it
    /// was the last one.
    pub async fn delete_comment(&self, project_id: Uuid, comment_id: Uuid) -> DbResult<Deleted> {
        let mut tx = self.pool.begin().await?;
        let thread_id = sqlx::query_scalar!(
            "DELETE FROM comments c USING comment_threads t
             WHERE t.id = c.thread_id AND t.project_id = $1 AND c.id = $2
             RETURNING c.thread_id",
            project_id,
            comment_id
        )
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(DbError::NotFound("comment"))?;
        let left = sqlx::query_scalar!(
            r#"SELECT count(*) AS "n!" FROM comments WHERE thread_id = $1"#,
            thread_id
        )
        .fetch_one(&mut *tx)
        .await?;
        let deleted = if left == 0 {
            sqlx::query!("DELETE FROM comment_threads WHERE id = $1", thread_id)
                .execute(&mut *tx)
                .await?;
            Deleted::Thread { thread_id }
        } else {
            Deleted::Comment { thread_id }
        };
        tx.commit().await?;
        Ok(deleted)
    }

    /// The author of a thread of the project.
    pub async fn thread_author(&self, project_id: Uuid, thread_id: Uuid) -> DbResult<Option<Uuid>> {
        sqlx::query_scalar!(
            "SELECT author_id FROM comment_threads WHERE project_id = $1 AND id = $2",
            project_id,
            thread_id
        )
        .fetch_optional(self.pool)
        .await?
        .ok_or(DbError::NotFound("comment thread"))
    }

    pub async fn delete_thread(&self, project_id: Uuid, thread_id: Uuid) -> DbResult<()> {
        let done = sqlx::query!(
            "DELETE FROM comment_threads WHERE project_id = $1 AND id = $2",
            project_id,
            thread_id
        )
        .execute(self.pool)
        .await?;
        if done.rows_affected() == 0 {
            return Err(DbError::NotFound("comment thread"));
        }
        Ok(())
    }

    /// Resolves (`by` is set) or reopens (`by` is `None`) a thread.
    pub async fn set_resolved(
        &self,
        project_id: Uuid,
        thread_id: Uuid,
        by: Option<Uuid>,
    ) -> DbResult<()> {
        let done = sqlx::query!(
            "UPDATE comment_threads
             SET resolved_at = CASE WHEN $3::uuid IS NULL THEN NULL ELSE now() END,
                 resolved_by = $3, updated_at = now()
             WHERE project_id = $1 AND id = $2",
            project_id,
            thread_id,
            by
        )
        .execute(self.pool)
        .await?;
        if done.rows_affected() == 0 {
            return Err(DbError::NotFound("comment thread"));
        }
        Ok(())
    }

    /// Assigns the thread to a member of the project, or to nobody.
    pub async fn set_assignee(
        &self,
        project_id: Uuid,
        thread_id: Uuid,
        assignee: Option<Uuid>,
    ) -> DbResult<()> {
        let done = sqlx::query!(
            "UPDATE comment_threads SET assignee_id = $3, updated_at = now()
             WHERE project_id = $1 AND id = $2",
            project_id,
            thread_id,
            assignee
        )
        .execute(self.pool)
        .await?;
        if done.rows_affected() == 0 {
            return Err(DbError::NotFound("comment thread"));
        }
        Ok(())
    }

    /// Announces a change to the project's live editors.
    pub async fn notify(&self, project_id: Uuid, event: &Value) -> DbResult<()> {
        let payload = serde_json::json!({ "project_id": project_id, "event": event }).to_string();
        sqlx::query!("SELECT pg_notify($1, $2)", PROJECT_EVENTS_CHANNEL, payload)
            .execute(self.pool)
            .await?;
        Ok(())
    }
}

fn thread_of(r: ThreadRow, comments: Vec<Comment>) -> CommentThread {
    CommentThread {
        id: r.id,
        file_id: r.file_id,
        start: r.anchor_start,
        end: r.anchor_end,
        quote: r.quote,
        suggestion_id: r.suggestion_id,
        author_id: r.author_id,
        assignee_id: r.assignee_id,
        assignee_name: r.assignee_name,
        resolved_at: r.resolved_at,
        resolved_by_name: r.resolved_by_name,
        created_at: r.created_at,
        comments,
    }
}
