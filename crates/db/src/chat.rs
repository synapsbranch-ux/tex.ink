//! Project chat: one conversation per project, with mentions and read
//! markers. Changes are announced on
//! [`PROJECT_EVENTS_CHANNEL`](crate::comments::PROJECT_EVENTS_CHANNEL).

use serde::Serialize;
use sqlx::PgPool;
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{DbError, DbResult};

/// Messages kept per project.
pub const MAX_MESSAGES: i64 = 100_000;
/// Unread counts stop at this number (shown as "99+").
pub const UNREAD_CAP: i64 = 100;

/// A project chat message (`ProjectChatMessage` in the API; the assistant
/// has its own `ChatMessage`).
#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = ProjectChatMessage)]
pub struct ChatMessage {
    pub id: Uuid,
    /// Position in the conversation; read markers use it.
    pub seq: i64,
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

/// Where one member stands in a project's chat.
#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
pub struct ChatUnread {
    /// Messages from others after `last_read_seq`, at most 100.
    pub unread: i64,
    /// Of those, the ones that mention the member.
    pub mentions: i64,
    pub last_read_seq: i64,
}

pub struct Chat<'a> {
    pub(crate) pool: &'a PgPool,
}

/// Which page of messages to read.
#[derive(Debug, Clone, Copy, Default)]
pub struct Page {
    /// Messages older than this position (scrolling back).
    pub before: Option<i64>,
    /// Messages newer than this position (catching up).
    pub after: Option<i64>,
    pub limit: i64,
}

