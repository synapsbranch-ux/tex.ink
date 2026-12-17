//! Running the product from the console: product analytics, feature flags,
//! maintenance mode, background jobs, abuse and fraud, privacy (GDPR)
//! requests and the status page. Changes go to the audit log.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::json;
use texink_api::ops::{MaintenanceState, StatusPage};
use texink_api::{ApiContext, CurrentUser};
use texink_contracts::{ApiError, ErrorCode};
use texink_db::admin::Page;
use texink_db::ops::{
    ActiveDay, Adoption, BlockedDomain, CompileSummary, DeadJob, DomainBurst, FeatureFlag,
    FlagOverride, FlagRules, FraudWarning, Funnel, HeavyUser, Incident, JobKind, NewIncident,
    PrivacyRequest, ProblemCount, SignupCohort, SuspectSignup,
};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::{PER_PAGE, admin, bad, offset, record};

pub fn router() -> Router<ApiContext> {
    Router::new()
        .route("/admin/ops/summary", get(summary))
        .route("/admin/product", get(product))
        .route("/admin/flags", get(list_flags).post(create_flag))
        .route("/admin/flags/{key}", put(update_flag).delete(delete_flag))
        .route(
            "/admin/flags/{key}/overrides",
            get(list_overrides).post(set_override),
        )
        .route(
            "/admin/flags/{key}/overrides/{user_id}",
            delete(remove_override),
        )
        .route("/admin/settings", get(settings))
        .route("/admin/settings/maintenance", put(set_maintenance))
        .route("/admin/settings/signups", put(set_signups))
        .route("/admin/jobs", get(jobs))
        .route("/admin/jobs/{id}/retry", post(retry_job))
        .route("/admin/jobs/dead/clear", post(clear_dead_jobs))
        .route("/admin/abuse", get(abuse))
        .route("/admin/abuse/blocked-domains", post(block_domain))
        .route(
            "/admin/abuse/blocked-domains/{domain}",
            delete(unblock_domain),
        )
        .route("/admin/privacy", get(privacy).post(create_privacy))
        .route("/admin/privacy/{id}/erase", post(erase_account))
        .route("/admin/privacy/{id}/cancel", post(cancel_privacy))
        .route("/admin/privacy/{id}/retry", post(retry_privacy))
        .route("/admin/privacy/{id}/download", get(download_privacy))
        .route("/admin/status", get(status))
        .route("/admin/status/incidents", post(create_incident))
        .route("/admin/status/incidents/{id}", delete(delete_incident))
        .route(
            "/admin/status/incidents/{id}/updates",
            post(update_incident),
        )
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct DaysQuery {
    /// Window in days (default 30, at most 365).
    pub days: Option<i32>,
}

fn days(q: &DaysQuery) -> i32 {
    q.days.unwrap_or(30).clamp(1, 365)
}

// --- summary for Today ------------------------------------------------------------

/// What needs attention in operations.
#[derive(Debug, Serialize, ToSchema)]
pub struct OpsSummary {
    pub privacy_open: i64,
    /// Privacy requests past their legal deadline.
    pub privacy_overdue: i64,
    pub dead_jobs: i64,
    /// Fraud warnings Stripe says can still be acted on (last 30 days).
    pub fraud_warnings: i64,
    pub active_incidents: i64,
    pub maintenance: bool,
}

#[utoipa::path(get, operation_id = "admin_ops_summary", path = "/api/v1/admin/ops/summary", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = OpsSummary)))]
pub async fn summary(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<OpsSummary>, ApiError> {
    admin(&principal)?;
    let ops = ctx.db.ops();
    let (privacy_open, privacy_overdue) = ops.privacy_counts().await?;
    let dead_jobs = ops.job_kinds().await?.iter().map(|k| k.dead).sum();
    let month_ago = time::OffsetDateTime::now_utc() - time::Duration::days(30);
    let fraud_warnings = ops
        .fraud_warnings(200)
        .await?
        .iter()
        .filter(|f| f.actionable && f.created_at > month_ago)
        .count() as i64;
    let active_incidents = ops
        .incidents(90)
        .await?
        .iter()
        .filter(|i| i.resolved_at.is_none())
        .count() as i64;
    Ok(Json(OpsSummary {
        privacy_open,
        privacy_overdue,
        dead_jobs,
        fraud_warnings,
        active_incidents,
        maintenance: ctx.auth.maintenance().await.is_some(),
    }))
}

// --- product analytics ------------------------------------------------------------

/// How people use the product.
#[derive(Debug, Serialize, ToSchema)]
pub struct ProductReport {
    pub days: i32,
    /// People who signed up in the window and how far they got.
    pub funnel: Funnel,
    /// Daily, weekly and monthly active people, per day of the window.
    pub active: Vec<ActiveDay>,
    /// Weekly sign-up cohorts and how many came back.
    pub cohorts: Vec<SignupCohort>,
    /// People active in the window.
    pub active_users: i64,
    /// Of them, how many used each feature.
    pub adoption: Vec<Adoption>,
    pub compiles: CompileSummary,
    /// Most frequent LaTeX errors.
    pub top_errors: Vec<ProblemCount>,
    /// Packages and files most often missing.
    pub missing_files: Vec<ProblemCount>,
}

#[utoipa::path(get, operation_id = "admin_product", path = "/api/v1/admin/product", tag = "admin", security(("bearer" = [])),
    params(DaysQuery), responses((status = 200, body = ProductReport)))]
