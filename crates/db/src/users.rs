use sqlx::PgPool;
use texink_contracts::new_id;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{DbError, DbResult};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    pub id: Uuid,
    pub subject: String,
    pub email: String,
    pub email_verified: bool,
    pub display_name: String,
    pub avatar_url: Option<String>,
    pub banned_at: Option<OffsetDateTime>,
    pub ban_reason: Option<String>,
    pub created_at: OffsetDateTime,
}

impl User {
    pub fn is_banned(&self) -> bool {
        self.banned_at.is_some()
    }
}

/// Identity claims taken from a validated access token.
#[derive(Debug, Clone)]
pub struct IdentityClaims {
    pub subject: String,
    pub email: String,
    pub email_verified: bool,
    pub display_name: String,
    pub avatar_url: Option<String>,
}

pub struct Users<'a> {
    pub(crate) pool: &'a PgPool,
}

impl Users<'_> {
    pub async fn by_id(&self, id: Uuid) -> DbResult<User> {
        sqlx::query_as!(
            User,
            r#"SELECT id, subject, email, email_verified, display_name, avatar_url,
                      banned_at, ban_reason, created_at
               FROM users WHERE id = $1 AND deleted_at IS NULL"#,
            id
        )
        .fetch_optional(self.pool)
        .await?
        .ok_or(DbError::NotFound("user"))
    }

    pub async fn by_subject(&self, subject: &str) -> DbResult<Option<User>> {
        Ok(sqlx::query_as!(
            User,
            r#"SELECT id, subject, email, email_verified, display_name, avatar_url,
                      banned_at, ban_reason, created_at
               FROM users WHERE subject = $1 AND deleted_at IS NULL"#,
            subject
        )
        .fetch_optional(self.pool)
        .await?)
    }

    /// Returns the user for these claims, creating the user row and their
    /// personal workspace on the first request, and refreshing profile
    /// fields from the identity provider on later ones.
    pub async fn upsert_from_claims(&self, claims: &IdentityClaims) -> DbResult<User> {
        let mut tx = self.pool.begin().await?;
        let user = sqlx::query_as!(
            User,
            r#"INSERT INTO users (id, subject, email, email_verified, display_name, avatar_url)
               VALUES ($1, $2, $3, $4, $5, $6)
               ON CONFLICT (subject) DO UPDATE
                 SET email = EXCLUDED.email,
                     email_verified = EXCLUDED.email_verified,
                     display_name = EXCLUDED.display_name,
                     avatar_url = COALESCE(EXCLUDED.avatar_url, users.avatar_url),
                     updated_at = now()
               RETURNING id, subject, email, email_verified, display_name, avatar_url,
                         banned_at, ban_reason, created_at"#,
            new_id(),
            claims.subject,
            claims.email,
            claims.email_verified,
            claims.display_name,
            claims.avatar_url,
        )
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query!(
            r#"INSERT INTO workspaces (id, kind, name, owner_id)
               VALUES ($1, 'personal', 'Personal', $2)
               ON CONFLICT (owner_id) WHERE kind = 'personal' DO NOTHING"#,
            new_id(),
            user.id,
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(user)
    }

    pub async fn set_ban(&self, id: Uuid, reason: Option<&str>) -> DbResult<()> {
        let result = sqlx::query!(
            r#"UPDATE users
               SET banned_at = CASE WHEN $2::text IS NULL THEN NULL ELSE now() END,
                   ban_reason = $2, updated_at = now()
               WHERE id = $1"#,
            id,
            reason,
        )
        .execute(self.pool)
        .await?;
        if result.rows_affected() == 0 {
            return Err(DbError::NotFound("user"));
        }
        Ok(())
    }

    pub async fn personal_workspace(&self, id: Uuid) -> DbResult<Uuid> {
        sqlx::query_scalar!(
            "SELECT id FROM workspaces WHERE owner_id = $1 AND kind = 'personal'",
            id
        )
        .fetch_optional(self.pool)
        .await?
        .ok_or(DbError::NotFound("workspace"))
    }
}
