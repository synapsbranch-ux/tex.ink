//! Starts queued compiles on this server's workers and records results.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use sqlx::postgres::PgListener;
use texink_contracts::worker::{JobResult, Outcome, ServerMessage};
use texink_db::Db;
use texink_db::compiles::{self, CompileState, Finish, StopRequest};
use texink_storage::Storage;
use time::OffsetDateTime;
use tokio::sync::{Notify, mpsc};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::fair::{Choice, Drr, choose_worker};
use crate::job;
use crate::registry::{Connected, Registry};

#[derive(Debug, Clone)]
pub struct SchedulerOptions {
    /// This server's internal URL; names it in `compiles.server_origin`.
    pub origin: String,
    /// Key workers present. Empty disables the worker socket.
    pub worker_key: String,
    /// Runs of one compile before it is given up on.
    pub max_attempts: i32,
    /// How long a compile waits for the busy worker that built its project
    /// last before going to another.
    pub affinity_wait: Duration,
    /// Safety net for missed notifications.
    pub tick: Duration,
    pub reap_interval: Duration,
    /// Running compiles this far past their time limit are requeued: their
    /// server or worker died.
    pub reap_grace_secs: i32,
}

impl SchedulerOptions {
    pub fn new(origin: String, worker_key: String) -> Self {
        Self {
            origin,
            worker_key,
            max_attempts: 3,
            affinity_wait: Duration::from_secs(3),
            tick: Duration::from_secs(2),
            reap_interval: Duration::from_secs(30),
            reap_grace_secs: 60,
        }
    }
}

#[derive(Clone)]
pub struct Scheduler {
    inner: Arc<Inner>,
}

struct Inner {
    db: Db,
    storage: Storage,
    options: SchedulerOptions,
    registry: Mutex<Registry>,
    drr: Mutex<Drr>,
    wake: Notify,
    shutdown: CancellationToken,
}

