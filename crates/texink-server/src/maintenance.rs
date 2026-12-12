//! Periodic housekeeping run by the `jobs` role: expired uploads,
//! orphaned blobs and old compile outputs. A PostgreSQL advisory lock keeps it to one replica at a
//! time.

use std::time::Duration;

use texink_storage::BlobHash;

use crate::state::AppState;

const INTERVAL: Duration = Duration::from_secs(600);
/// A blob stays this long after its last reference goes, so an upload or a
/// restore racing with the sweeper can still claim it.
const ORPHAN_GRACE_SECS: i64 = 3600;
const BATCH: i64 = 500;
/// Compile outputs (PDF, logs) are kept this long after the compile.
const OUTPUT_DAYS: i32 = 7;
const LOCK_KEY: i64 = 0x7465_7869_6e6b_0001;

pub fn spawn(state: AppState) {
    let task_state = state.clone();
    state.spawn(async move {
        let mut tick = tokio::time::interval(INTERVAL);
        loop {
            tick.tick().await;
            if task_state.is_shutting_down() {
                break;
            }
            if let Err(error) = run_once(&task_state).await {
                tracing::warn!(%error, "maintenance pass failed");
            }
        }
    });
}

/// One maintenance pass. Returns (expired uploads, deleted blobs).
pub async fn run_once(state: &AppState) -> anyhow::Result<(u64, usize)> {
    let mut conn = state.db().pool().acquire().await?;
    let locked: bool = sqlx::query_scalar("SELECT pg_try_advisory_lock($1)")
        .bind(LOCK_KEY)
        .fetch_one(&mut *conn)
        .await?;
    if !locked {
        return Ok((0, 0));
    }
    let result = sweep(state).await;
    sqlx::query("SELECT pg_advisory_unlock($1)")
        .bind(LOCK_KEY)
        .execute(&mut *conn)
        .await?;
    result
}

async fn sweep(state: &AppState) -> anyhow::Result<(u64, usize)> {
    let files = state.db().files();
    let uploads = files.purge_expired_uploads().await?;
    let mut deleted = 0;
    for sha in files.orphaned_blobs(ORPHAN_GRACE_SECS, BATCH).await? {
        // Forget the row first: if another request re-references the blob
        // in between, the row is kept and the object stays.
        if files.forget_blob(&sha).await? {
            state.storage().delete(&BlobHash::parse(&sha)?).await?;
            deleted += 1;
        }
    }
    let compiles = state.db().compiles();
    let mut outputs = 0;
    for id in compiles.expired_outputs(OUTPUT_DAYS, BATCH).await? {
        state.storage().delete_outputs(id).await?;
        compiles.mark_outputs_deleted(id).await?;
        outputs += 1;
    }
    if uploads > 0 || deleted > 0 || outputs > 0 {
        tracing::info!(
            uploads,
            blobs = deleted,
            outputs,
            "maintenance: removed expired uploads, orphaned blobs and old compile outputs"
        );
    }
    Ok((uploads, deleted))
}
