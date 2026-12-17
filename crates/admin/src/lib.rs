//! Admin API for the operator console, under `/api/v1/admin`.
//!
//! Every route needs a browser session holding the Zitadel `admin` role and
//! signed in with a second factor ([`texink_auth::Principal::require_admin`]).
//! Every change is written to the admin audit log.

pub mod lifetime;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::json;
use texink_api::{ApiContext, CurrentUser};
use texink_auth::Principal;
use texink_contracts::{ApiError, ErrorCode};
use texink_db::admin::{
    AiUsageRow, AuditEntry, AuditFilter, BannerRow, CompileRow, CreditGrantRow, DayStat, GrantRow,
    MemberRow, NewAudit, Overview, Page, PlanEdit, ProjectRow, QueueState, SubscriptionRow,
    TeamRow, UserRow, WorkerRow,
};
use texink_db::ai::CreditBalance;
use texink_db::billing::NewGrant;
use texink_entitlements::Entitlements;
use time::OffsetDateTime;
use utoipa::{IntoParams, OpenApi, ToSchema};
use uuid::Uuid;

mod crm;
mod finance;
mod metrics;
mod ops;
mod support;

/// Rows per page in the console's lists.
const PER_PAGE: i64 = 50;
/// Most audit rows one CSV export holds.
const CSV_LIMIT: i64 = 10_000;

pub fn router() -> Router<ApiContext> {
    Router::new()
        .route("/admin/overview", get(overview))
        .route("/admin/stats", get(stats))
        .route("/admin/users", get(list_users))
        .route("/admin/users/{id}", get(get_user))
        .route("/admin/users/{id}/ban", post(ban_user).delete(unban_user))
        .route("/admin/projects", get(list_projects))
        .route("/admin/projects/{id}", get(get_project))
        .route("/admin/teams", get(list_teams))
        .route("/admin/teams/{id}", get(get_team))
        .route("/admin/workspaces/{id}/credits", post(grant_credits))
        .route("/admin/workspaces/{id}/grants", post(grant_plan))
        .route(
            "/admin/workspaces/{id}/grants/{grant}",
            delete(revoke_plan_grant),
        )
        .route("/admin/ai", get(ai_usage))
        .route("/admin/workers", get(workers))
        .route("/admin/plans", get(list_plans).post(create_plan))
        .route("/admin/plans/{plan}", put(update_plan))
        .route("/admin/banners", get(list_banners).post(publish_banner))
        .route("/admin/banners/{id}", delete(end_banner))
        .route("/admin/audit", get(audit_log))
        .route("/admin/audit.csv", get(audit_csv))
        .merge(finance::router())
        .merge(support::router())
        .merge(crm::router())
        .merge(ops::router())
}

// --- access -------------------------------------------------------------------

/// The caller, once checked to be a platform admin with a second factor.
fn admin(principal: &Principal) -> Result<(), ApiError> {
    principal.require_admin()
}

async fn record(
    ctx: &ApiContext,
    principal: &Principal,
    action: &str,
    target_kind: &str,
    target_id: impl ToString,
    target_label: impl Into<String>,
    detail: serde_json::Value,
) -> Result<(), ApiError> {
    ctx.db
        .admin()
        .record(NewAudit {
            actor_id: principal.user_id(),
            actor_email: &principal.user.email,
            action,
            target_kind,
            target_id: target_id.to_string(),
            target_label: target_label.into(),
            detail,
        })
        .await?;
    Ok(())
}

fn bad(message: impl Into<String>) -> ApiError {
    ApiError::new(ErrorCode::BadRequest, message)
}

fn reason(value: &str) -> Result<String, ApiError> {
    let value = value.trim();
    if value.is_empty() || value.chars().count() > 300 {
        return Err(bad("give a reason of 1 to 300 characters"));
    }
    Ok(value.to_owned())
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct AdminListQuery {
    /// Search text.
    pub q: Option<String>,
    /// Page number, from 1.
    pub page: Option<i64>,
}

fn offset(page: Option<i64>) -> i64 {
    (page.unwrap_or(1).clamp(1, 10_000) - 1) * PER_PAGE
}

fn month_start() -> OffsetDateTime {
    let now = OffsetDateTime::now_utc();
    now.replace_time(time::Time::MIDNIGHT)
        .replace_day(1)
        .unwrap_or(now)
}

// --- overview and statistics ----------------------------------------------------

/// The platform right now: sign-ups, active users, open projects, compiles
/// and queue wait, storage and AI spend.
#[utoipa::path(get, operation_id = "admin_overview", path = "/api/v1/admin/overview", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = Overview), (status = 403, body = texink_contracts::ErrorBody)))]
pub async fn overview(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<Overview>, ApiError> {
    admin(&principal)?;
    Ok(Json(ctx.db.admin().overview().await?))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct DaysQuery {
    /// Days back from today, 1 to 366. Default 30.
    pub days: Option<i32>,
}

/// The overview figures per day, for the statistics charts.
#[utoipa::path(get, operation_id = "admin_stats", path = "/api/v1/admin/stats", tag = "admin", security(("bearer" = [])),
    params(DaysQuery),
    responses((status = 200, body = Vec<DayStat>), (status = 403, body = texink_contracts::ErrorBody)))]
pub async fn stats(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Query(q): Query<DaysQuery>,
) -> Result<Json<Vec<DayStat>>, ApiError> {
    admin(&principal)?;
    Ok(Json(ctx.db.admin().daily(q.days.unwrap_or(30)).await?))
}

// --- users ------------------------------------------------------------------------

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct UserListQuery {
    /// Matches the email or the name, or a user id exactly.
    pub q: Option<String>,
    /// Only banned accounts.
    pub banned: Option<bool>,
    pub page: Option<i64>,
}

#[utoipa::path(get, operation_id = "admin_list_users", path = "/api/v1/admin/users", tag = "admin", security(("bearer" = [])),
    params(UserListQuery),
    responses((status = 200, body = Page<UserRow>), (status = 403, body = texink_contracts::ErrorBody)))]
