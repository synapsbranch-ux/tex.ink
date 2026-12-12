//! Background jobs on PostgreSQL.
//!
//! Jobs are rows in `jobs`, claimed with `FOR UPDATE SKIP LOCKED` by any
//! replica running the `jobs` role, retried with exponential backoff and
//! jitter, and marked dead after their last attempt. Recurring work is a
//! row in `job_schedules`: whichever replica sees it due first queues one
//! job for it. `pg_notify('texink_jobs')` wakes runners as soon as a job is
//! queued; a one-second poll covers delayed jobs and missed notifications.
//!
//! Handlers must be idempotent: a job whose runner dies is run again.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use serde_json::Value;
use sqlx::postgres::PgListener;
use texink_db::Db;
use texink_db::jobs::{JOBS_CHANNEL, Job, JobState, NewJob};
use time::OffsetDateTime;
use tokio::sync::{Notify, Semaphore};
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

pub use texink_db::jobs::NewJob as Enqueue;

/// How a job failed.
#[derive(Debug, thiserror::Error)]
pub enum JobError {
    /// Worth another attempt later (network, rate limit, lock).
    #[error("{0}")]
    Retry(String),
    /// Will never succeed (bad payload, missing row): no retry.
    #[error("{0}")]
    Fatal(String),
}

impl JobError {
    pub fn retry(error: impl std::fmt::Display) -> Self {
        Self::Retry(error.to_string())
    }
    pub fn fatal(error: impl std::fmt::Display) -> Self {
        Self::Fatal(error.to_string())
    }
}

/// What a handler gets.
#[derive(Debug, Clone)]
pub struct JobContext {
    pub id: uuid::Uuid,
    pub payload: Value,
    /// 1 on the first run.
    pub attempt: i32,
}

type Handler = Arc<dyn Fn(JobContext) -> BoxFuture<'static, Result<(), JobError>> + Send + Sync>;

#[derive(Debug, Clone)]
pub struct RunnerOptions {
    /// Names this runner in `jobs.locked_by`.
    pub name: String,
    /// Jobs run at the same time.
    pub concurrency: usize,
    pub poll: Duration,
    /// Running jobs not finished after this long are queued again.
    pub stale_after: Duration,
    /// First retry delay; doubles each attempt up to `max_backoff`.
    pub base_backoff: Duration,
    pub max_backoff: Duration,
    /// Finished jobs are kept this long.
    pub keep_days: i32,
}

impl RunnerOptions {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            concurrency: 8,
            poll: Duration::from_secs(1),
            stale_after: Duration::from_secs(30 * 60),
            base_backoff: Duration::from_secs(5),
            max_backoff: Duration::from_secs(3600),
            keep_days: 14,
        }
    }
}

/// Retry delay before attempt `attempt + 1`: exponential with up to 25 %
/// random jitter so failing jobs do not retry in lockstep.
pub fn backoff(options: &RunnerOptions, attempt: i32) -> Duration {
    let exponent = attempt.clamp(1, 20) as u32 - 1;
    let base = options
        .base_backoff
        .saturating_mul(1u32 << exponent.min(16))
        .min(options.max_backoff);
    let mut byte = [0u8; 1];
    let _ = getrandom::fill(&mut byte);
    base + base.mul_f64(f64::from(byte[0]) / 255.0 * 0.25)
}

#[derive(Clone)]
pub struct Runner {
    inner: Arc<Inner>,
}

struct Inner {
    db: Db,
    options: RunnerOptions,
    handlers: HashMap<String, Handler>,
    schedules: Vec<(String, String, Value, i32)>,
    wake: Notify,
    tasks: TaskTracker,
}

/// Collects handlers and schedules, then builds a [`Runner`].
pub struct RunnerBuilder {
    db: Db,
    options: RunnerOptions,
    handlers: HashMap<String, Handler>,
    schedules: Vec<(String, String, Value, i32)>,
}

impl RunnerBuilder {
    /// Registers the handler of one job kind.
    pub fn handle<F, Fut>(mut self, kind: &str, handler: F) -> Self
    where
        F: Fn(JobContext) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<(), JobError>> + Send + 'static,
    {
        let handler: Handler = Arc::new(move |ctx| Box::pin(handler(ctx)));
        self.handlers.insert(kind.to_owned(), handler);
        self
    }

    /// Runs a job of `kind` every `every`, on one replica.
    pub fn every(mut self, name: &str, kind: &str, payload: Value, every: Duration) -> Self {
        let secs = every.as_secs().clamp(1, i32::MAX as u64) as i32;
        self.schedules
            .push((name.to_owned(), kind.to_owned(), payload, secs));
        self
    }

    pub fn build(self) -> Runner {
        Runner {
            inner: Arc::new(Inner {
                db: self.db,
                options: self.options,
                handlers: self.handlers,
                schedules: self.schedules,
                wake: Notify::new(),
                tasks: TaskTracker::new(),
            }),
        }
    }
}