pub async fn product(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Query(q): Query<DaysQuery>,
) -> Result<Json<ProductReport>, ApiError> {
    admin(&principal)?;
    let days = days(&q);
    let ops = ctx.db.ops();
    let (active_users, adoption) = ops.adoption(days).await?;
    Ok(Json(ProductReport {
        days,
        funnel: ops.funnel(days).await?,
        active: ops.active_days(days.min(90)).await?,
        cohorts: ops.cohorts(8).await?,
        active_users,
        adoption,
        compiles: ops.compile_summary(days).await?,
        top_errors: ops.top_errors(days).await?,
        missing_files: ops.missing_files(days).await?,
    }))
}

// --- feature flags ------------------------------------------------------------------

fn checked_key(key: &str) -> Result<String, ApiError> {
    let key = key.trim().to_ascii_lowercase();
    let ok = key.len() >= 2
        && key.len() <= 63
        && key.starts_with(|c: char| c.is_ascii_lowercase())
        && key
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "_.-".contains(c));
    if ok {
        Ok(key)
    } else {
        Err(bad(
            "a flag key is 2 to 63 lowercase letters, digits, dots, dashes or underscores",
        ))
    }
}

fn checked_rules(mut rules: FlagRules) -> Result<FlagRules, ApiError> {
    rules.description = rules.description.trim().to_owned();
    if rules.description.chars().count() > 500 {
        return Err(bad("the description is too long"));
    }
    if !(0..=100).contains(&rules.percent) {
        return Err(bad("the share is 0 to 100 percent"));
    }
    if rules.plans.len() > 20 || rules.plans.iter().any(|p| p.is_empty() || p.len() > 40) {
        return Err(bad("check the plans"));
    }
    Ok(rules)
}

#[utoipa::path(get, operation_id = "admin_flags", path = "/api/v1/admin/flags", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = Vec<FeatureFlag>)))]
pub async fn list_flags(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<Vec<FeatureFlag>>, ApiError> {
    admin(&principal)?;
    Ok(Json(ctx.db.ops().flags().await?))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewFlag {
    pub key: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub everyone: bool,
    #[serde(default)]
    pub percent: i16,
    #[serde(default)]
    pub plans: Vec<String>,
}

async fn flag_or_404(ctx: &ApiContext, key: &str) -> Result<FeatureFlag, ApiError> {
    ctx.db
        .ops()
        .flag(key)
        .await?
        .ok_or_else(|| ApiError::not_found("feature flag"))
}

#[utoipa::path(post, operation_id = "admin_create_flag", path = "/api/v1/admin/flags", tag = "admin", security(("bearer" = [])),
    request_body = NewFlag, responses((status = 201, body = FeatureFlag), (status = 409, body = texink_contracts::ErrorBody)))]