pub async fn list_users(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Query(q): Query<UserListQuery>,
) -> Result<Json<Page<UserRow>>, ApiError> {
    admin(&principal)?;
    Ok(Json(
        ctx.db
            .admin()
            .users(
                q.q.as_deref(),
                q.banned.unwrap_or(false),
                PER_PAGE,
                offset(q.page),
            )
            .await?,
    ))
}

/// What a workspace uses, against its limits.
#[derive(Debug, Serialize, ToSchema)]
pub struct WorkspaceUsage {
    pub projects: i64,
    pub storage_bytes: i64,
    pub personal_access_tokens: i64,
    /// AI calls and their provider cost this month.
    pub ai_calls_month: i64,
    pub ai_cost_month_micro_usd: i64,
}

/// A team the user belongs to.
#[derive(Debug, Serialize, ToSchema)]
pub struct TeamRef {
    pub id: Uuid,
    pub name: String,
    pub role: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AdminUserDetail {
    pub user: UserRow,
    /// The personal workspace, target of plan and credit grants.
    pub workspace_id: Uuid,
    /// The effective plan and how it was resolved.
    pub entitlements: Entitlements,
    pub usage: WorkspaceUsage,
    pub credits: CreditBalance,
    /// Days active in the last 30.
    pub active_days_30: i64,
    /// AI usage by operation this month.
    pub ai_month: Vec<AiUsageRow>,
    pub teams: Vec<TeamRef>,
    /// Projects the user is a member of, most recent first.
    pub projects: Vec<ProjectRow>,
    pub subscriptions: Vec<SubscriptionRow>,
    pub grants: Vec<GrantRow>,
    pub credit_grants: Vec<CreditGrantRow>,
    /// Admin actions on this account and its personal workspace.
    pub audit: Vec<AuditEntry>,
}

/// A user with their plan and how it was resolved, usage against limits,
/// projects, AI usage, grants and the admin actions taken on the account.
#[utoipa::path(get, operation_id = "admin_get_user", path = "/api/v1/admin/users/{id}", tag = "admin", security(("bearer" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, body = AdminUserDetail), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn get_user(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<AdminUserDetail>, ApiError> {
    admin(&principal)?;
    let a = ctx.db.admin();
    let user = a.user(id).await?;
    let workspace = ctx.db.users().personal_workspace(id).await?;
    let entitlements = texink_entitlements::resolve_for_workspace(&ctx.db, workspace).await?;
    let credits = ctx
        .db
        .ai()
        .balance(
            workspace,
            entitlements.ai_credits_monthly.saturating_mul(1000),
        )
        .await?;
    let (ai_calls, ai_cost) = a.ai_spent(workspace, month_start()).await?;
    let tokens = ctx.db.tokens().list_active(id).await?;
    let usage = WorkspaceUsage {
        projects: ctx.db.projects().count_owned(id).await?,
        storage_bytes: ctx.db.files().workspace_usage(workspace).await?,
        personal_access_tokens: i64::try_from(tokens.len()).unwrap_or(i64::MAX),
        ai_calls_month: ai_calls,
        ai_cost_month_micro_usd: ai_cost,
    };
    // Actions on the account and on its personal workspace (credits, plans).
    let mut audit = Vec::new();
    for (kind, target) in [("user", id), ("workspace", workspace)] {
        let filter = AuditFilter {
            target_kind: Some(kind.into()),
            target_id: Some(target.to_string()),
            ..AuditFilter::default()
        };
        audit.extend(a.audit(&filter, 50, 0).await?.items);
    }
    audit.sort_by(|x, y| y.created_at.cmp(&x.created_at).then(y.id.cmp(&x.id)));
    audit.truncate(50);
    Ok(Json(AdminUserDetail {
        workspace_id: workspace,
        entitlements,
        usage,
        credits,
        active_days_30: a.active_days(id).await?,
        ai_month: a.ai_of_user(id, month_start()).await?,
        teams: a
            .teams_of(id)
            .await?
            .into_iter()
            .map(|(id, name, role)| TeamRef { id, name, role })
            .collect(),
        projects: a.projects(None, Some(id), None, PER_PAGE, 0).await?.items,
        subscriptions: a.subscriptions(workspace).await?,
        grants: a.grants(workspace).await?,
        credit_grants: a.credit_grants(workspace).await?,
        audit,
        user,
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct BanBody {
    /// Shown to the user when they try to sign in.
    pub reason: String,
}

/// Bans an account: every request is refused and open editing sessions
/// close at once.
#[utoipa::path(post, operation_id = "admin_ban_user", path = "/api/v1/admin/users/{id}/ban", tag = "admin", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = BanBody,
    responses((status = 200, body = UserRow), (status = 400, body = texink_contracts::ErrorBody)))]
pub async fn ban_user(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<BanBody>,
) -> Result<Json<UserRow>, ApiError> {
    admin(&principal)?;
    if id == principal.user_id() {
        return Err(bad("you cannot ban your own account"));
    }
    let reason = reason(&body.reason)?;
    let user = ctx.db.admin().user(id).await?;
    ctx.db.users().set_ban(id, Some(&reason)).await?;
    record(
        &ctx,
        &principal,
        "user.ban",
        "user",
        id,
        &user.email,
        json!({ "reason": reason }),
    )
    .await?;
    Ok(Json(ctx.db.admin().user(id).await?))
}

/// Lifts a ban.
#[utoipa::path(delete, operation_id = "admin_unban_user", path = "/api/v1/admin/users/{id}/ban", tag = "admin", security(("bearer" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, body = UserRow), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn unban_user(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<UserRow>, ApiError> {
    admin(&principal)?;
    let user = ctx.db.admin().user(id).await?;
    ctx.db.users().set_ban(id, None).await?;
    record(
        &ctx,
        &principal,
        "user.unban",
        "user",
        id,
        &user.email,
        json!({ "previous_reason": user.ban_reason }),
    )
    .await?;
    Ok(Json(ctx.db.admin().user(id).await?))
}

// --- projects ---------------------------------------------------------------------

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ProjectListQuery {
    /// Matches the project name or the owner's email, or a project id.
    pub q: Option<String>,
    /// Only projects this user is a member of.
    pub user: Option<Uuid>,
    /// Only projects of this workspace.
    pub workspace: Option<Uuid>,
    pub page: Option<i64>,
}

#[utoipa::path(get, operation_id = "admin_list_projects", path = "/api/v1/admin/projects", tag = "admin", security(("bearer" = [])),
    params(ProjectListQuery),
    responses((status = 200, body = Page<ProjectRow>), (status = 403, body = texink_contracts::ErrorBody)))]