impl Runner {
    pub fn builder(db: Db, options: RunnerOptions) -> RunnerBuilder {
        RunnerBuilder {
            db,
            options,
            handlers: HashMap::new(),
            schedules: Vec::new(),
        }
    }

    /// Runs jobs until `shutdown`, then waits for running ones to finish.
    pub async fn run(self, shutdown: CancellationToken) {
        for (name, kind, payload, secs) in &self.inner.schedules {
            if let Err(error) = self
                .inner
                .db
                .jobs()
                .upsert_schedule(name, kind, payload.clone(), *secs)
                .await
            {
                tracing::error!(%error, schedule = %name, "could not register a schedule");
            }
        }
        let listener = tokio::spawn(self.clone().listen());
        let kinds: Vec<String> = self.inner.handlers.keys().cloned().collect();
        let slots = Arc::new(Semaphore::new(self.inner.options.concurrency.max(1)));
        let mut last_maintenance = tokio::time::Instant::now();
        loop {
            if shutdown.is_cancelled() {
                break;
            }
            if let Err(error) = self.inner.db.jobs().run_due_schedules().await {
                tracing::warn!(%error, "could not run schedules");
            }
            if last_maintenance.elapsed() >= Duration::from_secs(60) {
                last_maintenance = tokio::time::Instant::now();
                self.maintain().await;
            }
            let free = slots.available_permits();
            if free > 0 && !kinds.is_empty() {
                match self
                    .inner
                    .db
                    .jobs()
                    .claim(&self.inner.options.name, &kinds, free as i64)
                    .await
                {
                    Ok(jobs) => {
                        let claimed = jobs.len();
                        for job in jobs {
                            let Ok(permit) = slots.clone().acquire_owned().await else {
                                break;
                            };
                            let runner = self.clone();
                            self.inner.tasks.spawn(async move {
                                runner.execute(job).await;
                                drop(permit);
                                runner.inner.wake.notify_one();
                            });
                        }
                        // A full batch: there may be more right away.
                        if claimed == free {
                            continue;
                        }
                    }
                    Err(error) => tracing::warn!(%error, "could not claim jobs"),
                }
            }
            tokio::select! {
                () = self.inner.wake.notified() => {}
                () = tokio::time::sleep(self.inner.options.poll) => {}
                () = shutdown.cancelled() => {}
            }
        }
        listener.abort();
        self.inner.tasks.close();
        self.inner.tasks.wait().await;
    }

    async fn maintain(&self) {
        let jobs = self.inner.db.jobs();
        let stale = self
            .inner
            .options
            .stale_after
            .as_secs()
            .min(i32::MAX as u64) as i32;
        match jobs.requeue_stale(stale).await {
            Ok(0) => {}
            Ok(n) => tracing::warn!(jobs = n, "requeued jobs whose runner stopped"),
            Err(error) => tracing::warn!(%error, "could not requeue stale jobs"),
        }
        if let Err(error) = jobs.purge_finished(self.inner.options.keep_days).await {
            tracing::warn!(%error, "could not purge finished jobs");
        }
    }

    async fn listen(self) {
        loop {
            match PgListener::connect_with(self.inner.db.pool()).await {
                Ok(mut listener) => {
                    if listener.listen(JOBS_CHANNEL).await.is_ok() {
                        while listener.recv().await.is_ok() {
                            self.inner.wake.notify_one();
                        }
                    }
                }
                Err(error) => tracing::warn!(%error, "job listener could not connect"),
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }

    async fn execute(&self, job: Job) {
        let Some(handler) = self.inner.handlers.get(&job.kind).cloned() else {
            return;
        };
        let ctx = JobContext {
            id: job.id,
            payload: job.payload.clone(),
            attempt: job.attempts,
        };
        let outcome = handler(ctx).await;
        let jobs = self.inner.db.jobs();
        let recorded = match &outcome {
            Ok(()) => jobs.succeed(job.id).await.map(|()| JobState::Succeeded),
            Err(JobError::Retry(error)) => {
                let delay = backoff(&self.inner.options, job.attempts);
                let retry_at = OffsetDateTime::now_utc()
                    + time::Duration::try_from(delay).unwrap_or(time::Duration::MINUTE);
                jobs.fail(job.id, error, Some(retry_at)).await
            }
            Err(JobError::Fatal(error)) => jobs.fail(job.id, error, None).await,
        };
        match (recorded, outcome) {
            (Ok(JobState::Dead), Err(error)) => {
                tracing::error!(job = %job.id, kind = %job.kind, %error, "job failed for good");
            }
            (Ok(_), Err(error)) => {
                tracing::warn!(job = %job.id, kind = %job.kind, %error, attempt = job.attempts, "job failed; will retry");
            }
            (Ok(_), Ok(())) => {}
            (Err(error), _) => {
                tracing::error!(job = %job.id, %error, "could not record a job result");
            }
        }
    }
}

/// Queues a job; `None` when a job with the same unique key is waiting.
pub async fn enqueue(db: &Db, job: NewJob<'_>) -> Result<Option<uuid::Uuid>, texink_db::DbError> {
    db.jobs().enqueue(job).await
}
