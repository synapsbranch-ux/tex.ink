//! Storage of project text: yrs snapshots and the update log.

use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

use crate::DbResult;

/// A project's stored text state.
#[derive(Debug, Default)]
pub struct StoredDoc {
    pub snapshot: Option<Vec<u8>>,
    /// Updates after the snapshot, oldest first, with their ids.
    pub updates: Vec<(i64, Vec<u8>)>,
}

impl StoredDoc {
    /// Id of the newest update included, or the snapshot's.
    pub fn last_id(&self, snapshot_id: i64) -> i64 {
        self.updates.last().map_or(snapshot_id, |(id, _)| *id)
    }
}

pub struct Collab<'a> {
    pub(crate) pool: &'a PgPool,
}

/// Name of the notification channel announcing new updates. The payload is
/// `<project id>`.
pub const UPDATES_CHANNEL: &str = "texink_collab_updates";

impl Collab<'_> {
    /// Loads the snapshot and every update after it.
    pub async fn load(&self, project_id: Uuid) -> DbResult<(StoredDoc, i64)> {
        let snapshot = sqlx::query!(
            "SELECT state, last_update_id FROM collab_snapshots WHERE project_id = $1",
            project_id
        )
        .fetch_optional(self.pool)
        .await?;
        let after = snapshot.as_ref().map_or(0, |s| s.last_update_id);
        let updates = self.updates_after(project_id, after).await?;
        Ok((
            StoredDoc {
                snapshot: snapshot.map(|s| s.state),
                updates,
            },
            after,
        ))
    }

    /// Updates with an id above `after`, oldest first.
    pub async fn updates_after(
        &self,
        project_id: Uuid,
        after: i64,
    ) -> DbResult<Vec<(i64, Vec<u8>)>> {
        Ok(sqlx::query!(
            "SELECT id, data FROM collab_updates WHERE project_id = $1 AND id > $2 ORDER BY id",
            project_id,
            after
        )
        .fetch_all(self.pool)
        .await?
        .into_iter()
        .map(|r| (r.id, r.data))
        .collect())
    }

    /// Updates from other replicas with an id above `after`.
    pub async fn foreign_updates_after(
        &self,
        project_id: Uuid,
        after: i64,
        origin: &str,
    ) -> DbResult<Vec<(i64, Vec<u8>)>> {
        Ok(sqlx::query!(
            "SELECT id, data FROM collab_updates
             WHERE project_id = $1 AND id > $2 AND origin <> $3 ORDER BY id",
            project_id,
            after,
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

    /// Replaces the snapshot with `state`, which includes every update up to
    /// `up_to`, and trims those updates from the log.
    pub async fn compact(&self, project_id: Uuid, state: &[u8], up_to: i64) -> DbResult<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query!(
            "INSERT INTO collab_snapshots (project_id, state, last_update_id) VALUES ($1, $2, $3)
             ON CONFLICT (project_id) DO UPDATE
               SET state = EXCLUDED.state, last_update_id = EXCLUDED.last_update_id, updated_at = now()
               WHERE collab_snapshots.last_update_id <= EXCLUDED.last_update_id",
            project_id,
            state,
            up_to
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query!(
            "DELETE FROM collab_updates WHERE project_id = $1 AND id <= $2",
            project_id,
            up_to
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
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