pub async fn create_flag(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Json(input): Json<NewFlag>,
) -> Result<(StatusCode, Json<FeatureFlag>), ApiError> {
    admin(&principal)?;
    let key = checked_key(&input.key)?;
    let rules = checked_rules(FlagRules {
        description: input.description,
        everyone: input.everyone,
        percent: input.percent,
        plans: input.plans,
    })?;
    if !ctx.db.ops().create_flag(&key, &rules).await? {
        return Err(ApiError::new(
            ErrorCode::Conflict,
            "a flag with this key exists",
        ));
    }
    record(
        &ctx,
        &principal,
        "flag.create",
        "flag",
        &key,
        &key,
        json!({ "everyone": rules.everyone, "percent": rules.percent, "plans": rules.plans }),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(flag_or_404(&ctx, &key).await?)))
}

#[utoipa::path(put, operation_id = "admin_update_flag", path = "/api/v1/admin/flags/{key}", tag = "admin", security(("bearer" = [])),
    params(("key" = String, Path)), request_body = FlagRules, responses((status = 200, body = FeatureFlag)))]
pub async fn update_flag(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(key): Path<String>,
    Json(rules): Json<FlagRules>,
) -> Result<Json<FeatureFlag>, ApiError> {
    admin(&principal)?;
    let rules = checked_rules(rules)?;
    if !ctx.db.ops().update_flag(&key, &rules).await? {
        return Err(ApiError::not_found("feature flag"));
    }
    record(
        &ctx,
        &principal,
        "flag.update",
        "flag",
        &key,
        &key,
        json!({ "everyone": rules.everyone, "percent": rules.percent, "plans": rules.plans }),
    )
    .await?;
    Ok(Json(flag_or_404(&ctx, &key).await?))
}

#[utoipa::path(delete, operation_id = "admin_delete_flag", path = "/api/v1/admin/flags/{key}", tag = "admin", security(("bearer" = [])),
    params(("key" = String, Path)), responses((status = 204)))]
pub async fn delete_flag(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(key): Path<String>,
) -> Result<StatusCode, ApiError> {
    admin(&principal)?;
    if !ctx.db.ops().delete_flag(&key).await? {
        return Err(ApiError::not_found("feature flag"));
    }
    record(
        &ctx,
        &principal,
        "flag.delete",
        "flag",
        &key,
        &key,
        json!({}),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(get, operation_id = "admin_flag_overrides", path = "/api/v1/admin/flags/{key}/overrides", tag = "admin", security(("bearer" = [])),
    params(("key" = String, Path)), responses((status = 200, body = Vec<FlagOverride>)))]
pub async fn list_overrides(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(key): Path<String>,
) -> Result<Json<Vec<FlagOverride>>, ApiError> {
    admin(&principal)?;
    flag_or_404(&ctx, &key).await?;
    Ok(Json(ctx.db.ops().flag_overrides(&key).await?))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct OverrideInput {
    /// The account's email address.
    pub email: String,
    /// Forced on (true) or off (false).
    pub enabled: bool,
}

#[utoipa::path(post, operation_id = "admin_set_flag_override", path = "/api/v1/admin/flags/{key}/overrides", tag = "admin", security(("bearer" = [])),
    params(("key" = String, Path)), request_body = OverrideInput,
    responses((status = 200, body = Vec<FlagOverride>), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn set_override(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(key): Path<String>,
    Json(input): Json<OverrideInput>,
) -> Result<Json<Vec<FlagOverride>>, ApiError> {
    admin(&principal)?;
    flag_or_404(&ctx, &key).await?;
    let user = ctx
        .db
        .users()
        .by_email(input.email.trim())
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| ApiError::not_found("account with this email"))?;
    ctx.db
        .ops()
        .set_flag_override(&key, user.id, input.enabled)
        .await?;
    record(
        &ctx,
        &principal,
        "flag.override",
        "flag",
        &key,
        &key,
        json!({ "user_id": user.id, "email": user.email, "enabled": input.enabled }),
    )
    .await?;
    Ok(Json(ctx.db.ops().flag_overrides(&key).await?))
}

#[utoipa::path(delete, operation_id = "admin_remove_flag_override", path = "/api/v1/admin/flags/{key}/overrides/{user_id}", tag = "admin", security(("bearer" = [])),
    params(("key" = String, Path), ("user_id" = Uuid, Path)), responses((status = 204)))]
