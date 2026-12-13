//! Zotero (I5): keys, linked projects, their sync schedule and the
//! citation keys handed out. Keys are stored as the server encrypted them.

use std::collections::HashMap;

use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::DbResult;

#[derive(Debug, Clone)]
pub struct Account {
    pub user_id: Uuid,
    pub zotero_user_id: i64,
    pub username: String,
    pub api_key: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct Link {
    pub project_id: Uuid,
    pub linked_by: Option<Uuid>,
    pub library_kind: String,
    pub library_id: i64,
    pub library_name: String,
    pub collection_key: Option<String>,
    pub collection_name: Option<String>,
    pub path: String,
    pub library_version: Option<i64>,
    pub item_count: i32,
    pub synced_at: Option<OffsetDateTime>,
    pub next_sync_at: OffsetDateTime,
    pub failures: i32,
    pub last_error: Option<String>,
    pub state: String,
}

pub struct NewLink<'a> {
    pub project_id: Uuid,
    pub linked_by: Uuid,
    pub library_kind: &'a str,
    pub library_id: i64,
    pub library_name: &'a str,
    pub collection_key: Option<&'a str>,
    pub collection_name: Option<&'a str>,
    pub path: &'a str,
}

pub struct ZoteroRepo<'a> {
    pub(crate) pool: &'a PgPool,
}

