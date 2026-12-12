//! GitHub sync (I4): authorizations, linked projects, the base tree of the
//! last sync, pushed commits and processed webhook deliveries. Tokens are
//! stored as the server encrypted them; this module never sees them in
//! clear.

use std::collections::HashMap;

use serde::Serialize;
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::DbResult;

#[derive(Debug, Clone)]
pub struct Account {
    pub user_id: Uuid,
    pub github_id: i64,
    pub login: String,
    pub name: Option<String>,
    pub access_token: Vec<u8>,
    pub access_expires_at: Option<OffsetDateTime>,
    pub refresh_token: Option<Vec<u8>>,
    pub refresh_expires_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
}

pub struct NewAccount<'a> {
    pub user_id: Uuid,
    pub github_id: i64,
    pub login: &'a str,
    pub name: Option<&'a str>,
    pub access_token: &'a [u8],
    pub access_expires_at: Option<OffsetDateTime>,
    pub refresh_token: Option<&'a [u8]>,
    pub refresh_expires_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, sqlx::Type, utoipa::ToSchema)]
#[sqlx(type_name = "github_link_state", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum LinkState {
    Ok,
    /// The App lost access to the repository.
    Unavailable,
}

#[derive(Debug, Clone)]
pub struct Link {
    pub project_id: Uuid,
    pub installation_id: i64,
    pub repo_id: i64,
    pub owner: String,
    pub repo: String,
    pub branch: String,
    pub base_commit: Option<String>,
    pub behind: bool,
    pub remote_head: Option<String>,
    pub state: LinkState,
    pub linked_by: Option<Uuid>,
    pub synced_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
}

pub struct NewLink<'a> {
    pub project_id: Uuid,
    pub installation_id: i64,
    pub repo_id: i64,
    pub owner: &'a str,
    pub repo: &'a str,
    pub branch: &'a str,
    pub linked_by: Uuid,
}

/// A path of the base tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BaseFile {
    pub git_sha: String,
    pub mode: String,
}

pub struct GitHubRepo<'a> {
    pub(crate) pool: &'a PgPool,
}

