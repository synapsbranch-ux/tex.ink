//! Storage of project text: yrs snapshots and the update log.

use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

use crate::DbResult;

/// A project's stored text state.
#[derive(Debug, Default)]
pub struct StoredDoc {
    pub snapshot: Option<Vec<u8>>,
    /// Every update still in the log, oldest first, with its id. Updates
    /// are idempotent, so one already merged into the snapshot is harmless.
    pub updates: Vec<(i64, Vec<u8>)>,
}

impl StoredDoc {
    /// Ids of the updates included.
    pub fn update_ids(&self) -> Vec<i64> {
        self.updates.iter().map(|(id, _)| *id).collect()
    }
}

pub struct Collab<'a> {
    pub(crate) pool: &'a PgPool,
}

/// Name of the notification channel announcing new updates. The payload is
/// `<project id>`.
pub const UPDATES_CHANNEL: &str = "texink_collab_updates";

/// Name of the notification channel announcing access changes (role
/// changes, removals, bans, deletions), sent by database triggers. The
/// payload is [`AccessChange`] as JSON.
pub const ACCESS_CHANNEL: &str = "texink_access";

/// Payload of [`ACCESS_CHANNEL`]. A missing project means every project of
/// the user; a missing user means every member of the project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
pub struct AccessChange {
    pub project_id: Option<Uuid>,
    pub user_id: Option<Uuid>,
}