pub async fn list_projects(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Query(q): Query<ProjectListQuery>,
) -> Result<Json<Page<ProjectRow>>, ApiError> {
    admin(&principal)?;
    Ok(Json(
        ctx.db
            .admin()
            .projects(
                q.q.as_deref(),
                q.user,
                q.workspace,
                PER_PAGE,
                offset(q.page),
            )
            .await?,
    ))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AdminProjectDetail {
    pub project: ProjectRow,
    pub members: Vec<MemberRow>,
    /// Text documents and other files.
    pub docs: i64,
    pub files: i64,
    /// The latest compiles, newest first.
    pub compiles: Vec<CompileRow>,
}

/// A project with its owner, members, size, compile history and state.
#[utoipa::path(get, operation_id = "admin_get_project", path = "/api/v1/admin/projects/{id}", tag = "admin", security(("bearer" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, body = AdminProjectDetail), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn get_project(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<AdminProjectDetail>, ApiError> {
    admin(&principal)?;
    let a = ctx.db.admin();
    let project = a.project(id).await?;
    let (docs, files) = a.project_files(id).await?;
    Ok(Json(AdminProjectDetail {
        members: a.project_members(id).await?,
        compiles: a.project_compiles(id, 30).await?,
        docs,
        files,
        project,
    }))
}

// --- teams --------------------------------------------------------------------------

#[utoipa::path(get, operation_id = "admin_list_teams", path = "/api/v1/admin/teams", tag = "admin", security(("bearer" = [])),
    params(AdminListQuery),
    responses((status = 200, body = Page<TeamRow>), (status = 403, body = texink_contracts::ErrorBody)))]
pub async fn list_teams(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Query(q): Query<AdminListQuery>,
) -> Result<Json<Page<TeamRow>>, ApiError> {
    admin(&principal)?;
    Ok(Json(
        ctx.db
            .admin()
            .teams(q.q.as_deref(), PER_PAGE, offset(q.page))
            .await?,
    ))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AdminTeamDetail {
    pub team: TeamRow,
    pub members: Vec<MemberRow>,
    pub entitlements: Entitlements,
    pub usage: WorkspaceUsage,
    pub credits: CreditBalance,
    pub projects: Vec<ProjectRow>,
    pub subscriptions: Vec<SubscriptionRow>,
    pub grants: Vec<GrantRow>,
    pub credit_grants: Vec<CreditGrantRow>,
    pub audit: Vec<AuditEntry>,
}

/// A team or institution with members, seats, subscription, usage and its
/// effective (possibly custom) limits.
#[utoipa::path(get, operation_id = "admin_get_team", path = "/api/v1/admin/teams/{id}", tag = "admin", security(("bearer" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, body = AdminTeamDetail), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn get_team(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<AdminTeamDetail>, ApiError> {
    admin(&principal)?;
    let a = ctx.db.admin();
    let team = a.team(id).await?;
    let entitlements = texink_entitlements::resolve_for_workspace(&ctx.db, id).await?;
    let credits = ctx
        .db
        .ai()
        .balance(id, entitlements.ai_credits_monthly.saturating_mul(1000))
        .await?;
    let (ai_calls, ai_cost) = a.ai_spent(id, month_start()).await?;
    let usage = WorkspaceUsage {
        projects: team.projects,
        storage_bytes: ctx.db.files().workspace_usage(id).await?,
        personal_access_tokens: 0,
        ai_calls_month: ai_calls,
        ai_cost_month_micro_usd: ai_cost,
    };
    let audit = a
        .audit(
            &AuditFilter {
                target_kind: Some("workspace".into()),
                target_id: Some(id.to_string()),
                ..AuditFilter::default()
            },
            50,
            0,
        )
        .await?
        .items;
    Ok(Json(AdminTeamDetail {
        members: a.team_members(id).await?,
        entitlements,
        usage,
        credits,
        projects: a.projects(None, None, Some(id), PER_PAGE, 0).await?.items,
        subscriptions: a.subscriptions(id).await?,
        grants: a.grants(id).await?,
        credit_grants: a.credit_grants(id).await?,
        audit,
        team,
    }))
}

// --- grants -------------------------------------------------------------------------

/// The readable name of a workspace for the audit log: the owner's email for
/// personal workspaces, the team name for teams.
async fn workspace_label(ctx: &ApiContext, id: Uuid) -> Result<String, ApiError> {
    let (name, kind, owner) = ctx.db.admin().workspace(id).await?;
    Ok(match (kind.as_str(), owner) {
        ("personal", Some(owner)) => ctx
            .db
            .users()
            .by_id(owner)
            .await
            .map(|u| u.email)
            .unwrap_or(name),
        _ => name,
    })
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreditsBody {
    /// Bonus credits to add; negative takes credits back. One credit is
    /// 0.01 USD of provider cost.
    pub credits: f64,
    pub reason: String,
}

/// Grants bonus AI credits to a workspace (a user's personal workspace or a
/// team). Bonus credits carry over between months.
#[utoipa::path(post, operation_id = "admin_grant_credits", path = "/api/v1/admin/workspaces/{id}/credits", tag = "admin",
    security(("bearer" = [])), params(("id" = Uuid, Path)), request_body = CreditsBody,
    responses((status = 200, body = CreditBalance), (status = 400, body = texink_contracts::ErrorBody)))]
