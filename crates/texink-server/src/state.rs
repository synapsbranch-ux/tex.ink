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
    collab_tokens: texink_collab::CollabTokens,
    hub: texink_collab::Hub,
    scheduler: texink_compile::Scheduler,
    synctex: texink_api::routes::synctex::SynctexCache,
    ai: texink_ai::AiService,
    github: Option<texink_api::github::GitHubService>,
    zotero: Option<texink_api::zotero::ZoteroService>,
    print: Option<texink_api::print::PrintService>,
    billing: Option<texink_api::billing::BillingService>,
    mailer: texink_api::mail::Mailer,
    user_events: texink_api::notify::UserEvents,
    roles: BTreeSet<Role>,
    metrics: PrometheusHandle,
    shutting_down: AtomicBool,
    shutdown: tokio_util::sync::CancellationToken,
    tasks: TaskTracker,
}

impl AppState {
    pub fn new(
        config: Config,
        db: Db,
        auth: Authenticator,
        storage: texink_storage::Storage,
        secret: &[u8],
        roles: BTreeSet<Role>,
        metrics: PrometheusHandle,
    ) -> Self {
        Self::with_room_options(
            config,
            db,
            auth,
            storage,
            secret,
            roles,
            metrics,
            texink_collab::RoomOptions::default(),
        )
    }