impl Collab<'_> {
    /// Loads the snapshot and every update in the log.
    pub async fn load(&self, project_id: Uuid) -> DbResult<StoredDoc> {
        let snapshot = sqlx::query_scalar!(
            "SELECT state FROM collab_snapshots WHERE project_id = $1",
            project_id
        )
        .fetch_optional(self.pool)
        .await?;
        let updates = sqlx::query!(
            "SELECT id, data FROM collab_updates WHERE project_id = $1 ORDER BY id",
            project_id
        )
        .fetch_all(self.pool)
        .await?
        .into_iter()
        .map(|r| (r.id, r.data))
        .collect();
        Ok(StoredDoc { snapshot, updates })
    }

    /// Updates written by other origins that a live document may not have
    /// seen: ids above `after`, plus any written in the last `window_secs`
    /// seconds, because ids are assigned before commit and a slow
    /// transaction can commit a lower id after a higher one.
    pub async fn recent_foreign(
        &self,
        project_id: Uuid,
        after: i64,
        window_secs: i32,
        origin: &str,
    ) -> DbResult<Vec<(i64, Vec<u8>)>> {
        Ok(sqlx::query!(
            "SELECT id, data FROM collab_updates
             WHERE project_id = $1 AND origin <> $4
               AND (id > $2 OR created_at > now() - make_interval(secs => $3))
             ORDER BY id",
            project_id,
            after,
            f64::from(window_secs),
            origin
        )
        .fetch_all(self.pool)
        .await?
        .into_iter()
        .map(|r| (r.id, r.data))
        .collect())
    }

    /// Appends updates and notifies other replicas. Returns the last id.
    pub async fn append(
        &self,
        project_id: Uuid,
        updates: &[Vec<u8>],
        origin: &str,
    ) -> DbResult<i64> {
        let mut tx = self.pool.begin().await?;
        let mut last = 0;
        for data in updates {
            last = append_in(&mut tx, project_id, data, origin).await?;
        }
        tx.commit().await?;
        Ok(last)
    }

    /// Folds the updates `merged` into the snapshot and removes exactly
    /// those updates from the log. `fold` receives the stored snapshot,
    /// locked for the transaction, and returns the new one; it must keep
    /// everything in the old snapshot, so concurrent compactions never lose
    /// text.
    pub async fn compact(
        &self,
        project_id: Uuid,
        merged: &[i64],
        fold: impl FnOnce(Option<&[u8]>) -> Option<Vec<u8>>,
    ) -> DbResult<bool> {
        let mut tx = self.pool.begin().await?;
        let current = sqlx::query_scalar!(
            "SELECT state FROM collab_snapshots WHERE project_id = $1 FOR UPDATE",
            project_id
        )
        .fetch_optional(&mut *tx)
        .await?;
        let Some(state) = fold(current.as_deref()) else {
            return Ok(false);
        };
        let up_to = merged.iter().copied().max().unwrap_or(0);
        sqlx::query!(
            "INSERT INTO collab_snapshots (project_id, state, last_update_id) VALUES ($1, $2, $3)
             ON CONFLICT (project_id) DO UPDATE
               SET state = EXCLUDED.state,
                   last_update_id = GREATEST(collab_snapshots.last_update_id, EXCLUDED.last_update_id),
                   updated_at = now()",
            project_id,
            state,
            up_to
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query!(
            "DELETE FROM collab_updates WHERE project_id = $1 AND id = ANY($2)",
            project_id,
            merged
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(true)
    }

    /// Takes the lease on a project's live document for `owner`, unless
    /// another owner holds an unexpired one. Returns `None` when `owner`
    /// now holds it, or the current owner's address.
    pub async fn acquire_lease(
        &self,
        project_id: Uuid,
        owner: &str,
        address: &str,
        ttl_secs: f64,
    ) -> DbResult<Option<String>> {
        // The lease can be released between the two statements; try again
        // then.
        for _ in 0..3 {
            let taken = sqlx::query_scalar!(
                "INSERT INTO collab_leases (project_id, owner, address, expires_at)
                 VALUES ($1, $2, $3, now() + make_interval(secs => $4))
                 ON CONFLICT (project_id) DO UPDATE
                   SET owner = EXCLUDED.owner, address = EXCLUDED.address,
                       expires_at = EXCLUDED.expires_at
                   WHERE collab_leases.owner = EXCLUDED.owner
                      OR collab_leases.expires_at < now()
                      -- Only one live server answers at an address, so a
                      -- lease left there by an earlier process is stale.
                      OR collab_leases.address = EXCLUDED.address
                 RETURNING owner",
                project_id,
                owner,
                address,
                ttl_secs
            )
            .fetch_optional(self.pool)
            .await?;
            if taken.is_some() {
                return Ok(None);
            }
            let current = sqlx::query_scalar!(
                "SELECT address FROM collab_leases WHERE project_id = $1",
                project_id
            )
            .fetch_optional(self.pool)
            .await?;
            if let Some(address) = current {
                return Ok(Some(address));
            }
        }
        Err(crate::DbError::Conflict(
            "the live document lease keeps changing",
        ))
    }

    /// Extends a lease `owner` holds. Returns false when it no longer does.
    pub async fn renew_lease(
        &self,
        project_id: Uuid,
        owner: &str,
        ttl_secs: f64,
    ) -> DbResult<bool> {
        let result = sqlx::query!(
            "UPDATE collab_leases SET expires_at = now() + make_interval(secs => $3)
             WHERE project_id = $1 AND owner = $2",
            project_id,
            owner,
            ttl_secs
        )
        .execute(self.pool)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    pub async fn release_lease(&self, project_id: Uuid, owner: &str) -> DbResult<()> {
        sqlx::query!(
            "DELETE FROM collab_leases WHERE project_id = $1 AND owner = $2",
            project_id,
            owner
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Number of updates waiting to be compacted, per project, for projects
    /// with at least `min` of them.
    pub async fn backlog(&self, min: i64, limit: i64) -> DbResult<Vec<(Uuid, i64)>> {
        Ok(sqlx::query!(
            r#"SELECT project_id, count(*) AS "n!" FROM collab_updates
               GROUP BY project_id HAVING count(*) >= $1 ORDER BY count(*) DESC LIMIT $2"#,
            min,
            limit
        )
        .fetch_all(self.pool)
        .await?
        .into_iter()
        .map(|r| (r.project_id, r.n))
        .collect())
    }
}

pub(crate) async fn append_in(
    tx: &mut Transaction<'_, Postgres>,
    project_id: Uuid,
    data: &[u8],
    origin: &str,
) -> DbResult<i64> {
    let id = sqlx::query_scalar!(
        "INSERT INTO collab_updates (project_id, data, origin) VALUES ($1, $2, $3) RETURNING id",
        project_id,
        data,
        origin
    )
    .fetch_one(&mut **tx)
    .await?;
    sqlx::query!(
        "SELECT pg_notify($1, $2)",
        UPDATES_CHANNEL,
        project_id.to_string()
    )
    .execute(&mut **tx)
    .await?;
    Ok(id)
}

pub(crate) async fn set_snapshot_in(
    tx: &mut Transaction<'_, Postgres>,
    project_id: Uuid,
    state: &[u8],
) -> DbResult<()> {
    sqlx::query!(
        "INSERT INTO collab_snapshots (project_id, state, last_update_id) VALUES ($1, $2, 0)
         ON CONFLICT (project_id) DO UPDATE SET state = EXCLUDED.state, updated_at = now()",
        project_id,
        state
    )
    .execute(&mut **tx)
    .await?;
    Ok(())
}