pub async fn grant_credits(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<CreditsBody>,
) -> Result<Json<CreditBalance>, ApiError> {
    admin(&principal)?;
    if !body.credits.is_finite() || body.credits == 0.0 || body.credits.abs() > 1_000_000.0 {
        return Err(bad("credits are a non-zero number up to 1,000,000"));
    }
    let reason = reason(&body.reason)?;
    let label = workspace_label(&ctx, id).await?;
    // Credits are kept in thousandths.
    #[allow(clippy::cast_possible_truncation)]
    let millicredits = (body.credits * 1000.0).round() as i64;
    ctx.db
        .ai()
        .grant_bonus(id, millicredits, Some(principal.user_id()), &reason)
        .await?;
    let entitlements = texink_entitlements::resolve_for_workspace(&ctx.db, id).await?;
    record(
        &ctx,
        &principal,
        "credits.grant",
        "workspace",
        id,
        label,
        json!({ "credits": body.credits, "reason": reason }),
    )
    .await?;
    Ok(Json(
        ctx.db
            .ai()
            .balance(id, entitlements.ai_credits_monthly.saturating_mul(1000))
            .await?,
    ))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct GrantBody {
    /// A plan id from `plan_limits`, custom contract plans included.
    pub plan: String,
    /// Seats, for per-seat plans. Default 1.
    pub seats: Option<i32>,
    /// When the grant ends; open-ended when absent.
    #[serde(default, with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub ends_at: Option<OffsetDateTime>,
    pub reason: String,
}

/// Grants a plan by hand to a workspace. The best active plan applies, so a
/// grant above the paid plan takes effect at once.
#[utoipa::path(post, operation_id = "admin_grant_plan", path = "/api/v1/admin/workspaces/{id}/grants", tag = "admin",
    security(("bearer" = [])), params(("id" = Uuid, Path)), request_body = GrantBody,
    responses((status = 201, body = Entitlements), (status = 400, body = texink_contracts::ErrorBody)))]
pub async fn grant_plan(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<GrantBody>,
) -> Result<(StatusCode, Json<Entitlements>), ApiError> {
    admin(&principal)?;
    let reason = reason(&body.reason)?;
    let plan = ctx
        .db
        .plans()
        .get(body.plan.trim())
        .await
        .map_err(|_| bad("no such plan"))?;
    let seats = body.seats.unwrap_or(1);
    if !(1..=100_000).contains(&seats) {
        return Err(bad("seats are 1 to 100,000"));
    }
    if body.ends_at.is_some_and(|e| e <= OffsetDateTime::now_utc()) {
        return Err(bad("the end date is in the past"));
    }
    let label = workspace_label(&ctx, id).await?;
    let grant = ctx
        .db
        .billing()
        .grant(NewGrant {
            workspace_id: id,
            plan: &plan.plan,
            seats,
            reason: &reason,
            granted_by: Some(principal.user_id()),
            ends_at: body.ends_at,
        })
        .await?;
    record(
        &ctx,
        &principal,
        "plan.grant",
        "workspace",
        id,
        label,
        json!({
            "grant": grant.id, "plan": plan.plan, "seats": seats, "reason": reason,
            "ends_at": body.ends_at.and_then(|e| e.format(&time::format_description::well_known::Rfc3339).ok()),
        }),
    )
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(texink_entitlements::resolve_for_workspace(&ctx.db, id).await?),
    ))
}

/// Ends a manual plan grant now.
#[utoipa::path(delete, operation_id = "admin_revoke_plan_grant", path = "/api/v1/admin/workspaces/{id}/grants/{grant}", tag = "admin",
    security(("bearer" = [])), params(("id" = Uuid, Path), ("grant" = Uuid, Path)),
    responses((status = 200, body = Entitlements), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn revoke_plan_grant(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, grant)): Path<(Uuid, Uuid)>,
) -> Result<Json<Entitlements>, ApiError> {
    admin(&principal)?;
    let label = workspace_label(&ctx, id).await?;
    let revoked = ctx.db.admin().revoke_grant(id, grant).await?;
    record(
        &ctx,
        &principal,
        "plan.revoke",
        "workspace",
        id,
        label,
        json!({ "grant": grant, "plan": revoked.plan }),
    )
    .await?;
    Ok(Json(
        texink_entitlements::resolve_for_workspace(&ctx.db, id).await?,
    ))
}

// --- AI -------------------------------------------------------------------------------

#[derive(Debug, Serialize, ToSchema)]
pub struct AiReport {
    pub days: i32,
    pub by_day: Vec<AiUsageRow>,
    pub by_model: Vec<AiUsageRow>,
    pub by_operation: Vec<AiUsageRow>,
    /// The 50 heaviest users.
    pub by_user: Vec<AiUsageRow>,
}

/// AI usage and provider cost by day, model, operation and user.
#[utoipa::path(get, operation_id = "admin_ai_usage", path = "/api/v1/admin/ai", tag = "admin", security(("bearer" = [])),
    params(DaysQuery),
    responses((status = 200, body = AiReport), (status = 403, body = texink_contracts::ErrorBody)))]
pub async fn ai_usage(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Query(q): Query<DaysQuery>,
) -> Result<Json<AiReport>, ApiError> {
    admin(&principal)?;
    let days = q.days.unwrap_or(30).clamp(1, 366);
    let since = OffsetDateTime::now_utc()
        .replace_time(time::Time::MIDNIGHT)
        .saturating_sub(time::Duration::days(i64::from(days - 1)));
    let a = ctx.db.admin();
    Ok(Json(AiReport {
        days,
        by_day: a.ai_by_day(days).await?,
        by_model: a.ai_by_model(since).await?,
        by_operation: a.ai_by_operation(since).await?,
        by_user: a.ai_by_user(since, 50).await?,
    }))
}

