use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use texink_contracts::new_id;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{DbError, DbResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(type_name = "token_scope", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum TokenScope {
    Read,
    Write,
}

#[derive(Debug, Clone)]
pub struct AccessToken {
    pub id: Uuid,
    pub user_id: Uuid,
    pub name: String,
    pub scope: TokenScope,
    pub prefix: String,
    pub expires_at: Option<OffsetDateTime>,
    pub last_used_at: Option<OffsetDateTime>,
    pub revoked_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
}

impl AccessToken {
    pub fn is_usable(&self, now: OffsetDateTime) -> bool {
        self.revoked_at.is_none() && self.expires_at.is_none_or(|at| at > now)
    }
}

pub struct NewAccessToken<'a> {
    pub user_id: Uuid,
    pub name: &'a str,
    pub scope: TokenScope,
    pub prefix: &'a str,
    pub token_hash: &'a [u8],
    pub expires_at: Option<OffsetDateTime>,
}

pub struct Tokens<'a> {
    pub(crate) pool: &'a PgPool,
}

impl Tokens<'_> {
    pub async fn create(&self, new: NewAccessToken<'_>) -> DbResult<AccessToken> {
        Ok(sqlx::query_as!(
            AccessToken,
            r#"INSERT INTO personal_access_tokens
                 (id, user_id, name, scope, prefix, token_hash, expires_at)
               VALUES ($1, $2, $3, $4, $5, $6, $7)
               RETURNING id, user_id, name, scope AS "scope: TokenScope", prefix,
                         expires_at, last_used_at, revoked_at, created_at"#,
            new_id(),
            new.user_id,
            new.name,
            new.scope as TokenScope,
            new.prefix,
            new.token_hash,
            new.expires_at,
        )
        .fetch_one(self.pool)
        .await?)
    }

    /// Finds a token by hash and records its use.
    pub async fn use_by_hash(&self, token_hash: &[u8]) -> DbResult<Option<AccessToken>> {
        Ok(sqlx::query_as!(
            AccessToken,
            r#"UPDATE personal_access_tokens SET last_used_at = now()
               WHERE token_hash = $1
               RETURNING id, user_id, name, scope AS "scope: TokenScope", prefix,
                         expires_at, last_used_at, revoked_at, created_at"#,
            token_hash,
        )
        .fetch_optional(self.pool)
        .await?)
    }

    /// Tokens of a user that are not revoked, newest first.
    pub async fn list_active(&self, user_id: Uuid) -> DbResult<Vec<AccessToken>> {
        Ok(sqlx::query_as!(
            AccessToken,
            r#"SELECT id, user_id, name, scope AS "scope: TokenScope", prefix,
                      expires_at, last_used_at, revoked_at, created_at
               FROM personal_access_tokens
               WHERE user_id = $1 AND revoked_at IS NULL
               ORDER BY created_at DESC"#,
            user_id,
        )
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn revoke(&self, user_id: Uuid, id: Uuid) -> DbResult<()> {
        let result = sqlx::query!(
            r#"UPDATE personal_access_tokens SET revoked_at = now()
               WHERE id = $1 AND user_id = $2 AND revoked_at IS NULL"#,
            id,
            user_id,
        )
        .execute(self.pool)
        .await?;
        if result.rows_affected() == 0 {
            return Err(DbError::NotFound("token"));
        }
        Ok(())
    }
}