pub async fn remove_override(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((key, user)): Path<(String, Uuid)>,
) -> Result<StatusCode, ApiError> {
    admin(&principal)?;
    if !ctx.db.ops().remove_flag_override(&key, user).await? {
        return Err(ApiError::not_found("exception"));
    }
    record(
        &ctx,
        &principal,
        "flag.override_remove",
        "flag",
        &key,
        &key,
        json!({ "user_id": user }),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

// --- settings ---------------------------------------------------------------------

/// Switches for the whole service.
#[derive(Debug, Serialize, ToSchema)]
pub struct OpsSettings {
    pub maintenance: MaintenanceState,
    /// Refuse sign-ups from disposable email providers.
    pub block_disposable: bool,
}

async fn block_disposable(ctx: &ApiContext) -> Result<bool, ApiError> {
    Ok(ctx
        .db
        .ops()
        .setting(texink_auth::SIGNUPS_KEY)
        .await?
        .and_then(|v| v["block_disposable"].as_bool())
        .unwrap_or(false))
}

async fn current_settings(ctx: &ApiContext) -> Result<OpsSettings, ApiError> {
    Ok(OpsSettings {
        maintenance: texink_api::ops::maintenance_state(ctx).await?,
        block_disposable: block_disposable(ctx).await?,
    })
}

#[utoipa::path(get, operation_id = "admin_settings", path = "/api/v1/admin/settings", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = OpsSettings)))]
pub async fn settings(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<OpsSettings>, ApiError> {
    admin(&principal)?;
    Ok(Json(current_settings(&ctx).await?))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MaintenanceInput {
    pub enabled: bool,
    /// Shown to everyone in a banner; a default when empty.
    #[serde(default)]
    pub message: String,
}

#[utoipa::path(put, operation_id = "admin_set_maintenance", path = "/api/v1/admin/settings/maintenance", tag = "admin", security(("bearer" = [])),
    request_body = MaintenanceInput, responses((status = 200, body = OpsSettings)))]
pub async fn set_maintenance(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Json(input): Json<MaintenanceInput>,
) -> Result<Json<OpsSettings>, ApiError> {
    admin(&principal)?;
    if input.message.chars().count() > 300 {
        return Err(bad("the message is at most 300 characters"));
    }
    let state = texink_api::ops::set_maintenance(
        &ctx,
        input.enabled,
        &input.message,
        principal.user_id(),
        &principal.user.email,
    )
    .await?;
    record(
        &ctx,
        &principal,
        if input.enabled {
            "maintenance.on"
        } else {
            "maintenance.off"
        },
        "setting",
        "maintenance",
        "Maintenance mode",
        json!({ "message": state.message }),
    )
    .await?;
    Ok(Json(current_settings(&ctx).await?))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SignupsInput {
    pub block_disposable: bool,
}

#[utoipa::path(put, operation_id = "admin_set_signups", path = "/api/v1/admin/settings/signups", tag = "admin", security(("bearer" = [])),
    request_body = SignupsInput, responses((status = 200, body = OpsSettings)))]
pub async fn set_signups(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Json(input): Json<SignupsInput>,
) -> Result<Json<OpsSettings>, ApiError> {
    admin(&principal)?;
    ctx.db
        .ops()
        .set_setting(
            texink_auth::SIGNUPS_KEY,
            &json!({ "block_disposable": input.block_disposable }),
            Some(principal.user_id()),
        )
        .await?;
    record(
        &ctx,
        &principal,
        "signups.update",
        "setting",
        "signups",
        "Sign-up rules",
        json!({ "block_disposable": input.block_disposable }),
    )
    .await?;
    Ok(Json(current_settings(&ctx).await?))
}

// --- jobs -------------------------------------------------------------------------

/// Background work.
#[derive(Debug, Serialize, ToSchema)]
pub struct JobsReport {
    pub kinds: Vec<JobKind>,
    /// Jobs that failed every attempt, newest first.
    pub dead: Vec<DeadJob>,
}

#[utoipa::path(get, operation_id = "admin_jobs", path = "/api/v1/admin/jobs", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = JobsReport)))]
pub async fn jobs(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<JobsReport>, ApiError> {
    admin(&principal)?;
    let ops = ctx.db.ops();
    Ok(Json(JobsReport {
        kinds: ops.job_kinds().await?,
        dead: ops.dead_jobs(100).await?,
    }))
}

#[utoipa::path(post, operation_id = "admin_retry_job", path = "/api/v1/admin/jobs/{id}/retry", tag = "admin", security(("bearer" = [])),
    params(("id" = Uuid, Path)), responses((status = 204), (status = 409, body = texink_contracts::ErrorBody)))]