// --- compile workers ---------------------------------------------------------------------

#[derive(Debug, Serialize, ToSchema)]
pub struct WorkersReport {
    pub workers: Vec<WorkerRow>,
    pub queue: QueueState,
}

/// Connected compile workers with their sandbox tier, slots and load, and
/// the queue.
#[utoipa::path(get, operation_id = "admin_workers", path = "/api/v1/admin/workers", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = WorkersReport), (status = 403, body = texink_contracts::ErrorBody)))]
pub async fn workers(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<WorkersReport>, ApiError> {
    admin(&principal)?;
    let a = ctx.db.admin();
    Ok(Json(WorkersReport {
        workers: a.workers().await?,
        queue: a.queue().await?,
    }))
}

// --- plans ------------------------------------------------------------------------------------

/// A row of `plan_limits`. `null` limits are unlimited; per-seat plans
/// multiply credits, images and per-seat storage by seats.
#[derive(Debug, Serialize, Deserialize, ToSchema, Clone)]
pub struct PlanRow {
    pub plan: String,
    pub display_name: String,
    /// A contract plan, not on the pricing page.
    #[serde(default)]
    pub custom: bool,
    pub per_seat: bool,
    pub price_monthly_cents: i32,
    pub price_annual_monthly_cents: i32,
    pub max_projects: Option<i32>,
    pub compile_timeout_secs: i32,
    pub concurrent_compiles: i32,
    pub compile_weight: i32,
    pub collaborators_per_project: Option<i32>,
    pub history_days: Option<i32>,
    pub storage_bytes: i64,
    pub storage_bytes_per_seat: i64,
    pub ai_credits_monthly: i32,
    pub images_monthly: i32,
    pub personal_access_tokens: i32,
    pub mcp_write: bool,
    pub github_sync: bool,
    pub zotero: bool,
    pub team_features: bool,
    /// Workspaces on this plan now (subscriptions and grants). Ignored on
    /// writes.
    #[serde(default)]
    pub in_use: i64,
}

impl PlanRow {
    fn from_db(p: texink_db::plans::PlanLimits, in_use: i64) -> Self {
        Self {
            plan: p.plan,
            display_name: p.display_name,
            custom: p.custom,
            per_seat: p.per_seat,
            price_monthly_cents: p.price_monthly_cents,
            price_annual_monthly_cents: p.price_annual_monthly_cents,
            max_projects: p.max_projects,
            compile_timeout_secs: p.compile_timeout_secs,
            concurrent_compiles: p.concurrent_compiles,
            compile_weight: p.compile_weight,
            collaborators_per_project: p.collaborators_per_project,
            history_days: p.history_days,
            storage_bytes: p.storage_bytes,
            storage_bytes_per_seat: p.storage_bytes_per_seat,
            ai_credits_monthly: p.ai_credits_monthly,
            images_monthly: p.images_monthly,
            personal_access_tokens: p.personal_access_tokens,
            mcp_write: p.mcp_write,
            github_sync: p.github_sync,
            zotero: p.zotero,
            team_features: p.team_features,
            in_use,
        }
    }

    /// Checks the values and turns them into an update.
    fn edit(&self) -> Result<PlanEdit, ApiError> {
        let name = self.display_name.trim();
        if name.is_empty() || name.chars().count() > 60 {
            return Err(bad("the plan name has 1 to 60 characters"));
        }
        let positive = |v: Option<i32>, what: &str| match v {
            Some(v) if v < 0 => Err(bad(format!("{what} cannot be negative"))),
            _ => Ok(()),
        };
        positive(self.max_projects, "projects")?;
        positive(self.collaborators_per_project, "collaborators")?;
        positive(self.history_days, "history days")?;
        if self.price_monthly_cents < 0 || self.price_annual_monthly_cents < 0 {
            return Err(bad("prices cannot be negative"));
        }
        if !(1..=3600).contains(&self.compile_timeout_secs) {
            return Err(bad("the compile time limit is 1 to 3600 seconds"));
        }
        if !(1..=64).contains(&self.concurrent_compiles)
            || !(1..=100).contains(&self.compile_weight)
        {
            return Err(bad(
                "simultaneous compiles are 1 to 64 and the weight 1 to 100",
            ));
        }
        if self.storage_bytes < 0
            || self.storage_bytes_per_seat < 0
            || self.ai_credits_monthly < 0
            || self.images_monthly < 0
            || self.personal_access_tokens < 0
        {
            return Err(bad("limits cannot be negative"));
        }
        Ok(PlanEdit {
            display_name: name.to_owned(),
            per_seat: self.per_seat,
            price_monthly_cents: self.price_monthly_cents,
            price_annual_monthly_cents: self.price_annual_monthly_cents,
            max_projects: self.max_projects,
            compile_timeout_secs: self.compile_timeout_secs,
            concurrent_compiles: self.concurrent_compiles,
            compile_weight: self.compile_weight,
            collaborators_per_project: self.collaborators_per_project,
            history_days: self.history_days,
            storage_bytes: self.storage_bytes,
            storage_bytes_per_seat: self.storage_bytes_per_seat,
            ai_credits_monthly: self.ai_credits_monthly,
            images_monthly: self.images_monthly,
            personal_access_tokens: self.personal_access_tokens,
            mcp_write: self.mcp_write,
            github_sync: self.github_sync,
            zotero: self.zotero,
            team_features: self.team_features,
        })
    }
}

/// What changed between two versions of a plan, for the audit log.
fn plan_changes(before: &PlanRow, after: &PlanRow) -> serde_json::Value {
    let (Ok(serde_json::Value::Object(b)), Ok(serde_json::Value::Object(a))) =
        (serde_json::to_value(before), serde_json::to_value(after))
    else {
        return json!({});
    };
    let mut changes = serde_json::Map::new();
    for (key, new) in a {
        if key == "in_use" || key == "custom" || key == "plan" {
            continue;
        }
        let old = b.get(&key).cloned().unwrap_or_default();
        if old != new {
            changes.insert(key, json!({ "from": old, "to": new }));
        }
    }
    serde_json::Value::Object(changes)
}

/// Every plan, custom contract plans included, with how many workspaces use it.
#[utoipa::path(get, operation_id = "admin_list_plans", path = "/api/v1/admin/plans", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = Vec<PlanRow>), (status = 403, body = texink_contracts::ErrorBody)))]
pub async fn list_plans(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<Vec<PlanRow>>, ApiError> {
    admin(&principal)?;
    let mut out = Vec::new();
    for plan in ctx.db.plans().list_all().await? {
        let in_use = ctx.db.admin().plan_users(&plan.plan).await?;
        out.push(PlanRow::from_db(plan, in_use));
    }
    Ok(Json(out))
}

/// Changes a plan's limits. Every workspace on the plan gets the new limits
/// on its next request.
#[utoipa::path(put, operation_id = "admin_update_plan", path = "/api/v1/admin/plans/{plan}", tag = "admin", security(("bearer" = [])),
    params(("plan" = String, Path)), request_body = PlanRow,
    responses((status = 200, body = PlanRow), (status = 400, body = texink_contracts::ErrorBody)))]
