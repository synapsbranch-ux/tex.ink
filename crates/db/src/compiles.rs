//! The compile queue and compile history.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{DbError, DbResult};

/// Announces a new queued compile. No payload.
pub const QUEUE_CHANNEL: &str = "texink_compile_queue";
/// Announces a compile's state change. Payload: [`CompileEvent`] JSON.
pub const EVENTS_CHANNEL: &str = "texink_compile_events";
/// Asks the server holding a compile's worker to stop it. Payload:
/// [`StopRequest`] JSON.
pub const STOP_CHANNEL: &str = "texink_compile_stop";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(type_name = "compile_state", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum CompileState {
    Queued,
    Running,
    Succeeded,
    Failed,
    TimedOut,
    Stopped,
    Errored,
    Replaced,
}

impl CompileState {
    pub fn is_finished(self) -> bool {
        !matches!(self, Self::Queued | Self::Running)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompileEvent {
    pub project_id: Uuid,
    pub compile_id: Uuid,
    pub state: CompileState,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StopRequest {
    pub compile_id: Uuid,
    pub server_origin: String,
}

#[derive(Debug, Clone)]
pub struct Compile {
    pub id: Uuid,
    pub project_id: Uuid,
    pub workspace_id: Uuid,
    pub requested_by: Option<Uuid>,
    pub state: CompileState,
    pub auto: bool,
    pub clean: bool,
    pub engine: String,
    pub main_file: String,
    pub timeout_secs: i32,
    pub weight: i32,
    pub max_running: i32,
    pub manifest: Value,
    pub attempts: i32,
    pub worker_name: Option<String>,
    pub server_origin: Option<String>,
    pub queued_at: OffsetDateTime,
    pub started_at: Option<OffsetDateTime>,
    pub finished_at: Option<OffsetDateTime>,
    pub duration_ms: Option<i64>,
    pub pages: Option<i32>,
    pub produced: Option<Value>,
    pub entries: Option<Value>,
    pub detail: Option<String>,
    /// The outputs expired and were deleted.
    pub outputs_deleted: bool,
    /// Built from the AI agent's working copy, not the project as stored.
    pub trial: bool,
}

/// One file of a compile's manifest, as stored in `compiles.manifest`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestEntry {
    /// Path relative to the project root, with `/` separators.
    pub path: String,
    /// SHA-256 of the content, hex; the blob is in storage.
    pub hash: String,
    pub size: i64,
}

pub struct NewCompile<'a> {
    pub project_id: Uuid,
    pub workspace_id: Uuid,
    pub requested_by: Uuid,
    pub auto: bool,
    pub clean: bool,
    pub engine: &'a str,
    pub main_file: &'a str,
    pub timeout_secs: i32,
    pub weight: i32,
    pub max_running: i32,
    pub manifest: Value,
    /// A trial compile of the AI agent's working copy.
    pub trial: bool,
}

/// A queued compile that may start now.
#[derive(Debug, Clone)]
pub struct Candidate {
    pub id: Uuid,
    pub project_id: Uuid,
    pub workspace_id: Uuid,
    pub weight: i32,
    pub queued_at: OffsetDateTime,
    /// Worker that last built the project.
    pub affinity: Option<String>,
}

pub struct Finish<'a> {
    pub state: CompileState,
    pub duration_ms: i64,
    pub pages: Option<i32>,
    pub produced: Value,
    pub entries: Value,
    pub detail: Option<&'a str>,
}

pub struct Compiles<'a> {
    pub(crate) pool: &'a PgPool,
}

async fn notify(executor: impl sqlx::PgExecutor<'_>, channel: &str, payload: &str) -> DbResult<()> {
    sqlx::query!("SELECT pg_notify($1, $2)", channel, payload)
        .execute(executor)
        .await?;
    Ok(())
}

fn event(compile: &Compile) -> String {
    serde_json::to_string(&CompileEvent {
        project_id: compile.project_id,
        compile_id: compile.id,
        state: compile.state,
    })
    .unwrap_or_default()
}

