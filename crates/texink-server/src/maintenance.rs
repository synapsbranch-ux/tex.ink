//! Periodic housekeeping run by the `jobs` role: expired uploads,
//! orphaned blobs and old compile outputs. It is a scheduled job, so one
//! replica runs it at a time; an advisory lock also guards direct calls.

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
/// Days a deleted account's tombstone is kept.
const TOMBSTONE_DAYS: i32 = 7;
const LOCK_KEY: i64 = 0x7465_7869_6e6b_0001;

/// Job kind of the maintenance pass.
pub const KIND: &str = "maintenance.sweep";
/// Job kind of the automatic project versions.
pub const HISTORY_KIND: &str = "history.auto";
const HISTORY_INTERVAL: Duration = Duration::from_secs(60);
const HISTORY_BATCH: i64 = 200;
/// Job kind of the notification email digests.
pub const DIGEST_KIND: &str = "notifications.digest";
const DIGEST_INTERVAL: Duration = Duration::from_secs(60);
/// Job kind of the scheduled Zotero refreshes.
pub const ZOTERO_KIND: &str = "zotero.sync";
const ZOTERO_INTERVAL: Duration = Duration::from_secs(60);
const ZOTERO_BATCH: i64 = 20;
/// Job kind of print orders: retries and printer status checks.
pub const PRINT_KIND: &str = "print.poll";
const PRINT_INTERVAL: Duration = Duration::from_secs(300);
/// Ask the printer about orders with no news for this long.
const PRINT_QUIET_SECS: i64 = 1800;

/// Job kind that keeps team seat counts in step with Stripe.
pub const SEATS_KIND: &str = "billing.seats";
const SEATS_INTERVAL: Duration = Duration::from_secs(900);

/// Job kind that keeps the finance copy of Stripe current (and imports
/// the history the first time).
pub const FINANCE_KIND: &str = "finance.sync";
const FINANCE_INTERVAL: Duration = Duration::from_secs(900);

/// Job kind of the daily platform snapshot for the admin statistics.
pub const STATS_KIND: &str = "admin.snapshot";
const STATS_INTERVAL: Duration = Duration::from_secs(3600);
/// Job kind that tells open sessions when a scheduled banner starts or ends.
pub const BANNERS_KIND: &str = "banners.watch";
const BANNERS_INTERVAL: Duration = Duration::from_secs(30);
/// Job kind of the automatic lifecycle emails (welcome, trial ending, …).
pub const LIFECYCLE_KIND: &str = "crm.lifecycle";
const LIFECYCLE_INTERVAL: Duration = Duration::from_secs(600);
/// Job kind that sends queued campaign emails, a batch at a time.
pub const CAMPAIGNS_KIND: &str = "crm.campaigns";
const CAMPAIGNS_INTERVAL: Duration = Duration::from_secs(60);
/// Job kind that recomputes customers' health scores.
pub const PRIVACY_KIND: &str = "privacy.exports";
const PRIVACY_INTERVAL: Duration = Duration::from_secs(60);

pub const STATUS_KIND: &str = "status.checks";
const STATUS_INTERVAL: Duration = Duration::from_secs(300);

pub const HEALTH_KIND: &str = "crm.health";
const HEALTH_INTERVAL: Duration = Duration::from_secs(3600);