pub async fn update_plan(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(plan): Path<String>,
    Json(body): Json<PlanRow>,
) -> Result<Json<PlanRow>, ApiError> {
    admin(&principal)?;
    let current = ctx.db.plans().get(&plan).await?;
    let in_use = ctx.db.admin().plan_users(&plan).await?;
    let before = PlanRow::from_db(current, in_use);
    if before.per_seat != body.per_seat && in_use > 0 {
        return Err(bad(
            "a plan in use cannot switch between per-seat and flat pricing",
        ));
    }
    let edit = body.edit()?;
    ctx.db.admin().update_plan(&plan, &edit).await?;
    let after = PlanRow::from_db(ctx.db.plans().get(&plan).await?, in_use);
    record(
        &ctx,
        &principal,
        "plan.update",
        "plan",
        &plan,
        &after.display_name,
        plan_changes(&before, &after),
    )
    .await?;
    Ok(Json(after))
}

/// Adds a custom contract plan, for an institution with its own limits.
/// Assign it with a plan grant.
#[utoipa::path(post, operation_id = "admin_create_plan", path = "/api/v1/admin/plans", tag = "admin", security(("bearer" = [])),
    request_body = PlanRow,
    responses((status = 201, body = PlanRow), (status = 409, body = texink_contracts::ErrorBody)))]
pub async fn create_plan(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Json(body): Json<PlanRow>,
) -> Result<(StatusCode, Json<PlanRow>), ApiError> {
    admin(&principal)?;
    let id = body.plan.trim();
    let valid = (2..=40).contains(&id.len())
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && id.starts_with(|c: char| c.is_ascii_lowercase());
    if !valid {
        return Err(bad(
            "the plan id has 2 to 40 lowercase letters, digits and dashes, starting with a letter",
        ));
    }
    let edit = body.edit()?;
    ctx.db.admin().create_plan(id, &edit).await?;
    let created = PlanRow::from_db(ctx.db.plans().get(id).await?, 0);
    record(
        &ctx,
        &principal,
        "plan.create",
        "plan",
        id,
        &created.display_name,
        serde_json::to_value(&created).unwrap_or_default(),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(created)))
}

// --- banners ----------------------------------------------------------------------------------

#[utoipa::path(get, operation_id = "admin_list_banners", path = "/api/v1/admin/banners", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = Vec<BannerRow>), (status = 403, body = texink_contracts::ErrorBody)))]
pub async fn list_banners(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<Vec<BannerRow>>, ApiError> {
    admin(&principal)?;
    Ok(Json(ctx.db.admin().banners(100).await?))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct BannerBody {
    pub message: String,
    /// `info`, `warning` or `critical`.
    pub level: String,
    /// An `https://` address or a path in the app.
    pub link_url: Option<String>,
    /// When it starts showing; now when absent.
    #[serde(default, with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub starts_at: Option<OffsetDateTime>,
    /// When it stops showing; it stays until ended when absent.
    #[serde(default, with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub ends_at: Option<OffsetDateTime>,
}

async fn banners_changed(ctx: &ApiContext) {
    if let Err(error) = ctx
        .db
        .notifications()
        .announce(None, &json!({ "type": "banner" }))
        .await
    {
        tracing::warn!(%error, "could not announce a banner change");
    }
}

/// Publishes a system banner. One that starts now appears at once in every
/// open session; a scheduled one appears when it starts.
#[utoipa::path(post, operation_id = "admin_publish_banner", path = "/api/v1/admin/banners", tag = "admin", security(("bearer" = [])),
    request_body = BannerBody,
    responses((status = 201, body = BannerRow), (status = 400, body = texink_contracts::ErrorBody)))]
pub async fn publish_banner(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Json(body): Json<BannerBody>,
) -> Result<(StatusCode, Json<BannerRow>), ApiError> {
    admin(&principal)?;
    let message = body.message.trim();
    if message.is_empty() || message.chars().count() > 500 {
        return Err(bad("the message has 1 to 500 characters"));
    }
    if !matches!(body.level.as_str(), "info" | "warning" | "critical") {
        return Err(bad("the level is info, warning or critical"));
    }
    let link = body
        .link_url
        .as_deref()
        .map(str::trim)
        .filter(|l| !l.is_empty());
    if let Some(link) = link
        && !(link.starts_with("https://") || (link.starts_with('/') && !link.starts_with("//")))
    {
        return Err(bad("the link is an https:// address or a path in the app"));
    }
    let now = OffsetDateTime::now_utc();
    let starts_at = body.starts_at.filter(|s| *s > now);
    if let Some(ends) = body.ends_at
        && ends <= starts_at.unwrap_or(now)
    {
        return Err(bad("the banner ends before it starts"));
    }
    let id = ctx
        .db
        .admin()
        .create_banner(
            message,
            &body.level,
            link,
            starts_at,
            body.ends_at,
            &principal.user.email,
        )
        .await?;
    if starts_at.is_none() {
        banners_changed(&ctx).await;
    }
    let banner = ctx.db.admin().banner(id).await?;
    record(
        &ctx,
        &principal,
        "banner.publish",
        "banner",
        id,
        message.chars().take(80).collect::<String>(),
        json!({ "level": banner.level, "link_url": banner.link_url, "status": banner.status }),
    )
    .await?;
    Ok((StatusCode::CREATED, Json(banner)))
}