pub async fn retry_job(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    admin(&principal)?;
    if !ctx.db.ops().retry_job(id).await? {
        return Err(ApiError::new(
            ErrorCode::Conflict,
            "this job cannot be retried (gone, or the same job is already queued)",
        ));
    }
    record(
        &ctx,
        &principal,
        "job.retry",
        "job",
        id,
        id.to_string(),
        json!({}),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Cleared {
    pub cleared: u64,
}

#[utoipa::path(post, operation_id = "admin_clear_dead_jobs", path = "/api/v1/admin/jobs/dead/clear", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = Cleared)))]
pub async fn clear_dead_jobs(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<Cleared>, ApiError> {
    admin(&principal)?;
    let cleared = ctx.db.ops().clear_dead_jobs().await?;
    record(
        &ctx,
        &principal,
        "job.clear_dead",
        "job",
        "dead",
        "Failed jobs",
        json!({ "cleared": cleared }),
    )
    .await?;
    Ok(Json(Cleared { cleared }))
}

// --- abuse ------------------------------------------------------------------------

/// Signs of abuse and fraud.
#[derive(Debug, Serialize, ToSchema)]
pub struct AbuseReport {
    /// Sign-ups in the last 30 days from disposable or blocked domains.
    pub suspect_signups: Vec<SuspectSignup>,
    /// Domains with many sign-ups in the last 24 hours (common providers
    /// left out).
    pub signup_bursts: Vec<DomainBurst>,
    /// Most compile time in the last 24 hours.
    pub heavy_compilers: Vec<HeavyUser>,
    /// Most AI cost in the last 24 hours.
    pub heavy_ai: Vec<HeavyUser>,
    /// Many projects created in the last 24 hours.
    pub project_bursts: Vec<HeavyUser>,
    /// Stripe Radar early fraud warnings.
    pub fraud_warnings: Vec<FraudWarning>,
    pub blocked_domains: Vec<BlockedDomain>,
    pub block_disposable: bool,
}

#[utoipa::path(get, operation_id = "admin_abuse", path = "/api/v1/admin/abuse", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = AbuseReport)))]
pub async fn abuse(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<AbuseReport>, ApiError> {
    admin(&principal)?;
    let ops = ctx.db.ops();
    Ok(Json(AbuseReport {
        suspect_signups: ops.suspect_signups(30).await?,
        signup_bursts: ops.signup_bursts(24, 5).await?,
        heavy_compilers: ops.heavy_compilers(24).await?,
        heavy_ai: ops.heavy_ai(24).await?,
        project_bursts: ops.project_bursts(24, 20).await?,
        fraud_warnings: ops.fraud_warnings(50).await?,
        blocked_domains: ops.blocked_domains().await?,
        block_disposable: block_disposable(&ctx).await?,
    }))
}

fn checked_domain(domain: &str) -> Result<String, ApiError> {
    let domain = domain
        .trim()
        .trim_start_matches('@')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    let ok = domain.len() <= 253
        && domain.contains('.')
        && domain
            .split('.')
            .all(|l| !l.is_empty() && l.len() <= 63 && !l.starts_with('-') && !l.ends_with('-'))
        && domain
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.');
    if ok {
        Ok(domain)
    } else {
        Err(bad("give a domain such as example.com"))
    }
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct BlockDomainInput {
    pub domain: String,
    #[serde(default)]
    pub reason: String,
}

#[utoipa::path(post, operation_id = "admin_block_domain", path = "/api/v1/admin/abuse/blocked-domains", tag = "admin", security(("bearer" = [])),
    request_body = BlockDomainInput, responses((status = 200, body = Vec<BlockedDomain>)))]
pub async fn block_domain(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Json(input): Json<BlockDomainInput>,
) -> Result<Json<Vec<BlockedDomain>>, ApiError> {
    admin(&principal)?;
    let domain = checked_domain(&input.domain)?;
    if texink_db::ops::COMMON_DOMAINS.contains(&domain.as_str()) {
        return Err(bad("this provider is used by many real people"));
    }
    let reason = input.reason.trim();
    if reason.chars().count() > 300 {
        return Err(bad("the reason is at most 300 characters"));
    }
    ctx.db
        .ops()
        .block_domain(&domain, reason, principal.user_id())
        .await?;
    record(
        &ctx,
        &principal,
        "domain.block",
        "domain",
        &domain,
        &domain,
        json!({ "reason": reason }),
    )
    .await?;
    Ok(Json(ctx.db.ops().blocked_domains().await?))
}

#[utoipa::path(delete, operation_id = "admin_unblock_domain", path = "/api/v1/admin/abuse/blocked-domains/{domain}", tag = "admin", security(("bearer" = [])),
    params(("domain" = String, Path)), responses((status = 200, body = Vec<BlockedDomain>)))]
pub async fn unblock_domain(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(domain): Path<String>,
) -> Result<Json<Vec<BlockedDomain>>, ApiError> {
    admin(&principal)?;
    let domain = domain.to_ascii_lowercase();
    if !ctx.db.ops().unblock_domain(&domain).await? {
        return Err(ApiError::not_found("blocked domain"));
    }
    record(
        &ctx,
        &principal,
        "domain.unblock",
        "domain",
        &domain,
        &domain,
        json!({}),
    )
    .await?;
    Ok(Json(ctx.db.ops().blocked_domains().await?))
}

// --- privacy requests -------------------------------------------------------------

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PrivacyQuery {
    /// Only requests still to answer.
    pub open: Option<bool>,
    pub page: Option<i64>,
}

/// Privacy requests and how many are due.
#[derive(Debug, Serialize, ToSchema)]
pub struct PrivacyList {
    pub open: i64,
    pub overdue: i64,
    pub requests: Page<PrivacyRequest>,
}

#[utoipa::path(get, operation_id = "admin_privacy", path = "/api/v1/admin/privacy", tag = "admin", security(("bearer" = [])),
    params(PrivacyQuery), responses((status = 200, body = PrivacyList)))]