/// How often worker rows are refreshed for the admin console.
const HEARTBEAT: Duration = Duration::from_secs(20);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Scheduler {
    pub fn new(db: Db, storage: Storage, options: SchedulerOptions) -> Self {
        Self {
            inner: Arc::new(Inner {
                db,
                storage,
                options,
                registry: Mutex::new(Registry::default()),
                drr: Mutex::new(Drr::default()),
                wake: Notify::new(),
                shutdown: CancellationToken::new(),
            }),
        }
    }

    pub fn options(&self) -> &SchedulerOptions {
        &self.inner.options
    }

    pub(crate) fn is_shutting_down(&self) -> bool {
        self.inner.shutdown.is_cancelled()
    }

    /// Runs the dispatcher, the notification listener and the reaper until
    /// [`Scheduler::shutdown`].
    pub async fn run(self) {
        if let Err(error) = self
            .inner
            .db
            .admin()
            .workers_reset(&self.inner.options.origin)
            .await
        {
            tracing::warn!(%error, "could not clear this server's worker rows");
        }
        let listener = tokio::spawn(self.clone().listen());
        let reaper = tokio::spawn(self.clone().reap());
        let heartbeat = tokio::spawn(self.clone().heartbeat());
        let shutdown = self.inner.shutdown.clone();
        loop {
            self.dispatch().await;
            tokio::select! {
                () = self.inner.wake.notified() => {}
                () = tokio::time::sleep(self.inner.options.tick) => {}
                () = shutdown.cancelled() => break,
            }
        }
        listener.abort();
        reaper.abort();
        heartbeat.abort();
    }

    /// Keeps this server's rows in `compile_workers` current, so the admin
    /// console of any replica sees every connected worker and its load.
    async fn heartbeat(self) {
        let mut interval = tokio::time::interval(HEARTBEAT);
        loop {
            interval.tick().await;
            self.report_workers().await;
        }
    }

    async fn report_workers(&self) {
        let workers = lock(&self.inner.registry).presence();
        let admin = self.inner.db.admin();
        for (id, name, tier, slots, running, draining) in workers {
            let presence = texink_db::admin::WorkerPresence {
                id,
                name: &name,
                server_origin: &self.inner.options.origin,
                tier: &tier,
                slots: i32::try_from(slots).unwrap_or(i32::MAX),
                running: i32::try_from(running).unwrap_or(i32::MAX),
                draining,
            };
            if let Err(error) = admin.worker_seen(&presence).await {
                tracing::debug!(%error, "could not record a worker");
            }
        }
    }

    /// Stops scheduling, stops this server's jobs and puts them back in
    /// the queue for another server. Worker sockets close, and workers dial
    /// in again elsewhere.
    pub async fn shutdown(&self) {
        self.inner.shutdown.cancel();
        let jobs = {
            let mut registry = lock(&self.inner.registry);
            for job in registry.local_jobs() {
                registry.send_to_runner(job, ServerMessage::Stop { job_id: job });
            }
            registry.clear()
        };
        for job in jobs {
            self.requeue(job).await;
        }
        if let Err(error) = self
            .inner
            .db
            .admin()
            .workers_reset(&self.inner.options.origin)
            .await
        {
            tracing::debug!(%error, "could not clear this server's worker rows");
        }
    }

    fn wake(&self) {
        self.inner.wake.notify_one();
    }

    async fn listen(self) {
        loop {
            if let Err(error) = self.listen_once().await {
                tracing::warn!(%error, "compile listener failed; retrying");
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
            // Catch up on anything missed while disconnected.
            self.wake();
        }
    }

    async fn listen_once(&self) -> Result<(), sqlx::Error> {
        let mut listener = PgListener::connect_with(self.inner.db.pool()).await?;
        listener
            .listen_all([compiles::QUEUE_CHANNEL, compiles::STOP_CHANNEL])
            .await?;
        loop {
            let notification = listener.recv().await?;
            if notification.channel() == compiles::STOP_CHANNEL {
                if let Ok(stop) = serde_json::from_str::<StopRequest>(notification.payload())
                    && stop.server_origin == self.inner.options.origin
                {
                    lock(&self.inner.registry).send_to_runner(
                        stop.compile_id,
                        ServerMessage::Stop {
                            job_id: stop.compile_id,
                        },
                    );
                }
            } else {
                self.wake();
            }
        }
    }

    async fn reap(self) {
        let mut interval = tokio::time::interval(self.inner.options.reap_interval);
        loop {
            interval.tick().await;
            let stale = match self
                .inner
                .db
                .compiles()
                .stale(self.inner.options.reap_grace_secs)
                .await
            {
                Ok(stale) => stale,
                Err(error) => {
                    tracing::warn!(%error, "could not look for stale compiles");
                    continue;
                }
            };
            for id in stale {
                tracing::warn!(compile = %id, "compile overran its limit; requeueing");
                lock(&self.inner.registry).send_to_runner(id, ServerMessage::Stop { job_id: id });
                self.requeue(id).await;
            }
        }
    }

    /// Starts queued compiles while this server has free worker slots.
    async fn dispatch(&self) {
        for _ in 0..256 {
            if self.is_shutting_down() || !lock(&self.inner.registry).has_free_slot() {
                return;
            }
            let mut chosen: Option<Uuid> = None;
            let now = OffsetDateTime::now_utc();
            let claimed = self
                .inner
                .db
                .compiles()
                .claim(&self.inner.options.origin, |candidates| {
                    let registry = lock(&self.inner.registry);
                    let mut drr = lock(&self.inner.drr);
                    let pick_worker = |c: &compiles::Candidate| {
                        let waited = (now - c.queued_at).try_into().unwrap_or(Duration::ZERO);
                        choose_worker(
                            &registry.views(c.project_id),
                            c.affinity.as_deref(),
                            waited,
                            self.inner.options.affinity_wait,
                        )
                    };
                    let picked =
                        drr.pick(candidates, |c| matches!(pick_worker(c), Choice::Worker(_)))?;
                    let Choice::Worker(worker) = pick_worker(picked) else {
                        return None;
                    };
                    chosen = Some(worker);
                    Some((picked.id, registry.name(worker)?.to_owned()))
                })
                .await;
            let compile = match claimed {
                Ok(Some(compile)) => compile,
                Ok(None) => return,
                Err(error) => {
                    tracing::warn!(%error, "could not claim a compile");
                    return;
                }
            };
            if let Some(started) = compile.started_at {
                let wait = (started - compile.queued_at).as_seconds_f64().max(0.0);
                metrics::histogram!(texink_telemetry::names::QUEUE_WAIT).record(wait);
            }
            let Some(worker) = chosen else {
                self.requeue(compile.id).await;
                continue;
            };
            let job = match job::build(&self.inner.storage, &compile).await {
                Ok(job) => job,
                Err(error) => {
                    tracing::error!(%error, compile = %compile.id, "could not prepare a compile");
                    self.fail(compile.id, "the compile could not be prepared")
                        .await;
                    continue;
                }
            };
            let sent = lock(&self.inner.registry).assign(
                worker,
                compile.id,
                ServerMessage::Job(Box::new(job)),
            );
            if !sent {
                self.requeue(compile.id).await;
            } else {
                tracing::info!(compile = %compile.id, project = %compile.project_id,
                    attempt = compile.attempts, "compile started");
            }
        }
    }

    async fn requeue(&self, id: Uuid) {
        if let Err(error) = self
            .inner
            .db
            .compiles()
            .requeue(id, self.inner.options.max_attempts)
            .await
        {
            tracing::error!(%error, compile = %id, "could not requeue a compile");
        }
        self.wake();
    }

    async fn fail(&self, id: Uuid, detail: &str) {
        let result = self
            .inner
            .db
            .compiles()
            .finish(
                id,
                Finish {
                    state: CompileState::Errored,
                    duration_ms: 0,
                    pages: None,
                    produced: serde_json::json!({}),
                    entries: serde_json::json!([]),
                    detail: Some(detail),
                },
            )
            .await;
        if let Err(error) = result {
            tracing::error!(%error, compile = %id, "could not record a failed compile");
        }
    }

    /// Registers a worker that said hello; returns its connection id and
    /// the receiver of messages for it.
    pub(crate) fn connect(
        &self,
        name: String,
        tier: String,
        slots: u32,
        cached: Vec<Uuid>,
    ) -> (Uuid, mpsc::UnboundedReceiver<ServerMessage>) {
        let id = texink_contracts::new_id();
        let (tx, rx) = mpsc::unbounded_channel();
        lock(&self.inner.registry).add(
            id,
            Connected {
                name,
                tier,
                slots,
                running: Default::default(),
                cached: cached.into_iter().collect(),
                draining: false,
                tx,
            },
        );
        self.wake();
        let this = self.clone();
        tokio::spawn(async move { this.report_workers().await });
        (id, rx)
    }

    pub(crate) async fn disconnect(&self, worker: Uuid) {
        let jobs = lock(&self.inner.registry).remove(worker);
        if let Err(error) = self.inner.db.admin().worker_gone(worker).await {
            tracing::debug!(%error, "could not forget a worker");
        }
        for job in jobs {
            tracing::warn!(compile = %job, "worker left during a compile; requeueing");
            self.requeue(job).await;
        }
        self.wake();
    }

    pub(crate) async fn returned(&self, worker: Uuid, job_id: Uuid) {
        if lock(&self.inner.registry).release(worker, job_id, None) {
            self.requeue(job_id).await;
        }
    }

    pub(crate) async fn finished(&self, worker: Uuid, result: JobResult) {
        let compile = match self.inner.db.compiles().by_id(result.job_id).await {
            Ok(compile) => compile,
            Err(error) => {
                tracing::warn!(%error, compile = %result.job_id, "result for an unknown compile");
                lock(&self.inner.registry).release(worker, result.job_id, None);
                return;
            }
        };
        let (released, name) = {
            let mut registry = lock(&self.inner.registry);
            let name = registry.name(worker).map(str::to_owned);
            let released = registry.release(worker, result.job_id, Some(compile.project_id));
            (released, name)
        };
        if !released {
            tracing::warn!(compile = %result.job_id, "result from a worker not running the compile");
            return;
        }
        let state = job::state_of(result.outcome);
        let entries = job::entries(&self.inner.storage, &result).await;
        let produced = serde_json::to_value(&result.produced).unwrap_or_default();
        let detail = result
            .detail
            .as_deref()
            .filter(|_| result.outcome == Outcome::Error);
        let recorded = self
            .inner
            .db
            .compiles()
            .finish(
                result.job_id,
                Finish {
                    state,
                    duration_ms: result.duration_ms.min(i64::MAX as u64) as i64,
                    pages: result.pages.map(|p| p.min(i32::MAX as u32) as i32),
                    produced,
                    entries,
                    detail,
                },
            )
            .await;
        match recorded {
            Ok(Some(_)) => {}
            Ok(None) => {
                tracing::info!(compile = %result.job_id, "result for a compile no longer running")
            }
            Err(error) => {
                tracing::error!(%error, compile = %result.job_id, "could not record a result")
            }
        }
        let outcome = format!("{:?}", result.outcome).to_lowercase();
        metrics::histogram!(texink_telemetry::names::COMPILE_DURATION, "outcome" => outcome)
            .record(result.duration_ms as f64 / 1000.0);
        if matches!(result.outcome, Outcome::Success | Outcome::Failure)
            && let Some(name) = name
            && let Err(error) = self
                .inner
                .db
                .compiles()
                .set_affinity(compile.project_id, &name)
                .await
        {
            tracing::warn!(%error, "could not record compile affinity");
        }
        tracing::info!(compile = %result.job_id, outcome = ?result.outcome,
            duration_ms = result.duration_ms, "compile finished");
        self.wake();
    }
}