impl Compiles<'_> {
    /// Queues a compile. A compile of the same project still waiting is
    /// replaced by this one.
    pub async fn enqueue(&self, new: NewCompile<'_>) -> DbResult<Compile> {
        let mut tx = self.pool.begin().await?;
        let replaced = sqlx::query_as!(
            Compile,
            r#"UPDATE compiles SET state = 'replaced', finished_at = now()
               WHERE project_id = $1 AND state = 'queued' AND trial = $2 RETURNING id, project_id, workspace_id, requested_by, state AS "state: CompileState", auto, clean, engine, main_file, timeout_secs, weight, max_running, manifest, attempts, worker_name, server_origin, queued_at, started_at, finished_at, duration_ms, pages, produced, entries, detail, outputs_deleted, trial"#,
            new.project_id,
            new.trial
        )
        .fetch_all(&mut *tx)
        .await?;
        let compile = sqlx::query_as!(
            Compile,
            r#"INSERT INTO compiles (id, project_id, workspace_id, requested_by, auto, clean, engine,
                                     main_file, timeout_secs, weight, max_running, manifest, trial)
               VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13) RETURNING id, project_id, workspace_id, requested_by, state AS "state: CompileState", auto, clean, engine, main_file, timeout_secs, weight, max_running, manifest, attempts, worker_name, server_origin, queued_at, started_at, finished_at, duration_ms, pages, produced, entries, detail, outputs_deleted, trial"#,
            texink_contracts::new_id(),
            new.project_id,
            new.workspace_id,
            new.requested_by,
            new.auto,
            new.clean,
            new.engine,
            new.main_file,
            new.timeout_secs,
            new.weight,
            new.max_running,
            new.manifest,
            new.trial,
        )
        .fetch_one(&mut *tx)
        .await?;
        for old in &replaced {
            notify(&mut *tx, EVENTS_CHANNEL, &event(old)).await?;
        }
        notify(&mut *tx, EVENTS_CHANNEL, &event(&compile)).await?;
        notify(&mut *tx, QUEUE_CHANNEL, "").await?;
        tx.commit().await?;
        Ok(compile)
    }

    pub async fn get(&self, project_id: Uuid, id: Uuid) -> DbResult<Compile> {
        sqlx::query_as!(
            Compile,
            r#"SELECT id, project_id, workspace_id, requested_by, state AS "state: CompileState", auto, clean, engine, main_file, timeout_secs, weight, max_running, manifest, attempts, worker_name, server_origin, queued_at, started_at, finished_at, duration_ms, pages, produced, entries, detail, outputs_deleted, trial FROM compiles WHERE project_id = $1 AND id = $2"#,
            project_id,
            id
        )
        .fetch_optional(self.pool)
        .await?
        .ok_or(DbError::NotFound("compile"))
    }

    pub async fn by_id(&self, id: Uuid) -> DbResult<Compile> {
        sqlx::query_as!(Compile, r#"SELECT id, project_id, workspace_id, requested_by, state AS "state: CompileState", auto, clean, engine, main_file, timeout_secs, weight, max_running, manifest, attempts, worker_name, server_origin, queued_at, started_at, finished_at, duration_ms, pages, produced, entries, detail, outputs_deleted, trial FROM compiles WHERE id = $1"#, id)
            .fetch_optional(self.pool)
            .await?
            .ok_or(DbError::NotFound("compile"))
    }

    /// The project's most recent compile that was not replaced.
    pub async fn latest(&self, project_id: Uuid) -> DbResult<Option<Compile>> {
        Ok(sqlx::query_as!(
            Compile,
            r#"SELECT id, project_id, workspace_id, requested_by, state AS "state: CompileState", auto, clean, engine, main_file, timeout_secs, weight, max_running, manifest, attempts, worker_name, server_origin, queued_at, started_at, finished_at, duration_ms, pages, produced, entries, detail, outputs_deleted, trial FROM compiles WHERE project_id = $1 AND state <> 'replaced' AND NOT trial
               ORDER BY queued_at DESC LIMIT 1"#,
            project_id
        )
        .fetch_optional(self.pool)
        .await?)
    }

    /// The most recent compile of the project (not a trial) whose PDF is
    /// still stored.
    pub async fn latest_pdf(&self, project_id: Uuid) -> DbResult<Option<Uuid>> {
        Ok(sqlx::query_scalar!(
            "SELECT id FROM compiles
             WHERE project_id = $1 AND NOT trial AND NOT outputs_deleted
               AND produced IS NOT NULL AND produced ? 'pdf'
               AND produced->'pdf' <> 'null'::jsonb
             ORDER BY queued_at DESC LIMIT 1",
            project_id
        )
        .fetch_optional(self.pool)
        .await?)
    }

    /// Compiles queued before this one.
    pub async fn position(&self, id: Uuid) -> DbResult<i64> {
        Ok(sqlx::query_scalar!(
            r#"SELECT count(*) AS "n!" FROM compiles
               WHERE state = 'queued' AND queued_at < (SELECT queued_at FROM compiles WHERE id = $1)"#,
            id
        )
        .fetch_one(self.pool)
        .await?)
    }

    /// Starts one queued compile. `pick` sees the compiles that may start
    /// now (no compile of the project running, the account under its
    /// limit), oldest first, and names one and the worker to run it.
    pub async fn claim(
        &self,
        server_origin: &str,
        pick: impl FnOnce(&[Candidate]) -> Option<(Uuid, String)>,
    ) -> DbResult<Option<Compile>> {
        let mut tx = self.pool.begin().await?;
        let candidates = sqlx::query_as!(
            Candidate,
            r#"SELECT c.id, c.project_id, c.workspace_id, c.weight, c.queued_at, a.worker_name AS "affinity?"
               FROM compiles c LEFT JOIN compile_affinity a ON a.project_id = c.project_id
               WHERE c.state = 'queued'
                 AND NOT EXISTS (SELECT 1 FROM compiles r
                                 WHERE r.project_id = c.project_id AND r.state = 'running')
                 AND (SELECT count(*) FROM compiles r
                      WHERE r.workspace_id = c.workspace_id AND r.state = 'running') < c.max_running
               ORDER BY c.queued_at LIMIT 200
               FOR UPDATE OF c SKIP LOCKED"#
        )
        .fetch_all(&mut *tx)
        .await?;
        let Some((id, worker)) = pick(&candidates) else {
            return Ok(None);
        };
        let Some(workspace) = candidates
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.workspace_id)
        else {
            return Ok(None);
        };
        // Serialize claims per account so its limit holds across servers.
        sqlx::query!(
            "SELECT pg_advisory_xact_lock(hashtextextended($1::text, 7))",
            workspace.to_string()
        )
        .execute(&mut *tx)
        .await?;
        let claimed = sqlx::query_as!(
            Compile,
            r#"UPDATE compiles SET state = 'running', started_at = now(), attempts = attempts + 1,
                                   worker_name = $2, server_origin = $3
               WHERE id = $1 AND state = 'queued'
                 AND (SELECT count(*) FROM compiles r
                      WHERE r.workspace_id = compiles.workspace_id AND r.state = 'running') < max_running
               RETURNING id, project_id, workspace_id, requested_by, state AS "state: CompileState", auto, clean, engine, main_file, timeout_secs, weight, max_running, manifest, attempts, worker_name, server_origin, queued_at, started_at, finished_at, duration_ms, pages, produced, entries, detail, outputs_deleted, trial"#,
            id,
            worker,
            server_origin
        )
        .fetch_optional(&mut *tx)
        .await;
        let claimed = match claimed {
            Ok(Some(found)) => found,
            Ok(None) => return Ok(None),
            // Another server started a compile of this project meanwhile.
            Err(sqlx::Error::Database(e)) if e.is_unique_violation() => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        notify(&mut *tx, EVENTS_CHANNEL, &event(&claimed)).await?;
        tx.commit().await?;
        Ok(Some(claimed))
    }

    /// Records a running compile's result.
    pub async fn finish(&self, id: Uuid, result: Finish<'_>) -> DbResult<Option<Compile>> {
        let mut tx = self.pool.begin().await?;
        let compile = sqlx::query_as!(
            Compile,
            r#"UPDATE compiles SET state = $2, finished_at = now(), duration_ms = $3, pages = $4,
                                   produced = $5, entries = $6, detail = $7
               WHERE id = $1 AND state = 'running' RETURNING id, project_id, workspace_id, requested_by, state AS "state: CompileState", auto, clean, engine, main_file, timeout_secs, weight, max_running, manifest, attempts, worker_name, server_origin, queued_at, started_at, finished_at, duration_ms, pages, produced, entries, detail, outputs_deleted, trial"#,
            id,
            result.state as CompileState,
            result.duration_ms,
            result.pages,
            result.produced,
            result.entries,
            result.detail
        )
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(compile) = &compile {
            notify(&mut *tx, EVENTS_CHANNEL, &event(compile)).await?;
            notify(&mut *tx, QUEUE_CHANNEL, "").await?;
        }
        tx.commit().await?;
        Ok(compile)
    }

    /// Puts a running compile back in the queue (its worker went away or
    /// returned it), or fails it after `max_attempts`. A newer compile of
    /// the same project waiting already makes this one `replaced`.
    pub async fn requeue(&self, id: Uuid, max_attempts: i32) -> DbResult<()> {
        let mut tx = self.pool.begin().await?;
        let requeued = sqlx::query_as!(
            Compile,
            r#"UPDATE compiles SET
                  state = CASE
                      WHEN attempts >= $2 THEN 'errored'::compile_state
                      WHEN EXISTS (SELECT 1 FROM compiles w WHERE w.project_id = compiles.project_id
                                   AND w.state = 'queued') THEN 'replaced'::compile_state
                      ELSE 'queued'::compile_state END,
                  finished_at = CASE WHEN attempts >= $2 THEN now() ELSE NULL END,
                  detail = CASE WHEN attempts >= $2 THEN 'the compile could not be run' ELSE detail END,
                  worker_name = NULL, server_origin = NULL, started_at = NULL
               WHERE id = $1 AND state = 'running' RETURNING id, project_id, workspace_id, requested_by, state AS "state: CompileState", auto, clean, engine, main_file, timeout_secs, weight, max_running, manifest, attempts, worker_name, server_origin, queued_at, started_at, finished_at, duration_ms, pages, produced, entries, detail, outputs_deleted, trial"#,
            id,
            max_attempts
        )
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(compile) = requeued {
            notify(&mut *tx, EVENTS_CHANNEL, &event(&compile)).await?;
            notify(&mut *tx, QUEUE_CHANNEL, "").await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Stops the project's waiting or running compile. A waiting one is
    /// marked stopped here; a running one is returned and its server is
    /// asked to stop it.
    pub async fn stop(&self, project_id: Uuid) -> DbResult<Option<Compile>> {
        let mut tx = self.pool.begin().await?;
        let stopped = sqlx::query_as!(
            Compile,
            r#"UPDATE compiles SET state = 'stopped', finished_at = now()
               WHERE project_id = $1 AND state = 'queued' AND NOT trial RETURNING id, project_id, workspace_id, requested_by, state AS "state: CompileState", auto, clean, engine, main_file, timeout_secs, weight, max_running, manifest, attempts, worker_name, server_origin, queued_at, started_at, finished_at, duration_ms, pages, produced, entries, detail, outputs_deleted, trial"#,
            project_id
        )
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(compile) = &stopped {
            notify(&mut *tx, EVENTS_CHANNEL, &event(compile)).await?;
        }
        let running = sqlx::query_as!(
            Compile,
            r#"SELECT id, project_id, workspace_id, requested_by, state AS "state: CompileState", auto, clean, engine, main_file, timeout_secs, weight, max_running, manifest, attempts, worker_name, server_origin, queued_at, started_at, finished_at, duration_ms, pages, produced, entries, detail, outputs_deleted, trial FROM compiles WHERE project_id = $1 AND state = 'running' AND NOT trial"#,
            project_id
        )
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(compile) = &running
            && let Some(origin) = &compile.server_origin
        {
            let request = StopRequest {
                compile_id: compile.id,
                server_origin: origin.clone(),
            };
            notify(
                &mut *tx,
                STOP_CHANNEL,
                &serde_json::to_string(&request).unwrap_or_default(),
            )
            .await?;
        }
        tx.commit().await?;
        Ok(running.or(stopped))
    }

    /// Running compiles past their time limit by more than `grace_secs`:
    /// their server or worker died.
    pub async fn stale(&self, grace_secs: i32) -> DbResult<Vec<Uuid>> {
        Ok(sqlx::query_scalar!(
            "SELECT id FROM compiles WHERE state = 'running'
               AND started_at < now() - make_interval(secs => (timeout_secs + $1)::float8)",
            grace_secs
        )
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn set_affinity(&self, project_id: Uuid, worker_name: &str) -> DbResult<()> {
        sqlx::query!(
            "INSERT INTO compile_affinity (project_id, worker_name) VALUES ($1, $2)
             ON CONFLICT (project_id) DO UPDATE SET worker_name = $2, updated_at = now()",
            project_id,
            worker_name
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Finished compiles whose outputs are older than `days`.
    pub async fn expired_outputs(&self, days: i32, limit: i64) -> DbResult<Vec<Uuid>> {
        Ok(sqlx::query_scalar!(
            "SELECT id FROM compiles WHERE NOT outputs_deleted AND finished_at IS NOT NULL
               AND finished_at < now() - make_interval(days => $1) LIMIT $2",
            days,
            limit
        )
        .fetch_all(self.pool)
        .await?)
    }

    /// Compiles of these projects whose outputs are still stored. Read it
    /// before deleting the projects, whose compile rows go with them.
    pub async fn stored_outputs(&self, projects: &[Uuid]) -> DbResult<Vec<Uuid>> {
        Ok(sqlx::query_scalar!(
            "SELECT id FROM compiles WHERE project_id = ANY($1) AND NOT outputs_deleted",
            projects
        )
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn mark_outputs_deleted(&self, id: Uuid) -> DbResult<()> {
        sqlx::query!(
            "UPDATE compiles SET outputs_deleted = true WHERE id = $1",
            id
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }
}
