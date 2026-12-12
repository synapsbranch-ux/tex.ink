//! The background job queue and recurring schedules.

use serde_json::Value;
use sqlx::PgPool;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::DbResult;

/// Announces a job that is due now. No payload.
pub const JOBS_CHANNEL: &str = "texink_jobs";

#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type)]
#[sqlx(type_name = "job_state", rename_all = "snake_case")]
pub enum JobState {
    Queued,
    Running,
    Succeeded,
    Dead,
}

#[derive(Debug, Clone)]
pub struct Job {
    pub id: Uuid,
    pub kind: String,
    pub payload: Value,
    pub state: JobState,
    pub run_at: OffsetDateTime,
    pub attempts: i32,
    pub max_attempts: i32,
    pub unique_key: Option<String>,
    pub last_error: Option<String>,
}

pub struct NewJob<'a> {
    pub kind: &'a str,
    pub payload: Value,
    /// `None`: now.
    pub run_at: Option<OffsetDateTime>,
    pub max_attempts: i32,
    /// A job with the same key already waiting or running makes this one a
    /// no-op.
    pub unique_key: Option<&'a str>,
}

impl<'a> NewJob<'a> {
    pub fn new(kind: &'a str, payload: Value) -> Self {
        Self {
            kind,
            payload,
            run_at: None,
            max_attempts: 8,
            unique_key: None,
        }
    }
}

pub struct Jobs<'a> {
    pub(crate) pool: &'a PgPool,
}