impl GitHubRepo<'_> {
    pub async fn account(&self, user_id: Uuid) -> DbResult<Option<Account>> {
        Ok(sqlx::query_as!(
            Account,
            "SELECT user_id, github_id, login, name, access_token, access_expires_at,
                    refresh_token, refresh_expires_at, created_at
             FROM github_accounts WHERE user_id = $1",
            user_id
        )
        .fetch_optional(self.pool)
        .await?)
    }

    pub async fn save_account(&self, new: NewAccount<'_>) -> DbResult<()> {
        sqlx::query!(
            "INSERT INTO github_accounts (user_id, github_id, login, name, access_token,
                 access_expires_at, refresh_token, refresh_expires_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
             ON CONFLICT (user_id) DO UPDATE SET
                 github_id = EXCLUDED.github_id, login = EXCLUDED.login, name = EXCLUDED.name,
                 access_token = EXCLUDED.access_token,
                 access_expires_at = EXCLUDED.access_expires_at,
                 refresh_token = EXCLUDED.refresh_token,
                 refresh_expires_at = EXCLUDED.refresh_expires_at,
                 updated_at = now()",
            new.user_id,
            new.github_id,
            new.login,
            new.name,
            new.access_token,
            new.access_expires_at,
            new.refresh_token,
            new.refresh_expires_at
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    pub async fn delete_account(&self, user_id: Uuid) -> DbResult<bool> {
        let done = sqlx::query!("DELETE FROM github_accounts WHERE user_id = $1", user_id)
            .execute(self.pool)
            .await?;
        Ok(done.rows_affected() > 0)
    }

    /// Forgets the authorizations of a GitHub user (they revoked the App).
    pub async fn delete_accounts_of(&self, github_id: i64) -> DbResult<u64> {
        let done = sqlx::query!(
            "DELETE FROM github_accounts WHERE github_id = $1",
            github_id
        )
        .execute(self.pool)
        .await?;
        Ok(done.rows_affected())
    }

    pub async fn create_state(
        &self,
        state_hash: &str,
        user_id: Uuid,
        return_to: &str,
        ttl_secs: i64,
    ) -> DbResult<()> {
        sqlx::query!(
            "INSERT INTO github_oauth_states (state_hash, user_id, return_to, expires_at)
             VALUES ($1, $2, $3, now() + make_interval(secs => $4))",
            state_hash,
            user_id,
            return_to,
            ttl_secs as f64
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Uses a state once: returns its user and return path when it exists
    /// and has not expired.
    pub async fn take_state(&self, state_hash: &str) -> DbResult<Option<(Uuid, String)>> {
        let row = sqlx::query!(
            "DELETE FROM github_oauth_states WHERE state_hash = $1
             RETURNING user_id, return_to, expires_at > now() AS \"live!\"",
            state_hash
        )
        .fetch_optional(self.pool)
        .await?;
        Ok(row.filter(|r| r.live).map(|r| (r.user_id, r.return_to)))
    }

    pub async fn link(&self, project_id: Uuid) -> DbResult<Option<Link>> {
        Ok(sqlx::query_as!(
            Link,
            r#"SELECT project_id, installation_id, repo_id, owner, repo, branch, base_commit,
                      behind, remote_head, state AS "state: LinkState", linked_by, synced_at,
                      created_at
               FROM github_links WHERE project_id = $1"#,
            project_id
        )
        .fetch_optional(self.pool)
        .await?)
    }

    /// Links a project, replacing an earlier link and its base.
    pub async fn create_link(&self, new: NewLink<'_>) -> DbResult<Link> {
        let mut tx = self.pool.begin().await?;
        sqlx::query!(
            "DELETE FROM github_links WHERE project_id = $1",
            new.project_id
        )
        .execute(&mut *tx)
        .await?;
        let link = sqlx::query_as!(
            Link,
            r#"INSERT INTO github_links (project_id, installation_id, repo_id, owner, repo,
                   branch, linked_by)
               VALUES ($1, $2, $3, $4, $5, $6, $7)
               RETURNING project_id, installation_id, repo_id, owner, repo, branch,
                   base_commit, behind, remote_head, state AS "state: LinkState", linked_by,
                   synced_at, created_at"#,
            new.project_id,
            new.installation_id,
            new.repo_id,
            new.owner,
            new.repo,
            new.branch,
            new.linked_by
        )
        .fetch_one(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(link)
    }

    pub async fn delete_link(&self, project_id: Uuid) -> DbResult<bool> {
        let done = sqlx::query!("DELETE FROM github_links WHERE project_id = $1", project_id)
            .execute(self.pool)
            .await?;
        Ok(done.rows_affected() > 0)
    }

    pub async fn base(&self, project_id: Uuid) -> DbResult<HashMap<String, BaseFile>> {
        let rows = sqlx::query!(
            "SELECT path, git_sha, mode FROM github_base_files WHERE project_id = $1",
            project_id
        )
        .fetch_all(self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| {
                (
                    r.path,
                    BaseFile {
                        git_sha: r.git_sha,
                        mode: r.mode,
                    },
                )
            })
            .collect())
    }

    /// Records a sync: the new base commit and tree, and the pushed commit
    /// if TexInk made it. The project is no longer behind.
    pub async fn record_sync(
        &self,
        project_id: Uuid,
        commit: &str,
        files: &[(String, BaseFile)],
        pushed: bool,
    ) -> DbResult<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query!(
            "DELETE FROM github_base_files WHERE project_id = $1",
            project_id
        )
        .execute(&mut *tx)
        .await?;
        let paths: Vec<&str> = files.iter().map(|(p, _)| p.as_str()).collect();
        let shas: Vec<&str> = files.iter().map(|(_, f)| f.git_sha.as_str()).collect();
        let modes: Vec<&str> = files.iter().map(|(_, f)| f.mode.as_str()).collect();
        sqlx::query!(
            "INSERT INTO github_base_files (project_id, path, git_sha, mode)
             SELECT $1, * FROM UNNEST($2::text[], $3::text[], $4::text[])",
            project_id,
            &paths as &[&str],
            &shas as &[&str],
            &modes as &[&str]
        )
        .execute(&mut *tx)
        .await?;
        if pushed {
            sqlx::query!(
                "INSERT INTO github_pushed_commits (project_id, sha) VALUES ($1, $2)
                 ON CONFLICT DO NOTHING",
                project_id,
                commit
            )
            .execute(&mut *tx)
            .await?;
        }
        sqlx::query!(
            "UPDATE github_links SET base_commit = $2, remote_head = $2, behind = false,
                 synced_at = now(), state = 'ok'
             WHERE project_id = $1",
            project_id,
            commit
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Notes that a branch moved on GitHub. Returns the projects that are
    /// now behind (not those where TexInk pushed this commit itself).
    pub async fn branch_moved(
        &self,
        repo_id: i64,
        branch: &str,
        head: &str,
    ) -> DbResult<Vec<Uuid>> {
        let rows = sqlx::query_scalar!(
            "UPDATE github_links l SET remote_head = $3,
                 behind = (l.base_commit IS DISTINCT FROM $3)
                          AND NOT EXISTS (SELECT 1 FROM github_pushed_commits p
                                          WHERE p.project_id = l.project_id AND p.sha = $3)
             WHERE l.repo_id = $1 AND l.branch = $2
             RETURNING CASE WHEN l.behind THEN l.project_id END",
            repo_id,
            branch,
            head
        )
        .fetch_all(self.pool)
        .await?;
        Ok(rows.into_iter().flatten().collect())
    }

    /// Marks links unavailable when the App lost access. With `repos`, only
    /// those repositories of the installation.
    pub async fn mark_unavailable(
        &self,
        installation_id: i64,
        repos: Option<&[i64]>,
    ) -> DbResult<Vec<Uuid>> {
        Ok(sqlx::query_scalar!(
            "UPDATE github_links SET state = 'unavailable'
             WHERE installation_id = $1 AND ($2::bigint[] IS NULL OR repo_id = ANY($2))
             RETURNING project_id",
            installation_id,
            repos as Option<&[i64]>
        )
        .fetch_all(self.pool)
        .await?)
    }

    /// Takes the link for one pull or push at a time, for at most
    /// `secs` seconds. False when another one is running.
    pub async fn lease(&self, project_id: Uuid, secs: i64) -> DbResult<bool> {
        let done = sqlx::query!(
            "UPDATE github_links SET sync_lease = now() + make_interval(secs => $2)
             WHERE project_id = $1 AND (sync_lease IS NULL OR sync_lease < now())",
            project_id,
            secs as f64
        )
        .execute(self.pool)
        .await?;
        Ok(done.rows_affected() == 1)
    }

    pub async fn release(&self, project_id: Uuid) -> DbResult<()> {
        sqlx::query!(
            "UPDATE github_links SET sync_lease = NULL WHERE project_id = $1",
            project_id
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Records a webhook delivery. False when it was already processed.
    pub async fn first_delivery(&self, provider: &str, delivery_id: &str) -> DbResult<bool> {
        let done = sqlx::query!(
            "INSERT INTO webhook_deliveries (provider, delivery_id) VALUES ($1, $2)
             ON CONFLICT DO NOTHING",
            provider,
            delivery_id
        )
        .execute(self.pool)
        .await?;
        Ok(done.rows_affected() == 1)
    }

    /// Forgets a delivery whose processing failed, so a retry runs again.
    pub async fn forget_delivery(&self, provider: &str, delivery_id: &str) -> DbResult<()> {
        sqlx::query!(
            "DELETE FROM webhook_deliveries WHERE provider = $1 AND delivery_id = $2",
            provider,
            delivery_id
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    pub async fn git_blob_ids(&self, sha256: &[String]) -> DbResult<HashMap<String, String>> {
        let rows = sqlx::query!(
            "SELECT sha256, git_sha FROM git_blob_ids WHERE sha256 = ANY($1)",
            sha256
        )
        .fetch_all(self.pool)
        .await?;
        Ok(rows.into_iter().map(|r| (r.sha256, r.git_sha)).collect())
    }

    pub async fn save_git_blob_id(&self, sha256: &str, git_sha: &str) -> DbResult<()> {
        sqlx::query!(
            "INSERT INTO git_blob_ids (sha256, git_sha) VALUES ($1, $2) ON CONFLICT DO NOTHING",
            sha256,
            git_sha
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Deletes expired sign-in states and deliveries older than 30 days.
    pub async fn purge(&self) -> DbResult<u64> {
        let a = sqlx::query!("DELETE FROM github_oauth_states WHERE expires_at < now()")
            .execute(self.pool)
            .await?;
        let b = sqlx::query!(
            "DELETE FROM webhook_deliveries WHERE received_at < now() - interval '30 days'"
        )
        .execute(self.pool)
        .await?;
        Ok(a.rows_affected() + b.rows_affected())
    }
}
