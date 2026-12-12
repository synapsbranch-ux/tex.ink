use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use metrics_exporter_prometheus::PrometheusHandle;
use texink_auth::Authenticator;
use texink_config::Config;
use texink_db::Db;
use tokio_util::task::TaskTracker;

use crate::roles::Role;

/// State shared by every request handler and background task.
#[derive(Clone)]
pub struct AppState {
    inner: Arc<Inner>,
}

struct Inner {
    config: Config,
    db: Db,
    auth: Authenticator,
    limits: texink_api::RateLimiter,
    storage: texink_storage::Storage,
    roles: BTreeSet<Role>,
    metrics: PrometheusHandle,
    shutting_down: AtomicBool,
    tasks: TaskTracker,
}

impl AppState {
    pub fn new(
        config: Config,
        db: Db,
        auth: Authenticator,
        storage: texink_storage::Storage,
        roles: BTreeSet<Role>,
        metrics: PrometheusHandle,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                config,
                db,
                auth,
                limits: texink_api::RateLimiter::new(),
                storage,
                roles,
                metrics,
                shutting_down: AtomicBool::new(false),
                tasks: TaskTracker::new(),
            }),
        }
    }

    pub fn config(&self) -> &Config {
        &self.inner.config
    }

    pub fn db(&self) -> &Db {
        &self.inner.db
    }

    pub fn auth(&self) -> &Authenticator {
        &self.inner.auth
    }

    pub fn limits(&self) -> &texink_api::RateLimiter {
        &self.inner.limits
    }

    pub fn storage(&self) -> &texink_storage::Storage {
        &self.inner.storage
    }

    pub fn roles(&self) -> &BTreeSet<Role> {
        &self.inner.roles
    }

    pub fn runs(&self, role: Role) -> bool {
        self.inner.roles.contains(&role)
    }

    pub fn metrics(&self) -> &PrometheusHandle {
        &self.inner.metrics
    }

    pub fn is_shutting_down(&self) -> bool {
        self.inner.shutting_down.load(Ordering::Acquire)
    }

    pub fn begin_shutdown(&self) {
        self.inner.shutting_down.store(true, Ordering::Release);
    }

    /// Tracks a background task so shutdown waits for it.
    pub fn spawn<F>(&self, future: F)
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        self.inner.tasks.spawn(future);
    }

    /// Waits up to `grace` for tracked background tasks to finish.
    pub async fn drain(&self, grace: Duration) {
        self.inner.tasks.close();
        if tokio::time::timeout(grace, self.inner.tasks.wait())
            .await
            .is_err()
        {
            tracing::warn!("background tasks did not finish within the grace period");
        }
    }
}