pub async fn privacy(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Query(q): Query<PrivacyQuery>,
) -> Result<Json<PrivacyList>, ApiError> {
    admin(&principal)?;
    let ops = ctx.db.ops();
    let (open, overdue) = ops.privacy_counts().await?;
    let requests = ops
        .privacy_requests(q.open.unwrap_or(false), offset(q.page), PER_PAGE)
        .await?;
    Ok(Json(PrivacyList {
        open,
        overdue,
        requests,
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewPrivacyRequest {
    pub email: String,
    /// `export` or `deletion`.
    pub kind: String,
    /// How the request came in (email, letter…).
    #[serde(default)]
    pub note: String,
}

#[utoipa::path(post, operation_id = "admin_create_privacy", path = "/api/v1/admin/privacy", tag = "admin", security(("bearer" = [])),
    request_body = NewPrivacyRequest, responses((status = 201, body = PrivacyRequest)))]
pub async fn create_privacy(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Json(input): Json<NewPrivacyRequest>,
) -> Result<(StatusCode, Json<PrivacyRequest>), ApiError> {
    admin(&principal)?;
    if !["export", "deletion"].contains(&input.kind.as_str()) {
        return Err(bad("the kind is export or deletion"));
    }
    let email = input.email.trim();
    if !email.contains('@') || email.len() > 320 {
        return Err(bad("give the person's email address"));
    }
    if input.note.chars().count() > 2000 {
        return Err(bad("the note is too long"));
    }
    let user = ctx.db.users().by_email(email).await?.into_iter().next();
    if user.is_none() && input.kind == "export" {
        return Err(ApiError::not_found("account with this email"));
    }
    let request = ctx
        .db
        .ops()
        .create_privacy_request(
            user.as_ref().map(|u| u.id),
            user.as_ref().map_or(email, |u| u.email.as_str()),
            &input.kind,
            "admin",
            input.note.trim(),
            Some(principal.user_id()),
        )
        .await?;
    record(
        &ctx,
        &principal,
        "privacy.create",
        "privacy_request",
        request.id,
        &request.email,
        json!({ "kind": request.kind }),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(request)))
}

async fn request_or_404(ctx: &ApiContext, id: Uuid) -> Result<PrivacyRequest, ApiError> {
    ctx.db
        .ops()
        .privacy_request(id)
        .await?
        .ok_or_else(|| ApiError::not_found("privacy request"))
}

fn still_open(r: &PrivacyRequest) -> Result<(), ApiError> {
    if matches!(r.status.as_str(), "open" | "failed") {
        Ok(())
    } else {
        Err(ApiError::new(
            ErrorCode::Conflict,
            "this request is not open",
        ))
    }
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EraseInput {
    /// The account's email address, typed again.
    pub confirm_email: String,
}

/// Erases the account of a deletion request, with the projects it owns.
#[utoipa::path(post, operation_id = "admin_erase_account", path = "/api/v1/admin/privacy/{id}/erase", tag = "admin", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = EraseInput, responses((status = 200, body = PrivacyRequest)))]
pub async fn erase_account(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(input): Json<EraseInput>,
) -> Result<Json<PrivacyRequest>, ApiError> {
    admin(&principal)?;
    let request = request_or_404(&ctx, id).await?;
    still_open(&request)?;
    if request.kind != "deletion" {
        return Err(bad("this is not a deletion request"));
    }
    if !input
        .confirm_email
        .trim()
        .eq_ignore_ascii_case(request.email.trim())
    {
        return Err(bad("the email does not match the request"));
    }
    let mut projects = 0;
    if let Some(user) = request.user_id {
        if user == principal.user_id() {
            return Err(bad("you cannot erase your own account here"));
        }
        projects = texink_api::ops::delete_account(&ctx, user).await?;
    }
    ctx.db.ops().set_privacy_status(id, "done", None).await?;
    record(
        &ctx,
        &principal,
        "privacy.erase",
        "privacy_request",
        id,
        &request.email,
        json!({ "user_id": request.user_id, "projects": projects }),
    )
    .await?;
    Ok(Json(request_or_404(&ctx, id).await?))
}

#[utoipa::path(post, operation_id = "admin_cancel_privacy", path = "/api/v1/admin/privacy/{id}/cancel", tag = "admin", security(("bearer" = [])),
    params(("id" = Uuid, Path)), responses((status = 200, body = PrivacyRequest)))]