impl ZoteroRepo<'_> {
    pub async fn account(&self, user_id: Uuid) -> DbResult<Option<Account>> {
        Ok(sqlx::query_as!(
            Account,
            "SELECT user_id, zotero_user_id, username, api_key FROM zotero_accounts
             WHERE user_id = $1",
            user_id
        )
        .fetch_optional(self.pool)
        .await?)
    }

    pub async fn save_account(
        &self,
        user_id: Uuid,
        zotero_user_id: i64,
        username: &str,
        api_key: &[u8],
    ) -> DbResult<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query!(
            "INSERT INTO zotero_accounts (user_id, zotero_user_id, username, api_key)
             VALUES ($1, $2, $3, $4)
             ON CONFLICT (user_id) DO UPDATE SET zotero_user_id = $2, username = $3,
                 api_key = $4, updated_at = now()",
            user_id,
            zotero_user_id,
            username,
            api_key
        )
        .execute(&mut *tx)
        .await?;
        // Links this person made work again with the new key.
        sqlx::query!(
            "UPDATE zotero_links SET state = 'ok', failures = 0, last_error = NULL,
                 next_sync_at = now()
             WHERE linked_by = $1 AND state = 'unavailable'",
            user_id
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Removes the key; projects read with it stop syncing until relinked.
    pub async fn delete_account(&self, user_id: Uuid) -> DbResult<Option<Vec<u8>>> {
        let mut tx = self.pool.begin().await?;
        let key = sqlx::query_scalar!(
            "DELETE FROM zotero_accounts WHERE user_id = $1 RETURNING api_key",
            user_id
        )
        .fetch_optional(&mut *tx)
        .await?;
        sqlx::query!(
            "UPDATE zotero_links SET state = 'unavailable',
                 last_error = 'The Zotero account that fed this project was disconnected.'
             WHERE linked_by = $1",
            user_id
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(key)
    }

    pub async fn create_state(
        &self,
        token_hash: &str,
        user_id: Uuid,
        token_secret: &[u8],
        return_to: &str,
        ttl_secs: i64,
    ) -> DbResult<()> {
        sqlx::query!(
            "INSERT INTO zotero_oauth_states (token_hash, user_id, token_secret, return_to, expires_at)
             VALUES ($1, $2, $3, $4, now() + make_interval(secs => $5))",
            token_hash,
            user_id,
            token_secret,
            return_to,
            ttl_secs as f64
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Uses a pending exchange once: its user, encrypted secret and return path.
    pub async fn take_state(&self, token_hash: &str) -> DbResult<Option<(Uuid, Vec<u8>, String)>> {
        let row = sqlx::query!(
            "DELETE FROM zotero_oauth_states WHERE token_hash = $1
             RETURNING user_id, token_secret, return_to, expires_at > now() AS \"live!\"",
            token_hash
        )
        .fetch_optional(self.pool)
        .await?;
        Ok(row
            .filter(|r| r.live)
            .map(|r| (r.user_id, r.token_secret, r.return_to)))
    }

    pub async fn purge_states(&self) -> DbResult<u64> {
        Ok(
            sqlx::query!("DELETE FROM zotero_oauth_states WHERE expires_at < now()")
                .execute(self.pool)
                .await?
                .rows_affected(),
        )
    }

    pub async fn link(&self, project_id: Uuid) -> DbResult<Option<Link>> {
        Ok(sqlx::query_as!(
            Link,
            "SELECT project_id, linked_by, library_kind, library_id, library_name,
                    collection_key, collection_name, path, library_version, item_count,
                    synced_at, next_sync_at, failures, last_error, state
             FROM zotero_links WHERE project_id = $1",
            project_id
        )
        .fetch_optional(self.pool)
        .await?)
    }

    /// Links a project (replacing an earlier link). Citation keys stay.
    pub async fn create_link(&self, new: NewLink<'_>) -> DbResult<Link> {
        Ok(sqlx::query_as!(
            Link,
            "INSERT INTO zotero_links (project_id, linked_by, library_kind, library_id,
                 library_name, collection_key, collection_name, path)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
             ON CONFLICT (project_id) DO UPDATE SET linked_by = $2, library_kind = $3,
                 library_id = $4, library_name = $5, collection_key = $6,
                 collection_name = $7, path = $8, library_version = NULL, item_count = 0,
                 synced_at = NULL, next_sync_at = now(), failures = 0, last_error = NULL,
                 state = 'ok', sync_lease = NULL
             RETURNING project_id, linked_by, library_kind, library_id, library_name,
                 collection_key, collection_name, path, library_version, item_count,
                 synced_at, next_sync_at, failures, last_error, state",
            new.project_id,
            new.linked_by,
            new.library_kind,
            new.library_id,
            new.library_name,
            new.collection_key,
            new.collection_name,
            new.path
        )
        .fetch_one(self.pool)
        .await?)
    }

    pub async fn delete_link(&self, project_id: Uuid) -> DbResult<bool> {
        Ok(
            sqlx::query!("DELETE FROM zotero_links WHERE project_id = $1", project_id)
                .execute(self.pool)
                .await?
                .rows_affected()
                > 0,
        )
    }

    /// Holds the link for a sync; false when another sync holds it.
    pub async fn take_lease(&self, project_id: Uuid, secs: i64) -> DbResult<bool> {
        Ok(sqlx::query!(
            "UPDATE zotero_links SET sync_lease = now() + make_interval(secs => $2)
             WHERE project_id = $1 AND (sync_lease IS NULL OR sync_lease < now())",
            project_id,
            secs as f64
        )
        .execute(self.pool)
        .await?
        .rows_affected()
            > 0)
    }

    pub async fn release_lease(&self, project_id: Uuid) -> DbResult<()> {
        sqlx::query!(
            "UPDATE zotero_links SET sync_lease = NULL WHERE project_id = $1",
            project_id
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Projects whose scheduled refresh is due.
    pub async fn due(&self, limit: i64) -> DbResult<Vec<Uuid>> {
        Ok(sqlx::query_scalar!(
            "SELECT project_id FROM zotero_links
             WHERE state = 'ok' AND next_sync_at <= now()
               AND (sync_lease IS NULL OR sync_lease < now())
             ORDER BY next_sync_at LIMIT $1",
            limit
        )
        .fetch_all(self.pool)
        .await?)
    }

    /// A sync went through (`version` None: nothing changed).
    pub async fn synced(
        &self,
        project_id: Uuid,
        version: Option<i64>,
        item_count: Option<i32>,
        next_secs: i64,
    ) -> DbResult<()> {
        sqlx::query!(
            "UPDATE zotero_links SET library_version = COALESCE($2, library_version),
                 item_count = COALESCE($3, item_count), synced_at = now(),
                 next_sync_at = now() + make_interval(secs => $4), failures = 0,
                 last_error = NULL
             WHERE project_id = $1",
            project_id,
            version,
            item_count,
            next_secs as f64
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// A sync failed: try again after `retry_secs`, or stop until relinked
    /// when the key no longer works.
    pub async fn failed(
        &self,
        project_id: Uuid,
        error: &str,
        retry_secs: i64,
        unavailable: bool,
    ) -> DbResult<()> {
        sqlx::query!(
            "UPDATE zotero_links SET failures = failures + 1, last_error = $2,
                 next_sync_at = now() + make_interval(secs => $3),
                 state = CASE WHEN $4 THEN 'unavailable' ELSE state END
             WHERE project_id = $1",
            project_id,
            error,
            retry_secs as f64,
            unavailable
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Citation keys handed out in a project, by item key.
    pub async fn citekeys(&self, project_id: Uuid) -> DbResult<HashMap<String, (String, bool)>> {
        let rows = sqlx::query!(
            "SELECT item_key, citekey, cited FROM zotero_citekeys WHERE project_id = $1",
            project_id
        )
        .fetch_all(self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| (r.item_key, (r.citekey, r.cited)))
            .collect())
    }

    /// Records new keys (item key, citation key). Existing items keep theirs.
    pub async fn add_citekeys(&self, project_id: Uuid, keys: &[(String, String)]) -> DbResult<()> {
        if keys.is_empty() {
            return Ok(());
        }
        let items: Vec<String> = keys.iter().map(|(i, _)| i.clone()).collect();
        let cites: Vec<String> = keys.iter().map(|(_, c)| c.clone()).collect();
        sqlx::query!(
            "INSERT INTO zotero_citekeys (project_id, item_key, citekey)
             SELECT $1, * FROM UNNEST($2::text[], $3::text[])
             ON CONFLICT DO NOTHING",
            project_id,
            &items,
            &cites
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Marks items as cited from the search, so they stay in the file.
    pub async fn mark_cited(&self, project_id: Uuid, item_keys: &[String]) -> DbResult<()> {
        sqlx::query!(
            "UPDATE zotero_citekeys SET cited = true
             WHERE project_id = $1 AND item_key = ANY($2)",
            project_id,
            item_keys
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }
}
