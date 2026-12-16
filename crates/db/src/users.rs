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
    /// When the access token was issued (`iat`), if it says.
    pub issued_at: Option<OffsetDateTime>,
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

    /// Users with this email address (case-insensitive), newest first.
    pub async fn by_email(&self, email: &str) -> DbResult<Vec<User>> {
        Ok(sqlx::query_as!(
            User,
            r#"SELECT id, subject, email, email_verified, display_name, avatar_url,
                      banned_at, ban_reason, created_at
               FROM users WHERE lower(email) = lower($1) AND deleted_at IS NULL
               ORDER BY created_at DESC"#,
            email
        )
        .fetch_all(self.pool)
        .await?)
    }

    /// Returns the user for these claims, creating the user row and their
    /// personal workspace on the first request, and refreshing profile
    /// fields from the identity provider on later ones.
    pub async fn upsert_from_claims(&self, claims: &IdentityClaims) -> DbResult<User> {
        let mut tx = self.pool.begin().await?;
        let user = sqlx::query_as!(
            User,
            r#"INSERT INTO users (id, subject, email, email_verified, display_name, avatar_url,
                                  last_seen_at)
               VALUES ($1, $2, $3, $4, $5, $6, now())
               ON CONFLICT (subject) DO UPDATE
                 -- A token without a profile (no email) keeps the stored one.
                 SET email = CASE WHEN EXCLUDED.email = '' THEN users.email ELSE EXCLUDED.email END,
                     email_verified = CASE WHEN EXCLUDED.email = '' THEN users.email_verified
                                           ELSE EXCLUDED.email_verified END,
                     display_name = CASE WHEN EXCLUDED.email = '' THEN users.display_name
                                         ELSE EXCLUDED.display_name END,
                     avatar_url = COALESCE(EXCLUDED.avatar_url, users.avatar_url),
                     updated_at = now(),
                     last_seen_at = now()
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
        // Counts the user as active today (admin statistics).
        sqlx::query!(
            "INSERT INTO user_activity_days (user_id, day) VALUES ($1, (now() AT TIME ZONE 'UTC')::date)
             ON CONFLICT DO NOTHING",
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

    /// When an account with this identity subject was deleted, if one was.
    pub async fn deleted_at(&self, subject: &str) -> DbResult<Option<OffsetDateTime>> {
        Ok(sqlx::query_scalar!(
            r#"SELECT deleted_at FROM account_tombstones
               WHERE subject_sha256 = sha256(convert_to($1, 'UTF8'))"#,
            subject
        )
        .fetch_optional(self.pool)
        .await?)
    }

    /// Deletes an account for good: every project it owns or that sits in
    /// its personal workspace, its memberships, tokens and preferences, then
    /// the user row. Returns the ids of the deleted projects. Open sockets
    /// are closed by the access triggers on the deleted rows.
    pub async fn delete_account(&self, id: Uuid) -> DbResult<Vec<Uuid>> {
        let mut tx = self.pool.begin().await?;
        let subject = sqlx::query_scalar!(
            "SELECT subject FROM users WHERE id = $1 AND deleted_at IS NULL FOR UPDATE",
            id
        )
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(DbError::NotFound("user"))?;
        let projects = sqlx::query_scalar!(
            r#"DELETE FROM projects
               WHERE owner_id = $1
                  OR workspace_id IN (SELECT id FROM workspaces WHERE owner_id = $1)
               RETURNING id"#,
            id
        )
        .fetch_all(&mut *tx)
        .await?;
        sqlx::query!(
            r#"INSERT INTO account_tombstones (subject_sha256)
               VALUES (sha256(convert_to($1, 'UTF8')))
               ON CONFLICT (subject_sha256) DO UPDATE SET deleted_at = now()"#,
            subject
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query!("DELETE FROM users WHERE id = $1", id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(projects)
    }

    /// Forgets tombstones older than any access token can be.
    pub async fn purge_tombstones(&self, older_than_days: i32) -> DbResult<u64> {
        Ok(sqlx::query!(
            r#"DELETE FROM account_tombstones
               WHERE deleted_at < now() - make_interval(days => $1)"#,
            older_than_days
        )
        .execute(self.pool)
        .await?
        .rows_affected())
    }
}