pub async fn cancel_privacy(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<PrivacyRequest>, ApiError> {
    admin(&principal)?;
    let request = request_or_404(&ctx, id).await?;
    still_open(&request)?;
    ctx.db
        .ops()
        .set_privacy_status(id, "canceled", None)
        .await?;
    record(
        &ctx,
        &principal,
        "privacy.cancel",
        "privacy_request",
        id,
        &request.email,
        json!({ "kind": request.kind }),
    )
    .await?;
    Ok(Json(request_or_404(&ctx, id).await?))
}

/// Builds a failed export again.
#[utoipa::path(post, operation_id = "admin_retry_privacy", path = "/api/v1/admin/privacy/{id}/retry", tag = "admin", security(("bearer" = [])),
    params(("id" = Uuid, Path)), responses((status = 200, body = PrivacyRequest)))]
pub async fn retry_privacy(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<PrivacyRequest>, ApiError> {
    admin(&principal)?;
    let request = request_or_404(&ctx, id).await?;
    if request.kind != "export" || request.status != "failed" {
        return Err(ApiError::new(
            ErrorCode::Conflict,
            "only a failed export can be built again",
        ));
    }
    ctx.db.ops().set_privacy_status(id, "open", None).await?;
    record(
        &ctx,
        &principal,
        "privacy.retry",
        "privacy_request",
        id,
        &request.email,
        json!({}),
    )
    .await?;
    Ok(Json(request_or_404(&ctx, id).await?))
}

/// The archive of a finished export, e.g. to send it by other means.
#[utoipa::path(get, operation_id = "admin_download_privacy", path = "/api/v1/admin/privacy/{id}/download", tag = "admin", security(("bearer" = [])),
    params(("id" = Uuid, Path)), responses((status = 200, content_type = "application/zip", body = Vec<u8>)))]