impl Chat<'_> {
    /// Up to `limit` messages, oldest first: the newest ones, the ones just
    /// before `before`, or the ones just after `after`.
    pub async fn page(&self, project_id: Uuid, page: Page) -> DbResult<Vec<ChatMessage>> {
        let limit = page.limit.clamp(1, 200);
        let rows = if let Some(after) = page.after {
            sqlx::query_as!(
                ChatMessage,
                r#"SELECT m.id, m.seq, m.author_id, u.display_name AS "author_name?",
                          m.body, m.mentions, m.created_at, m.edited_at
                   FROM chat_messages m LEFT JOIN users u ON u.id = m.author_id
                   WHERE m.project_id = $1 AND m.seq > $2
                   ORDER BY m.seq LIMIT $3"#,
                project_id,
                after,
                limit
            )
            .fetch_all(self.pool)
            .await?
        } else {
            let mut rows = sqlx::query_as!(
                ChatMessage,
                r#"SELECT m.id, m.seq, m.author_id, u.display_name AS "author_name?",
                          m.body, m.mentions, m.created_at, m.edited_at
                   FROM chat_messages m LEFT JOIN users u ON u.id = m.author_id
                   WHERE m.project_id = $1 AND m.seq < $2
                   ORDER BY m.seq DESC LIMIT $3"#,
                project_id,
                page.before.unwrap_or(i64::MAX),
                limit
            )
            .fetch_all(self.pool)
            .await?;
            rows.reverse();
            rows
        };
        Ok(rows)
    }

    pub async fn message(&self, project_id: Uuid, id: Uuid) -> DbResult<ChatMessage> {
        sqlx::query_as!(
            ChatMessage,
            r#"SELECT m.id AS "id!", m.seq AS "seq!", m.author_id,
                      u.display_name AS "author_name?", m.body AS "body!",
                      m.mentions AS "mentions!", m.created_at AS "created_at!", m.edited_at
               FROM chat_messages m LEFT JOIN users u ON u.id = m.author_id
               WHERE m.project_id = $1 AND m.id = $2"#,
            project_id,
            id
        )
        .fetch_optional(self.pool)
        .await?
        .ok_or(DbError::NotFound("chat message"))
    }

    /// Adds a message; the author has read everything up to it.
    pub async fn post(
        &self,
        project_id: Uuid,
        author_id: Uuid,
        body: &str,
        mentions: &[Uuid],
    ) -> DbResult<ChatMessage> {
        let mut tx = self.pool.begin().await?;
        // One writer at a time per project keeps the cap exact.
        sqlx::query!(
            "SELECT pg_advisory_xact_lock(hashtextextended($1::text, 7))",
            project_id.to_string()
        )
        .execute(&mut *tx)
        .await?;
        let count = sqlx::query_scalar!(
            r#"SELECT count(*) AS "n!" FROM chat_messages WHERE project_id = $1"#,
            project_id
        )
        .fetch_one(&mut *tx)
        .await?;
        if count >= MAX_MESSAGES {
            return Err(DbError::Conflict("this chat is full"));
        }
        let id = Uuid::now_v7();
        let seq = sqlx::query_scalar!(
            "INSERT INTO chat_messages (id, project_id, author_id, body, mentions)
             VALUES ($1, $2, $3, $4, $5) RETURNING seq",
            id,
            project_id,
            author_id,
            body,
            mentions
        )
        .fetch_one(&mut *tx)
        .await?;
        mark(&mut tx, project_id, author_id, seq).await?;
        tx.commit().await?;
        self.message(project_id, id).await
    }

    /// Changes the text of one's own message.
    pub async fn edit(
        &self,
        project_id: Uuid,
        id: Uuid,
        author_id: Uuid,
        body: &str,
        mentions: &[Uuid],
    ) -> DbResult<ChatMessage> {
        let changed = sqlx::query!(
            "UPDATE chat_messages SET body = $4, mentions = $5, edited_at = now()
             WHERE project_id = $1 AND id = $2 AND author_id = $3",
            project_id,
            id,
            author_id,
            body,
            mentions
        )
        .execute(self.pool)
        .await?
        .rows_affected();
        if changed == 0 {
            return Err(DbError::NotFound("chat message"));
        }
        self.message(project_id, id).await
    }

    pub async fn delete(&self, project_id: Uuid, id: Uuid) -> DbResult<()> {
        let gone = sqlx::query!(
            "DELETE FROM chat_messages WHERE project_id = $1 AND id = $2",
            project_id,
            id
        )
        .execute(self.pool)
        .await?
        .rows_affected();
        if gone == 0 {
            return Err(DbError::NotFound("chat message"));
        }
        Ok(())
    }

    /// Moves the member's read marker forward to `seq` (never back, never
    /// past the newest message).
    pub async fn mark_read(&self, project_id: Uuid, user_id: Uuid, seq: i64) -> DbResult<()> {
        let mut tx = self.pool.begin().await?;
        let newest = sqlx::query_scalar!(
            r#"SELECT coalesce(max(seq), 0) AS "n!" FROM chat_messages WHERE project_id = $1"#,
            project_id
        )
        .fetch_one(&mut *tx)
        .await?;
        mark(&mut tx, project_id, user_id, seq.min(newest)).await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn unread(&self, project_id: Uuid, user_id: Uuid) -> DbResult<ChatUnread> {
        let r = sqlx::query!(
            r#"WITH r AS (
                   SELECT coalesce((SELECT last_seq FROM chat_reads
                                    WHERE project_id = $1 AND user_id = $2), 0) AS last_seq
               ), n AS (
                   SELECT m.mentions FROM chat_messages m, r
                   WHERE m.project_id = $1 AND m.seq > r.last_seq
                     AND m.author_id IS DISTINCT FROM $2
                   ORDER BY m.seq LIMIT $3
               )
               SELECT (SELECT last_seq FROM r) AS "last_seq!",
                      (SELECT count(*) FROM n) AS "unread!",
                      (SELECT count(*) FROM n WHERE $2 = ANY (n.mentions)) AS "mentions!""#,
            project_id,
            user_id,
            UNREAD_CAP
        )
        .fetch_one(self.pool)
        .await?;
        Ok(ChatUnread {
            unread: r.unread,
            mentions: r.mentions,
            last_read_seq: r.last_seq,
        })
    }
}

async fn mark(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    project_id: Uuid,
    user_id: Uuid,
    seq: i64,
) -> DbResult<()> {
    sqlx::query!(
        "INSERT INTO chat_reads (project_id, user_id, last_seq) VALUES ($1, $2, $3)
         ON CONFLICT (project_id, user_id)
         DO UPDATE SET last_seq = greatest(chat_reads.last_seq, excluded.last_seq),
                       updated_at = now()",
        project_id,
        user_id,
        seq
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}