/// Ends a live banner, or cancels a scheduled one.
#[utoipa::path(delete, operation_id = "admin_end_banner", path = "/api/v1/admin/banners/{id}", tag = "admin", security(("bearer" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, body = BannerRow), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn end_banner(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<BannerRow>, ApiError> {
    admin(&principal)?;
    ctx.db.admin().end_banner(id).await?;
    banners_changed(&ctx).await;
    let banner = ctx.db.admin().banner(id).await?;
    record(
        &ctx,
        &principal,
        "banner.end",
        "banner",
        id,
        banner.message.chars().take(80).collect::<String>(),
        json!({}),
    )
    .await?;
    Ok(Json(banner))
}

// --- audit log ------------------------------------------------------------------------------------

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct AuditQuery {
    /// Matches the actor, the target's name or the action, or a target id.
    pub q: Option<String>,
    pub action: Option<String>,
    /// `user`, `workspace`, `plan` or `banner`.
    pub target_kind: Option<String>,
    pub target_id: Option<String>,
    /// From this moment (RFC 3339).
    #[serde(default, with = "time::serde::rfc3339::option")]
    #[param(value_type = Option<String>, format = DateTime)]
    pub since: Option<OffsetDateTime>,
    /// Before this moment (RFC 3339).
    #[serde(default, with = "time::serde::rfc3339::option")]
    #[param(value_type = Option<String>, format = DateTime)]
    pub until: Option<OffsetDateTime>,
    pub page: Option<i64>,
}

impl AuditQuery {
    fn filter(&self) -> AuditFilter {
        let nonempty = |v: &Option<String>| v.as_deref().filter(|v| !v.is_empty()).map(Into::into);
        AuditFilter {
            q: nonempty(&self.q),
            action: nonempty(&self.action),
            target_kind: nonempty(&self.target_kind),
            target_id: nonempty(&self.target_id),
            since: self.since,
            until: self.until,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AuditPage {
    pub total: i64,
    pub items: Vec<AuditEntry>,
    /// Every action in the log, for the filter menu.
    pub actions: Vec<String>,
}

/// Admin actions, newest first, with actor, target and time.
#[utoipa::path(get, operation_id = "admin_audit_log", path = "/api/v1/admin/audit", tag = "admin", security(("bearer" = [])),
    params(AuditQuery),
    responses((status = 200, body = AuditPage), (status = 403, body = texink_contracts::ErrorBody)))]
pub async fn audit_log(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Query(q): Query<AuditQuery>,
) -> Result<Json<AuditPage>, ApiError> {
    admin(&principal)?;
    let a = ctx.db.admin();
    let page = a.audit(&q.filter(), PER_PAGE, offset(q.page)).await?;
    Ok(Json(AuditPage {
        total: page.total,
        items: page.items,
        actions: a.audit_actions().await?,
    }))
}

fn csv_field(value: &str) -> String {
    // Cells starting with these would run as formulas in a spreadsheet.
    let value = if value.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{value}")
    } else {
        value.to_owned()
    };
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value
    }
}

/// The audit log as CSV, with the same filters as the list.
#[utoipa::path(get, operation_id = "admin_audit_csv", path = "/api/v1/admin/audit.csv", tag = "admin", security(("bearer" = [])),
    params(AuditQuery),
    responses((status = 200, content_type = "text/csv", body = String),
        (status = 403, body = texink_contracts::ErrorBody)))]
pub async fn audit_csv(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Query(q): Query<AuditQuery>,
) -> Result<Response, ApiError> {
    admin(&principal)?;
    let rows = ctx.db.admin().audit(&q.filter(), CSV_LIMIT, 0).await?;
    let mut out = String::from("time,actor,action,target_kind,target_id,target,detail\n");
    for r in rows.items {
        let time = r
            .created_at
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap_or_default();
        let line = [
            time,
            r.actor_email,
            r.action,
            r.target_kind,
            r.target_id,
            r.target_label,
            r.detail.to_string(),
        ]
        .iter()
        .map(|v| csv_field(v))
        .collect::<Vec<_>>()
        .join(",");
        out.push_str(&line);
        out.push('\n');
    }
    Ok((
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/csv; charset=utf-8"),
            ),
            (
                header::CONTENT_DISPOSITION,
                HeaderValue::from_static("attachment; filename=\"texink-admin-audit.csv\""),
            ),
        ],
        out,
    )
        .into_response())
}