pub async fn download_privacy(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Response, ApiError> {
    admin(&principal)?;
    let request = request_or_404(&ctx, id).await?;
    record(
        &ctx,
        &principal,
        "privacy.download",
        "privacy_request",
        id,
        &request.email,
        json!({}),
    )
    .await?;
    texink_api::routes::ops::archive_response(&ctx, &request).await
}

// --- status page ------------------------------------------------------------------

/// The status page and every incident of the last 90 days.
#[derive(Debug, Serialize, ToSchema)]
pub struct AdminStatus {
    pub page: StatusPage,
    pub incidents: Vec<Incident>,
}

#[utoipa::path(get, operation_id = "admin_status", path = "/api/v1/admin/status", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = AdminStatus)))]
pub async fn status(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<AdminStatus>, ApiError> {
    admin(&principal)?;
    Ok(Json(AdminStatus {
        page: texink_api::ops::load_status_page(&ctx).await?,
        incidents: ctx.db.ops().incidents(90).await?,
    }))
}

const IMPACTS: [&str; 3] = ["minor", "major", "maintenance"];
const STATUSES: [&str; 4] = ["investigating", "identified", "monitoring", "resolved"];

fn checked_message(message: &str) -> Result<String, ApiError> {
    let message = message.trim();
    if message.is_empty() || message.chars().count() > 5000 {
        return Err(bad("write an update of 1 to 5000 characters"));
    }
    Ok(message.to_owned())
}

fn checked_status(status: &str) -> Result<(), ApiError> {
    if STATUSES.contains(&status) {
        Ok(())
    } else {
        Err(bad(
            "the status is investigating, identified, monitoring or resolved",
        ))
    }
}

#[utoipa::path(post, operation_id = "admin_create_incident", path = "/api/v1/admin/status/incidents", tag = "admin", security(("bearer" = [])),
    request_body = NewIncident, responses((status = 201, body = AdminStatus)))]
pub async fn create_incident(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Json(mut input): Json<NewIncident>,
) -> Result<(StatusCode, Json<AdminStatus>), ApiError> {
    admin(&principal)?;
    input.title = input.title.trim().to_owned();
    if input.title.is_empty() || input.title.chars().count() > 200 {
        return Err(bad("give a title of 1 to 200 characters"));
    }
    if !IMPACTS.contains(&input.impact.as_str()) {
        return Err(bad("the impact is minor, major or maintenance"));
    }
    checked_status(&input.status)?;
    input.message = checked_message(&input.message)?;
    let known: Vec<&str> = texink_api::ops::COMPONENTS
        .iter()
        .map(|(k, _)| *k)
        .collect();
    if input
        .components
        .iter()
        .any(|c| !known.contains(&c.as_str()))
    {
        return Err(bad(format!("components are {}", known.join(", "))));
    }
    let id = ctx
        .db
        .ops()
        .create_incident(&input, principal.user_id())
        .await?;
    record(
        &ctx,
        &principal,
        "incident.create",
        "incident",
        id,
        &input.title,
        json!({ "impact": input.impact, "status": input.status, "components": input.components }),
    )
    .await?;
    let Json(page) = status(State(ctx), CurrentUser(principal)).await?;
    Ok((StatusCode::CREATED, Json(page)))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct IncidentUpdateInput {
    pub status: String,
    pub message: String,
}

#[utoipa::path(post, operation_id = "admin_update_incident", path = "/api/v1/admin/status/incidents/{id}/updates", tag = "admin", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = IncidentUpdateInput, responses((status = 200, body = AdminStatus)))]
pub async fn update_incident(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(input): Json<IncidentUpdateInput>,
) -> Result<Json<AdminStatus>, ApiError> {
    admin(&principal)?;
    checked_status(&input.status)?;
    let message = checked_message(&input.message)?;
    if !ctx
        .db
        .ops()
        .update_incident(id, &input.status, &message)
        .await?
    {
        return Err(ApiError::not_found("incident"));
    }
    record(
        &ctx,
        &principal,
        "incident.update",
        "incident",
        id,
        id.to_string(),
        json!({ "status": input.status }),
    )
    .await?;
    status(State(ctx), CurrentUser(principal)).await
}

#[utoipa::path(delete, operation_id = "admin_delete_incident", path = "/api/v1/admin/status/incidents/{id}", tag = "admin", security(("bearer" = [])),
    params(("id" = Uuid, Path)), responses((status = 204)))]
pub async fn delete_incident(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    admin(&principal)?;
    if !ctx.db.ops().delete_incident(id).await? {
        return Err(ApiError::not_found("incident"));
    }
    record(
        &ctx,
        &principal,
        "incident.delete",
        "incident",
        id,
        id.to_string(),
        json!({}),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}