impl Jobs<'_> {
    /// Queues a job. Returns its id, or `None` when a job with the same
    /// unique key is already waiting or running.
    pub async fn enqueue(&self, new: NewJob<'_>) -> DbResult<Option<Uuid>> {
        let mut tx = self.pool.begin().await?;
        let id = sqlx::query_scalar!(
            r#"INSERT INTO jobs (id, kind, payload, run_at, max_attempts, unique_key)
               VALUES ($1, $2, $3, COALESCE($4, now()), $5, $6)
               ON CONFLICT (unique_key) WHERE unique_key IS NOT NULL AND state IN ('queued', 'running')
               DO NOTHING
               RETURNING id"#,
            texink_contracts::new_id(),
            new.kind,
            new.payload,
            new.run_at,
            new.max_attempts,
            new.unique_key,
        )
        .fetch_optional(&mut *tx)
        .await?;
        if id.is_some() {
            sqlx::query!("SELECT pg_notify($1, '')", JOBS_CHANNEL)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(id)
    }

    /// Takes up to `limit` due jobs of the given kinds for `worker`.
    pub async fn claim(&self, worker: &str, kinds: &[String], limit: i64) -> DbResult<Vec<Job>> {
        Ok(sqlx::query_as!(
            Job,
            r#"UPDATE jobs SET state = 'running', attempts = attempts + 1,
                              locked_by = $1, locked_at = now()
               WHERE id IN (SELECT id FROM jobs
                            WHERE state = 'queued' AND run_at <= now() AND kind = ANY($2)
                            ORDER BY run_at LIMIT $3
                            FOR UPDATE SKIP LOCKED)
               RETURNING id, kind, payload, state AS "state: JobState", run_at, attempts,
                         max_attempts, unique_key, last_error"#,
            worker,
            kinds,
            limit
        )
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn succeed(&self, id: Uuid) -> DbResult<()> {
        sqlx::query!(
            "UPDATE jobs SET state = 'succeeded', finished_at = now(), locked_by = NULL
             WHERE id = $1 AND state = 'running'",
            id
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Records a failure: the job runs again at `retry_at`, or is dead when
    /// it has no attempts left or `retry_at` is `None`.
    pub async fn fail(
        &self,
        id: Uuid,
        error: &str,
        retry_at: Option<OffsetDateTime>,
    ) -> DbResult<JobState> {
        let state = sqlx::query_scalar!(
            r#"UPDATE jobs SET
                 state = CASE WHEN $3::timestamptz IS NULL OR attempts >= max_attempts
                              THEN 'dead'::job_state ELSE 'queued'::job_state END,
                 run_at = COALESCE($3, run_at),
                 finished_at = CASE WHEN $3::timestamptz IS NULL OR attempts >= max_attempts
                                    THEN now() ELSE NULL END,
                 last_error = left($2, 4000), locked_by = NULL, locked_at = NULL
               WHERE id = $1 AND state = 'running'
               RETURNING state AS "state: JobState""#,
            id,
            error,
            retry_at
        )
        .fetch_optional(self.pool)
        .await?;
        Ok(state.unwrap_or(JobState::Dead))
    }

    /// Puts back jobs whose runner vanished: running for longer than
    /// `stale_secs`.
    pub async fn requeue_stale(&self, stale_secs: i32) -> DbResult<u64> {
        let done = sqlx::query!(
            "UPDATE jobs SET state = 'queued', locked_by = NULL, locked_at = NULL,
                             last_error = 'runner stopped responding'
             WHERE state = 'running' AND locked_at < now() - make_interval(secs => $1::integer)",
            stale_secs
        )
        .execute(self.pool)
        .await?;
        Ok(done.rows_affected())
    }

    /// Creates or updates a recurring schedule. Its next run is kept when
    /// it exists, so restarts do not reset the clock.
    pub async fn upsert_schedule(
        &self,
        name: &str,
        kind: &str,
        payload: Value,
        every_secs: i32,
    ) -> DbResult<()> {
        sqlx::query!(
            "INSERT INTO job_schedules (name, kind, payload, every_secs) VALUES ($1, $2, $3, $4)
             ON CONFLICT (name) DO UPDATE SET kind = $2, payload = $3, every_secs = $4",
            name,
            kind,
            payload,
            every_secs
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Queues a job for every schedule that is due and moves it to its
    /// next run. Safe on many replicas at once. Returns how many were
    /// queued.
    pub async fn run_due_schedules(&self) -> DbResult<u64> {
        let mut tx = self.pool.begin().await?;
        let due = sqlx::query!(
            "SELECT name, kind, payload, every_secs FROM job_schedules
             WHERE next_run_at <= now() FOR UPDATE SKIP LOCKED"
        )
        .fetch_all(&mut *tx)
        .await?;
        let mut queued = 0;
        for schedule in &due {
            let inserted = sqlx::query!(
                "INSERT INTO jobs (id, kind, payload, unique_key, max_attempts)
                 VALUES ($1, $2, $3, $4, 1)
                 ON CONFLICT (unique_key) WHERE unique_key IS NOT NULL AND state IN ('queued', 'running')
                 DO NOTHING",
                texink_contracts::new_id(),
                schedule.kind,
                schedule.payload,
                format!("schedule:{}", schedule.name)
            )
            .execute(&mut *tx)
            .await?;
            queued += inserted.rows_affected();
            sqlx::query!(
                "UPDATE job_schedules SET next_run_at = now() + make_interval(secs => every_secs::float8)
                 WHERE name = $1",
                schedule.name
            )
            .execute(&mut *tx)
            .await?;
        }
        if queued > 0 {
            sqlx::query!("SELECT pg_notify($1, '')", JOBS_CHANNEL)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
        Ok(queued)
    }

    /// Deletes finished jobs older than `days`.
    pub async fn purge_finished(&self, days: i32) -> DbResult<u64> {
        let done = sqlx::query!(
            "DELETE FROM jobs WHERE finished_at < now() - make_interval(days => $1)",
            days
        )
        .execute(self.pool)
        .await?;
        Ok(done.rows_affected())
    }

    pub async fn get(&self, id: Uuid) -> DbResult<Option<Job>> {
        Ok(sqlx::query_as!(
            Job,
            r#"SELECT id, kind, payload, state AS "state: JobState", run_at, attempts,
                      max_attempts, unique_key, last_error FROM jobs WHERE id = $1"#,
            id
        )
        .fetch_optional(self.pool)
        .await?)
    }
}