#[derive(OpenApi)]
#[openapi(
    paths(
        overview,
        stats,
        list_users,
        get_user,
        ban_user,
        unban_user,
        list_projects,
        get_project,
        list_teams,
        get_team,
        grant_credits,
        grant_plan,
        revoke_plan_grant,
        ai_usage,
        workers,
        list_plans,
        update_plan,
        create_plan,
        list_banners,
        publish_banner,
        end_banner,
        audit_log,
        audit_csv,
        support::list_tickets,
        support::counts,
        support::get_ticket,
        support::answer,
        support::change_ticket,
        support::user_notes,
        support::add_user_note,
        support::workspace_notes,
        support::add_workspace_note,
        support::change_note,
        support::delete_note,
        support::start_view,
        support::view_sessions,
        ops::summary,
        ops::product,
        ops::list_flags,
        ops::create_flag,
        ops::update_flag,
        ops::delete_flag,
        ops::list_overrides,
        ops::set_override,
        ops::remove_override,
        ops::settings,
        ops::set_maintenance,
        ops::set_signups,
        ops::jobs,
        ops::retry_job,
        ops::clear_dead_jobs,
        ops::abuse,
        ops::block_domain,
        ops::unblock_domain,
        ops::privacy,
        ops::create_privacy,
        ops::erase_account,
        ops::cancel_privacy,
        ops::retry_privacy,
        ops::download_privacy,
        ops::status,
        ops::create_incident,
        ops::update_incident,
        ops::delete_incident,
        crm::list_segments,
        crm::create_segment,
        crm::get_segment,
        crm::change_segment,
        crm::delete_segment,
        crm::preview_segment,
        crm::export_segment,
        crm::list_campaigns,
        crm::create_campaign,
        crm::get_campaign,
        crm::update_campaign,
        crm::delete_campaign,
        crm::test_campaign,
        crm::send_campaign,
        crm::stop_campaign,
        crm::list_lifecycle,
        crm::change_lifecycle,
        crm::test_lifecycle,
        crm::feedback,
        crm::nps_list,
        crm::cancel_list,
        crm::user_crm,
        finance::finance_overview,
        finance::finance_sync,
        finance::list_subscriptions,
        finance::list_invoices,
        finance::list_charges,
        finance::list_refunds,
        finance::list_disputes,
        finance::export_csv,
        finance::workspace_billing,
        finance::workspace_timeline,
        finance::subscription_action,
        finance::refund_charge,
        finance::retry_invoice,
    ),
    components(schemas(
        Overview,
        DayStat,
        UserRow,
        ProjectRow,
        TeamRow,
        MemberRow,
        CompileRow,
        SubscriptionRow,
        GrantRow,
        CreditGrantRow,
        AiUsageRow,
        WorkerRow,
        QueueState,
        BannerRow,
        AuditEntry,
        AdminUserDetail,
        AdminProjectDetail,
        AdminTeamDetail,
        TeamRef,
        WorkspaceUsage,
        BanBody,
        CreditsBody,
        GrantBody,
        AiReport,
        WorkersReport,
        PlanRow,
        BannerBody,
        AuditPage,
        finance::FinanceOverview,
        finance::CurrencyCount,
        finance::PrintMonth,
        finance::SyncBody,
        finance::WorkspaceBilling,
        finance::PlanChoice,
        finance::SubscriptionAction,
        finance::RefundBody,
        finance::RetryBody,
        metrics::MrrMonth,
        metrics::Retention,
        metrics::Cohort,
        texink_api::finance::SyncReport,
        texink_db::finance::SyncState,
        texink_db::finance::Movement,
        texink_db::finance::Payer,
        texink_db::finance::FinanceSubscription,
        texink_db::finance::FinanceInvoice,
        texink_db::finance::FinanceCharge,
        texink_db::finance::FinanceRefund,
        texink_db::finance::FinanceDispute,
        texink_db::finance::CashMonth,
        texink_db::finance::Slice,
        texink_db::finance::Dunning,
        texink_db::finance::TimelineEvent,
        texink_db::support::SupportTicket,
        texink_db::support::SupportMessage,
        texink_db::support::SupportCounts,
        texink_db::support::CustomerNote,
        texink_db::support::ViewSession,
        support::SupportCustomer,
        support::AdminSupportTicket,
        support::SupportAnswer,
        support::SupportTicketChange,
        support::NoteInput,
        support::NoteChange,
        support::ViewAsInput,
        support::ViewAsStarted,
        ops::OpsSummary,
        ops::ProductReport,
        ops::NewFlag,
        ops::OverrideInput,
        ops::OpsSettings,
        ops::MaintenanceInput,
        ops::SignupsInput,
        ops::JobsReport,
        ops::Cleared,
        ops::AbuseReport,
        ops::BlockDomainInput,
        ops::PrivacyList,
        ops::NewPrivacyRequest,
        ops::EraseInput,
        ops::AdminStatus,
        ops::IncidentUpdateInput,
        texink_db::ops::FeatureFlag,
        texink_db::ops::FlagRules,
        texink_db::ops::FlagOverride,
        texink_db::ops::NewIncident,
        texink_api::ops::MaintenanceState,
        texink_db::crm::SegmentFilter,
        texink_db::crm::SegmentMember,
        texink_db::crm::Segment,
        texink_db::crm::Campaign,
        texink_db::crm::CampaignDraft,
        texink_db::crm::LifecycleTemplate,
        texink_db::crm::EmailPreferences,
        texink_db::crm::Health,
        texink_db::crm::HealthFactor,
        texink_db::crm::NpsResponse,
        texink_db::crm::NpsMonth,
        texink_db::crm::CancelFeedback,
        texink_db::crm::LabelCount,
        crm::SegmentInput,
        crm::SegmentChange,
        crm::SegmentPreviewInput,
        crm::SegmentPreview,
        crm::CampaignDetail,
        crm::SendCampaign,
        crm::LifecycleList,
        crm::LifecycleChange,
        crm::FeedbackOverview,
        crm::SentEmail,
        crm::CustomerCrm,
    ))
)]
pub struct ApiDoc;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_cells_are_quoted_and_defused() {
        assert_eq!(csv_field("plain"), "plain");
        assert_eq!(csv_field("a,b"), "\"a,b\"");
        assert_eq!(csv_field("=SUM(A1)"), "'=SUM(A1)");
        assert_eq!(csv_field("say \"hi\""), "\"say \"\"hi\"\"\"");
    }

    #[test]
    fn pages_start_at_one() {
        assert_eq!(offset(None), 0);
        assert_eq!(offset(Some(0)), 0);
        assert_eq!(offset(Some(3)), 2 * PER_PAGE);
    }
}