    /// Like [`AppState::new`] with custom live-document tuning.
    #[allow(clippy::too_many_arguments)]
    pub fn with_room_options(
        config: Config,
        db: Db,
        auth: Authenticator,
        storage: texink_storage::Storage,
        secret: &[u8],
        roles: BTreeSet<Role>,
        metrics: PrometheusHandle,
        room_options: texink_collab::RoomOptions,
    ) -> Self {
        let hub = texink_collab::Hub::new(db.clone(), room_options, config.server.internal_url());
        let scheduler = texink_compile::Scheduler::new(
            db.clone(),
            storage.clone(),
            texink_compile::SchedulerOptions::new(
                config.server.internal_url(),
                config.compile.worker_key.clone(),
            ),
        );
        // Members' own AI keys are encrypted with a key of their own purpose.
        let ai_keys =
            texink_integrations::crypto::TokenCipher::derived(secret, "texink ai keys v1")
                .inspect_err(|error| tracing::error!(%error, "own AI keys are off: no key"))
                .ok();
        let ai =
            texink_ai::AiService::new(db.clone(), &config.ai, &config.server.public_url, ai_keys);
        let github = github_service(&config, secret);
        let zotero = zotero_service(&config, secret);
        let print = print_service(&config);
        let billing = billing_service(&config);
        let mailer = texink_api::mail::Mailer::new(&config.mail);
        Self {
            inner: Arc::new(Inner {
                ai,
                github,
                zotero,
                print,
                billing,
                mailer,
                user_events: texink_api::notify::UserEvents::new(),
                config,
                db,
                auth,
                limits: texink_api::RateLimiter::new(),
                storage,
                collab_tokens: texink_collab::CollabTokens::new(secret),
                hub,
                scheduler,
                synctex: Default::default(),
                roles,
                metrics,
                shutting_down: AtomicBool::new(false),
                shutdown: tokio_util::sync::CancellationToken::new(),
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

    pub fn collab_tokens(&self) -> &texink_collab::CollabTokens {
        &self.inner.collab_tokens
    }

    /// Live documents served by this process.
    pub fn hub(&self) -> &texink_collab::Hub {
        &self.inner.hub
    }

    /// Compile scheduler; it runs only with the compile role.
    pub fn scheduler(&self) -> &texink_compile::Scheduler {
        &self.inner.scheduler
    }

    pub fn ai(&self) -> &texink_ai::AiService {
        &self.inner.ai
    }

    pub fn mailer(&self) -> &texink_api::mail::Mailer {
        &self.inner.mailer
    }

    pub fn user_events(&self) -> &texink_api::notify::UserEvents {
        &self.inner.user_events
    }

    pub fn github(&self) -> Option<&texink_api::github::GitHubService> {
        self.inner.github.as_ref()
    }

    pub fn zotero(&self) -> Option<&texink_api::zotero::ZoteroService> {
        self.inner.zotero.as_ref()
    }

    pub fn print(&self) -> Option<&texink_api::print::PrintService> {
        self.inner.print.as_ref()
    }

    pub fn billing(&self) -> Option<&texink_api::billing::BillingService> {
        self.inner.billing.as_ref()
    }

    pub fn synctex(&self) -> &texink_api::routes::synctex::SynctexCache {
        &self.inner.synctex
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
        self.inner.shutdown.cancel();
    }

    /// Cancelled when shutdown begins.
    pub fn shutdown_token(&self) -> tokio_util::sync::CancellationToken {
        self.inner.shutdown.clone()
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

/// GitHub sync when `github.client_id` is set. Tokens are encrypted with a
/// key derived from the server secret.
fn github_service(config: &Config, secret: &[u8]) -> Option<texink_api::github::GitHubService> {
    use texink_integrations::crypto::TokenCipher;
    use texink_integrations::github::{GitHub, GitHubSettings};
    let gh = &config.github;
    if !gh.enabled() {
        return None;
    }
    let cipher = match TokenCipher::derived(secret, "texink integration tokens v1") {
        Ok(c) => c,
        Err(error) => {
            tracing::error!(%error, "GitHub sync is off: no token key");
            return None;
        }
    };
    let client = match GitHub::new(GitHubSettings {
        app_slug: gh.app_slug.clone(),
        client_id: gh.client_id.clone(),
        client_secret: gh.client_secret.clone(),
        api_url: gh.api_url.clone(),
        web_url: gh.web_url.clone(),
    }) {
        Ok(c) => c,
        Err(error) => {
            tracing::error!(%error, "GitHub sync is off");
            return None;
        }
    };
    let public_url = config.server.public_url.trim_end_matches('/').to_owned();
    Some(texink_api::github::GitHubService {
        client,
        cipher,
        webhook_secret: gh.webhook_secret.clone(),
        callback_url: format!("{public_url}/api/v1/integrations/github/callback"),
        public_url,
    })
}

/// Zotero when `zotero.client_key` is set. Keys are encrypted like GitHub
/// tokens.
fn zotero_service(config: &Config, secret: &[u8]) -> Option<texink_api::zotero::ZoteroService> {
    use texink_integrations::crypto::TokenCipher;
    use texink_integrations::zotero::{Zotero, ZoteroSettings};
    let z = &config.zotero;
    if !z.enabled() {
        return None;
    }
    let cipher = match TokenCipher::derived(secret, "texink integration tokens v1") {
        Ok(c) => c,
        Err(error) => {
            tracing::error!(%error, "Zotero is off: no token key");
            return None;
        }
    };
    let client = match Zotero::new(ZoteroSettings {
        client_key: z.client_key.clone(),
        client_secret: z.client_secret.clone(),
        api_url: z.api_url.clone(),
        web_url: z.web_url.clone(),
    }) {
        Ok(c) => c,
        Err(error) => {
            tracing::error!(%error, "Zotero is off");
            return None;
        }
    };
    let public_url = config.server.public_url.trim_end_matches('/').to_owned();
    Some(texink_api::zotero::ZoteroService {
        client,
        cipher,
        callback_url: format!("{public_url}/api/v1/integrations/zotero/callback"),
        public_url,
        refresh_secs: z.refresh_secs.clamp(300, 7 * 86_400) as i64,
    })
}

/// Paid plans when Stripe is set up.
fn billing_service(config: &Config) -> Option<texink_api::billing::BillingService> {
    let b = &config.billing;
    if !b.enabled() {
        return None;
    }
    let stripe = texink_billing::Stripe::new(&b.stripe_secret_key, &b.stripe_api_url)
        .inspect_err(|error| tracing::error!(%error, "paid plans are off"))
        .ok()?;
    Some(texink_api::billing::BillingService {
        stripe,
        webhook_secret: b.stripe_webhook_secret.clone(),
        prices: b.prices.clone(),
        currency: b.currency.to_ascii_lowercase(),
        grace_days: b.grace_days,
        lifetime_cap: i64::from(b.lifetime_cap),
        lifetime_refund_days: b.lifetime_refund_days,
    })
}

/// Printed copies when Lulu (`print.client_key`) and Stripe are set up.
fn print_service(config: &Config) -> Option<texink_api::print::PrintService> {
    use texink_integrations::lulu::{Lulu, LuluSettings};
    let p = &config.print;
    if !p.enabled() {
        return None;
    }
    if config.billing.stripe_secret_key.trim().is_empty() {
        tracing::warn!("printing is off: Stripe is not set up");
        return None;
    }
    let lulu = Lulu::new(LuluSettings {
        client_key: p.client_key.clone(),
        client_secret: p.client_secret.clone(),
        api_url: p.api_url.clone(),
    })
    .inspect_err(|error| tracing::error!(%error, "printing is off"))
    .ok()?;
    let stripe = texink_billing::Stripe::new(
        &config.billing.stripe_secret_key,
        &config.billing.stripe_api_url,
    )
    .inspect_err(|error| tracing::error!(%error, "printing is off"))
    .ok()?;
    Some(texink_api::print::PrintService {
        lulu: std::sync::Arc::new(lulu),
        stripe,
        webhook_secret: config.billing.stripe_webhook_secret.clone(),
        markup_percent: p.markup_percent.min(300),
        currency: p.currency.to_ascii_lowercase(),
        public_url: config.server.public_url.trim_end_matches('/').to_owned(),
    })
}