/// Starts the background job runner with every job this server handles.
pub fn spawn(state: AppState) {
    let runner_state = state.clone();
    let runner = texink_jobs::Runner::builder(
        state.db().clone(),
        texink_jobs::RunnerOptions::new(state.config().server.internal_url()),
    )
    .handle(KIND, move |_| {
        let state = runner_state.clone();
        async move {
            run_once(&state)
                .await
                .map(|_| ())
                .map_err(texink_jobs::JobError::retry)
        }
    })
    .every(KIND, KIND, serde_json::json!({}), INTERVAL)
    .handle(HISTORY_KIND, {
        let state = state.clone();
        move |_| {
            let state = state.clone();
            async move {
                texink_api::history::auto_save(state.db(), HISTORY_BATCH)
                    .await
                    .map(|_| ())
                    .map_err(|e| texink_jobs::JobError::retry(format!("{e:?}")))
            }
        }
    })
    .every(
        HISTORY_KIND,
        HISTORY_KIND,
        serde_json::json!({}),
        HISTORY_INTERVAL,
    )
    .handle(DIGEST_KIND, {
        let state = state.clone();
        move |_| {
            let state = state.clone();
            async move {
                let config = state.config();
                texink_api::notify::send_digests(
                    state.db(),
                    state.mailer(),
                    config.server.public_url.trim_end_matches('/'),
                    config.mail.digest_delay_secs,
                )
                .await
                .map(|_| ())
                .map_err(|e| texink_jobs::JobError::retry(format!("{e:?}")))
            }
        }
    })
    .every(
        DIGEST_KIND,
        DIGEST_KIND,
        serde_json::json!({}),
        DIGEST_INTERVAL,
    )
    .handle(ZOTERO_KIND, {
        let state = state.clone();
        move |_| {
            let state = state.clone();
            async move {
                let ctx = crate::http::api_context(&state);
                texink_api::zotero::sync_due(&ctx, ZOTERO_BATCH)
                    .await
                    .map(|_| ())
                    .map_err(|e| texink_jobs::JobError::retry(format!("{e:?}")))
            }
        }
    })
    .every(
        ZOTERO_KIND,
        ZOTERO_KIND,
        serde_json::json!({}),
        ZOTERO_INTERVAL,
    )
    .handle(PRINT_KIND, {
        let state = state.clone();
        move |_| {
            let state = state.clone();
            async move {
                let ctx = crate::http::api_context(&state);
                texink_api::print::poll(&ctx, PRINT_QUIET_SECS)
                    .await
                    .map(|_| ())
                    .map_err(|e| texink_jobs::JobError::retry(format!("{e:?}")))
            }
        }
    })
    .every(
        PRINT_KIND,
        PRINT_KIND,
        serde_json::json!({}),
        PRINT_INTERVAL,
    )
    .handle(SEATS_KIND, {
        let state = state.clone();
        move |_| {
            let state = state.clone();
            async move {
                let ctx = crate::http::api_context(&state);
                texink_api::billing::sync_seats(&ctx)
                    .await
                    .map(|_| ())
                    .map_err(|e| texink_jobs::JobError::retry(format!("{e:?}")))
            }
        }
    })
    .every(
        SEATS_KIND,
        SEATS_KIND,
        serde_json::json!({}),
        SEATS_INTERVAL,
    )
    .handle(FINANCE_KIND, {
        let state = state.clone();
        move |job| {
            let state = state.clone();
            async move {
                let ctx = crate::http::api_context(&state);
                let full = job.payload["full"].as_bool().unwrap_or(false);
                texink_api::finance::sync(&ctx, full)
                    .await
                    .map(|_| ())
                    .map_err(|e| texink_jobs::JobError::retry(e.to_string()))
            }
        }
    })
    .every(
        FINANCE_KIND,
        FINANCE_KIND,
        serde_json::json!({}),
        FINANCE_INTERVAL,
    )
    .handle(STATS_KIND, {
        let state = state.clone();
        move |_| {
            let state = state.clone();
            async move {
                state
                    .db()
                    .admin()
                    .snapshot()
                    .await
                    .map_err(|e| texink_jobs::JobError::retry(format!("{e:?}")))
            }
        }
    })
    .every(
        STATS_KIND,
        STATS_KIND,
        serde_json::json!({}),
        STATS_INTERVAL,
    )
    .handle(BANNERS_KIND, {
        let state = state.clone();
        move |_| {
            let state = state.clone();
            async move { watch_banners(&state).await }
        }
    })
    .every(
        BANNERS_KIND,
        BANNERS_KIND,
        serde_json::json!({}),
        BANNERS_INTERVAL,
    )
    .handle(LIFECYCLE_KIND, {
        let state = state.clone();
        move |_| {
            let state = state.clone();
            async move {
                let ctx = crate::http::api_context(&state);
                texink_api::crm::run_lifecycle(&ctx)
                    .await
                    .map(|_| ())
                    .map_err(|e| texink_jobs::JobError::retry(format!("{e:?}")))
            }
        }
    })
    .every(
        LIFECYCLE_KIND,
        LIFECYCLE_KIND,
        serde_json::json!({}),
        LIFECYCLE_INTERVAL,
    )
    .handle(CAMPAIGNS_KIND, {
        let state = state.clone();
        move |_| {
            let state = state.clone();
            async move {
                let ctx = crate::http::api_context(&state);
                texink_api::crm::send_campaigns(&ctx, texink_api::crm::CAMPAIGN_BATCH)
                    .await
                    .map(|_| ())
                    .map_err(|e| texink_jobs::JobError::retry(format!("{e:?}")))
            }
        }
    })
    .every(
        CAMPAIGNS_KIND,
        CAMPAIGNS_KIND,
        serde_json::json!({}),
        CAMPAIGNS_INTERVAL,
    )
    .handle(HEALTH_KIND, {
        let state = state.clone();
        move |_| {
            let state = state.clone();
            async move {
                let ctx = crate::http::api_context(&state);
                texink_api::crm::refresh_health(&ctx)
                    .await
                    .map(|_| ())
                    .map_err(|e| texink_jobs::JobError::retry(format!("{e:?}")))
            }
        }
    })
    .every(
        HEALTH_KIND,
        HEALTH_KIND,
        serde_json::json!({}),
        HEALTH_INTERVAL,
    )
    .handle(PRIVACY_KIND, {
        let state = state.clone();
        move |_| {
            let state = state.clone();
            async move {
                let ctx = crate::http::api_context(&state);
                texink_api::ops::build_exports(&ctx)
                    .await
                    .map_err(|e| texink_jobs::JobError::retry(format!("{e:?}")))?;
                texink_api::ops::sweep_exports(&ctx)
                    .await
                    .map(|_| ())
                    .map_err(|e| texink_jobs::JobError::retry(format!("{e:?}")))
            }
        }
    })
    .every(
        PRIVACY_KIND,
        PRIVACY_KIND,
        serde_json::json!({}),
        PRIVACY_INTERVAL,
    )
    .handle(STATUS_KIND, {
        let state = state.clone();
        let http = reqwest::Client::new();
        move |_| {
            let state = state.clone();
            let http = http.clone();
            async move {
                let ctx = crate::http::api_context(&state);
                texink_api::ops::run_checks(&ctx, &http)
                    .await
                    .map_err(|e| texink_jobs::JobError::retry(format!("{e:?}")))
            }
        }
    })
    .every(
        STATUS_KIND,
        STATUS_KIND,
        serde_json::json!({}),
        STATUS_INTERVAL,
    )
    .build();
    let shutdown = state.shutdown_token();
    state.spawn(runner.run(shutdown));
}

/// Announces a banner change when a scheduled banner started or one ended
/// since the last run, so every open session refreshes its banners.
async fn watch_banners(state: &AppState) -> Result<(), texink_jobs::JobError> {
    let window = BANNERS_INTERVAL.as_secs_f64() + 5.0;
    let changed = state
        .db()
        .admin()
        .banners_changed(window)
        .await
        .map_err(|e| texink_jobs::JobError::retry(format!("{e:?}")))?;
    if changed {
        state
            .db()
            .notifications()
            .announce(None, &serde_json::json!({ "type": "banner" }))
            .await
            .map_err(|e| texink_jobs::JobError::retry(format!("{e:?}")))?;
    }
    Ok(())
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
    // Access tokens live minutes; a week of tombstones is ample.
    state.db().users().purge_tombstones(TOMBSTONE_DAYS).await?;
    // Expired GitHub sign-ins and webhook deliveries past GitHub's retries.
    state.db().github().purge().await?;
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
