//! Finance and customer billing for the console: revenue figures from the
//! local copy of Stripe, payment lists, a customer's money and history, and
//! the actions an operator takes on a subscription (change plan, seats,
//! cancel, resume, trial, coupon, pause), a payment (refund) or an invoice
//! (retry). Every action is written to the admin audit log.

use axum::extract::{Path, Query, State};
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::json;
use texink_api::billing::BillingService;
use texink_api::finance::SyncReport;
use texink_api::{ApiContext, CurrentUser};
use texink_contracts::{ApiError, ErrorCode};
use texink_db::admin::Page;
use texink_db::finance::{
    CashMonth, Dunning, FinanceCharge, FinanceDispute, FinanceInvoice, FinanceRefund,
    FinanceSubscription, ListFilter, Movement, Payer, Slice, SyncState, TimelineEvent,
};
use time::OffsetDateTime;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::metrics::{self, Cohort, MrrMonth, Retention};
use crate::{PER_PAGE, admin, bad, csv_field, offset, reason, record};

pub fn router() -> Router<ApiContext> {
    Router::new()
        .route("/admin/finance", get(finance_overview))
        .route("/admin/finance/sync", post(finance_sync))
        .route("/admin/finance/subscriptions", get(list_subscriptions))
        .route("/admin/finance/invoices", get(list_invoices))
        .route("/admin/finance/charges", get(list_charges))
        .route("/admin/finance/refunds", get(list_refunds))
        .route("/admin/finance/disputes", get(list_disputes))
        .route("/admin/finance/export.csv", get(export_csv))
        .route("/admin/workspaces/{id}/billing", get(workspace_billing))
        .route("/admin/workspaces/{id}/timeline", get(workspace_timeline))
        .route(
            "/admin/subscriptions/{id}/actions",
            post(subscription_action),
        )
        .route("/admin/charges/{id}/refund", post(refund_charge))
        .route("/admin/invoices/{id}/retry", post(retry_invoice))
}

fn service(ctx: &ApiContext) -> Result<&BillingService, ApiError> {
    ctx.billing.as_ref().ok_or_else(|| {
        ApiError::new(
            ErrorCode::Unavailable,
            "Stripe is not set up on this server: set the billing keys first",
        )
    })
}

fn stripe_failed(error: texink_billing::StripeError) -> ApiError {
    tracing::warn!(%error, "Stripe refused an admin action");
    ApiError::new(ErrorCode::BadRequest, format!("Stripe: {error}"))
}

fn now() -> OffsetDateTime {
    OffsetDateTime::now_utc()
}

// --- overview -----------------------------------------------------------------------

#[derive(Debug, Serialize, ToSchema)]
pub struct CurrencyCount {
    pub currency: String,
    pub movements: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PrintMonth {
    pub month: String,
    pub amount: i64,
}

/// Every revenue figure of the finance page.
#[derive(Debug, Serialize, ToSchema)]
pub struct FinanceOverview {
    /// Stripe keys are set on this server.
    pub configured: bool,
    /// Links to Stripe's test dashboard.
    pub test_mode: bool,
    /// Figures are in this currency.
    pub currency: String,
    /// Other currencies seen, not counted in the figures.
    pub other_currencies: Vec<CurrencyCount>,
    pub sync: SyncState,
    pub mrr: i64,
    pub arr: i64,
    /// MRR 30 days ago, for the trend.
    pub mrr_30d_ago: i64,
    pub paying_customers: i64,
    /// Average MRR per paying customer.
    pub arpa: i64,
    /// Estimated lifetime value: ARPA over monthly customer churn.
    pub ltv: Option<i64>,
    /// The last 30 days.
    pub retention_30d: Retention,
    /// The last 90 days, steadier for small numbers.
    pub retention_90d: Retention,
    pub trials_ended_90d: i64,
    pub trials_converted_90d: i64,
    pub dunning_30d: Dunning,
    pub disputes_open: i64,
    pub months: Vec<MrrMonth>,
    pub cash: Vec<CashMonth>,
    pub print: Vec<PrintMonth>,
    pub by_plan: Vec<Slice>,
    pub by_period: Vec<Slice>,
    pub by_country: Vec<Slice>,
    pub cohorts: Vec<Cohort>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct MonthsQuery {
    /// Months of history, 3 to 36. Default 12.
    pub months: Option<i32>,
}

/// Revenue figures: MRR and its movements, churn, retention, cash, failed
/// payments, breakdowns and cohorts.
#[utoipa::path(get, operation_id = "admin_finance", path = "/api/v1/admin/finance", tag = "admin", security(("bearer" = [])),
    params(MonthsQuery),
    responses((status = 200, body = FinanceOverview), (status = 403, body = texink_contracts::ErrorBody)))]
pub async fn finance_overview(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Query(q): Query<MonthsQuery>,
) -> Result<Json<FinanceOverview>, ApiError> {
    admin(&principal)?;
    let months = q.months.unwrap_or(12).clamp(3, 36);
    let f = ctx.db.finance();
    let currency = ctx
        .billing
        .as_ref()
        .map_or_else(|| "usd".to_owned(), |b| b.currency.to_ascii_lowercase());
    let movements = f.movements(&currency).await?;
    let now = now();
    let series = metrics::mrr_series(&movements, months, now);
    let (mrr, customers) = series.last().map_or((0, 0), |m| (m.mrr, m.customers));
    let ago: i64 = metrics::state_at(&movements, now - time::Duration::days(30))
        .values()
        .filter(|v| **v > 0)
        .sum();
    let retention_30d = metrics::retention(&movements, 30, now);
    let retention_90d = metrics::retention(&movements, 90, now);
    let arpa = if customers > 0 { mrr / customers } else { 0 };
    // Monthly churn from the 90-day window, steadier than 30 days.
    let monthly_churn = retention_90d.logo_churn.map(|c| c / 3.0);
    let ltv = monthly_churn
        .filter(|c| *c > 0.0)
        .map(|c| (arpa as f64 / c).round() as i64);
    let (trials_ended, trials_converted) = f
        .trial_conversion(now - time::Duration::days(90), now)
        .await?;
    let since = metrics::add_months(metrics::month_of(now), -(months - 1));
    let [by_plan, by_period, by_country] = f.breakdown(&currency).await?;
    Ok(Json(FinanceOverview {
        configured: ctx.billing.is_some(),
        test_mode: ctx.billing.as_ref().is_some_and(|b| b.stripe.test_mode()),
        other_currencies: f
            .currencies()
            .await?
            .into_iter()
            .filter(|(c, _)| *c != currency)
            .map(|(currency, movements)| CurrencyCount {
                currency,
                movements,
            })
            .collect(),
        sync: f.sync_state().await?,
        mrr,
        arr: mrr * 12,
        mrr_30d_ago: ago,
        paying_customers: customers,
        arpa,
        ltv,
        retention_30d,
        retention_90d,
        trials_ended_90d: trials_ended,
        trials_converted_90d: trials_converted,
        dunning_30d: f.dunning(&currency, now - time::Duration::days(30)).await?,
        disputes_open: f.disputes(None, true, 1, 0).await?.total,
        months: series,
        cash: f.cash_by_month(&currency, since).await?,
        print: f
            .print_revenue_by_month(&currency, since)
            .await?
            .into_iter()
            .map(|(month, amount)| PrintMonth { month, amount })
            .collect(),
        by_plan,
        by_period,
        by_country,
        cohorts: metrics::cohorts(&movements, months.min(12), now),
        currency,
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SyncBody {
    /// Import the whole history again (safe: objects are updated in place).
    #[serde(default)]
    pub full: bool,
}

/// Runs a sync pass with Stripe now.
#[utoipa::path(post, operation_id = "admin_finance_sync", path = "/api/v1/admin/finance/sync", tag = "admin", security(("bearer" = [])),
    request_body = SyncBody,
    responses((status = 200, body = SyncReport), (status = 503, body = texink_contracts::ErrorBody)))]
pub async fn finance_sync(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Json(body): Json<SyncBody>,
) -> Result<Json<SyncReport>, ApiError> {
    admin(&principal)?;
    service(&ctx)?;
    let report = texink_api::finance::sync(&ctx, body.full)
        .await
        .map_err(|e| ApiError::new(ErrorCode::Unavailable, e.to_string()))?;
    record(
        &ctx,
        &principal,
        "finance.sync",
        "finance",
        "stripe",
        "Stripe",
        json!({ "full": body.full, "objects": report.objects, "events": report.events }),
    )
    .await?;
    Ok(Json(report))
}

// --- lists ----------------------------------------------------------------------------

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct FinanceListQuery {
    /// Stripe status; `refunded` for charges with a refund, `ending` and
    /// `trialing_soon` for subscriptions.
    pub status: Option<String>,
    /// Matches the customer's email, an invoice number or an exact id.
    pub q: Option<String>,
    /// Invoices: only open ones after a failed payment.
    pub failed: Option<bool>,
    /// Disputes: only those still open.
    pub open: Option<bool>,
    pub page: Option<i64>,
}

impl FinanceListQuery {
    fn filter(&self) -> ListFilter {
        ListFilter {
            status: self.status.clone().filter(|s| !s.is_empty()),
            q: self.q.clone().filter(|s| !s.trim().is_empty()),
            failed_only: self.failed.unwrap_or(false),
        }
    }
}

#[utoipa::path(get, operation_id = "admin_finance_subscriptions", path = "/api/v1/admin/finance/subscriptions", tag = "admin", security(("bearer" = [])),
    params(FinanceListQuery),
    responses((status = 200, body = Page<FinanceSubscription>)))]
pub async fn list_subscriptions(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Query(q): Query<FinanceListQuery>,
) -> Result<Json<Page<FinanceSubscription>>, ApiError> {
    admin(&principal)?;
    Ok(Json(
        ctx.db
            .finance()
            .subscriptions(None, q.filter().status.as_deref(), PER_PAGE, offset(q.page))
            .await?,
    ))
}

#[utoipa::path(get, operation_id = "admin_finance_invoices", path = "/api/v1/admin/finance/invoices", tag = "admin", security(("bearer" = [])),
    params(FinanceListQuery),
    responses((status = 200, body = Page<FinanceInvoice>)))]
pub async fn list_invoices(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Query(q): Query<FinanceListQuery>,
) -> Result<Json<Page<FinanceInvoice>>, ApiError> {
    admin(&principal)?;
    Ok(Json(
        ctx.db
            .finance()
            .invoices(None, &q.filter(), PER_PAGE, offset(q.page))
            .await?,
    ))
}

#[utoipa::path(get, operation_id = "admin_finance_charges", path = "/api/v1/admin/finance/charges", tag = "admin", security(("bearer" = [])),
    params(FinanceListQuery),
    responses((status = 200, body = Page<FinanceCharge>)))]
pub async fn list_charges(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Query(q): Query<FinanceListQuery>,
) -> Result<Json<Page<FinanceCharge>>, ApiError> {
    admin(&principal)?;
    Ok(Json(
        ctx.db
            .finance()
            .charges(None, &q.filter(), PER_PAGE, offset(q.page))
            .await?,
    ))
}

#[utoipa::path(get, operation_id = "admin_finance_refunds", path = "/api/v1/admin/finance/refunds", tag = "admin", security(("bearer" = [])),
    params(FinanceListQuery),
    responses((status = 200, body = Page<FinanceRefund>)))]
pub async fn list_refunds(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Query(q): Query<FinanceListQuery>,
) -> Result<Json<Page<FinanceRefund>>, ApiError> {
    admin(&principal)?;
    Ok(Json(
        ctx.db
            .finance()
            .refunds(None, PER_PAGE, offset(q.page))
            .await?,
    ))
}

#[utoipa::path(get, operation_id = "admin_finance_disputes", path = "/api/v1/admin/finance/disputes", tag = "admin", security(("bearer" = [])),
    params(FinanceListQuery),
    responses((status = 200, body = Page<FinanceDispute>)))]
pub async fn list_disputes(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Query(q): Query<FinanceListQuery>,
) -> Result<Json<Page<FinanceDispute>>, ApiError> {
    admin(&principal)?;
    Ok(Json(
        ctx.db
            .finance()
            .disputes(None, q.open.unwrap_or(false), PER_PAGE, offset(q.page))
            .await?,
    ))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ExportQuery {
    /// `charges`, `invoices`, `refunds` or `subscriptions`.
    pub kind: String,
}

const EXPORT_LIMIT: i64 = 10_000;

fn money(cents: i64) -> String {
    let sign = if cents < 0 { "-" } else { "" };
    format!("{sign}{}.{:02}", cents.abs() / 100, cents.abs() % 100)
}

fn date(t: Option<OffsetDateTime>) -> String {
    t.and_then(|t| {
        t.format(&time::format_description::well_known::Rfc3339)
            .ok()
    })
    .unwrap_or_default()
}

fn payer_cells(p: &Payer) -> [String; 3] {
    [
        p.customer_id.clone().unwrap_or_default(),
        p.email.clone().unwrap_or_default(),
        p.workspace_name.clone().unwrap_or_default(),
    ]
}

/// Payments, invoices, refunds or subscriptions as CSV, for accounting.
#[utoipa::path(get, operation_id = "admin_finance_export", path = "/api/v1/admin/finance/export.csv", tag = "admin", security(("bearer" = [])),
    params(ExportQuery),
    responses((status = 200, content_type = "text/csv", body = String)))]
pub async fn export_csv(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Query(q): Query<ExportQuery>,
) -> Result<Response, ApiError> {
    admin(&principal)?;
    let f = ctx.db.finance();
    let all = ListFilter::default();
    let (header, rows): (&[&str], Vec<Vec<String>>) = match q.kind.as_str() {
        "charges" => (
            &[
                "id",
                "created",
                "customer",
                "email",
                "workspace",
                "status",
                "currency",
                "amount",
                "refunded",
                "fee",
                "net",
                "card",
                "country",
                "description",
            ],
            f.charges(None, &all, EXPORT_LIMIT, 0)
                .await?
                .items
                .into_iter()
                .map(|c| {
                    let [cus, email, ws] = payer_cells(&c.payer);
                    vec![
                        c.id,
                        date(Some(c.created_at)),
                        cus,
                        email,
                        ws,
                        c.status,
                        c.currency,
                        money(c.amount),
                        money(c.amount_refunded),
                        c.fee.map(money).unwrap_or_default(),
                        c.net.map(money).unwrap_or_default(),
                        c.card_last4.unwrap_or_default(),
                        c.country.unwrap_or_default(),
                        c.description.unwrap_or_default(),
                    ]
                })
                .collect(),
        ),
        "invoices" => (
            &[
                "id",
                "number",
                "created",
                "paid",
                "customer",
                "email",
                "workspace",
                "status",
                "currency",
                "total",
                "paid_amount",
                "remaining",
            ],
            f.invoices(None, &all, EXPORT_LIMIT, 0)
                .await?
                .items
                .into_iter()
                .map(|i| {
                    let [cus, email, ws] = payer_cells(&i.payer);
                    vec![
                        i.id,
                        i.number.unwrap_or_default(),
                        date(Some(i.created_at)),
                        date(i.paid_at),
                        cus,
                        email,
                        ws,
                        i.status,
                        i.currency,
                        money(i.total),
                        money(i.amount_paid),
                        money(i.amount_remaining),
                    ]
                })
                .collect(),
        ),
        "refunds" => (
            &[
                "id",
                "created",
                "charge",
                "customer",
                "email",
                "workspace",
                "status",
                "currency",
                "amount",
                "reason",
            ],
            f.refunds(None, EXPORT_LIMIT, 0)
                .await?
                .items
                .into_iter()
                .map(|r| {
                    let [cus, email, ws] = payer_cells(&r.payer);
                    vec![
                        r.id,
                        date(Some(r.created_at)),
                        r.charge_id.unwrap_or_default(),
                        cus,
                        email,
                        ws,
                        r.status,
                        r.currency,
                        money(r.amount),
                        r.reason.unwrap_or_default(),
                    ]
                })
                .collect(),
        ),
        "subscriptions" => (
            &[
                "id",
                "started",
                "ended",
                "customer",
                "email",
                "workspace",
                "status",
                "plan",
                "interval",
                "quantity",
                "currency",
                "mrr",
                "cancel_at_period_end",
            ],
            f.subscriptions(None, None, EXPORT_LIMIT, 0)
                .await?
                .items
                .into_iter()
                .map(|s| {
                    let [cus, email, ws] = payer_cells(&s.payer);
                    vec![
                        s.id,
                        date(Some(s.started_at)),
                        date(s.ended_at),
                        cus,
                        email,
                        ws,
                        s.status,
                        s.plan.unwrap_or_default(),
                        s.interval,
                        s.quantity.to_string(),
                        s.currency,
                        money(s.mrr),
                        s.cancel_at_period_end.to_string(),
                    ]
                })
                .collect(),
        ),
        _ => {
            return Err(bad(
                "kind is one of charges, invoices, refunds, subscriptions",
            ));
        }
    };
    let mut out = header.join(",");
    out.push('\n');
    for row in rows {
        out.push_str(
            &row.iter()
                .map(|c| csv_field(c))
                .collect::<Vec<_>>()
                .join(","),
        );
        out.push('\n');
    }
    let name = format!("texink-{}.csv", q.kind);
    Ok((
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/csv; charset=utf-8"),
            ),
            (
                header::CONTENT_DISPOSITION,
                HeaderValue::from_str(&format!("attachment; filename=\"{name}\""))
                    .unwrap_or(HeaderValue::from_static("attachment")),
            ),
        ],
        out,
    )
        .into_response())
}

// --- one customer -------------------------------------------------------------------------

/// A plan an operator can move a subscription to.
#[derive(Debug, Serialize, ToSchema)]
pub struct PlanChoice {
    pub plan: String,
    pub display_name: String,
    pub per_seat: bool,
    pub price_monthly_cents: i32,
    pub price_annual_monthly_cents: i32,
}

/// Everything about a workspace's money.
#[derive(Debug, Serialize, ToSchema)]
pub struct WorkspaceBilling {
    pub configured: bool,
    pub customer_id: Option<String>,
    /// The customer in Stripe's dashboard.
    pub stripe_url: Option<String>,
    pub currency: String,
    /// What the workspace adds to MRR now.
    pub mrr: i64,
    /// Successful payments, all time.
    pub lifetime_paid: i64,
    pub lifetime_refunded: i64,
    pub subscriptions: Vec<FinanceSubscription>,
    pub invoices: Vec<FinanceInvoice>,
    pub charges: Vec<FinanceCharge>,
    pub refunds: Vec<FinanceRefund>,
    pub disputes: Vec<FinanceDispute>,
    pub movements: Vec<Movement>,
    pub plans: Vec<PlanChoice>,
}

/// A workspace's subscriptions, invoices, payments, refunds, disputes and
/// MRR history, with the plans it can move to.
#[utoipa::path(get, operation_id = "admin_workspace_billing", path = "/api/v1/admin/workspaces/{id}/billing", tag = "admin", security(("bearer" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, body = WorkspaceBilling)))]
pub async fn workspace_billing(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<WorkspaceBilling>, ApiError> {
    admin(&principal)?;
    let f = ctx.db.finance();
    let customer_id = f.customer_of(id).await?;
    let stripe_url = match (&customer_id, ctx.billing.as_ref()) {
        (Some(c), Some(b)) => Some(format!(
            "https://dashboard.stripe.com/{}customers/{c}",
            if b.stripe.test_mode() { "test/" } else { "" }
        )),
        _ => None,
    };
    let subscriptions = f.subscriptions(Some(id), None, 50, 0).await?.items;
    let (lifetime_paid, lifetime_refunded) = f.lifetime_paid(id).await?;
    let all = ListFilter::default();
    Ok(Json(WorkspaceBilling {
        configured: ctx.billing.is_some(),
        currency: ctx
            .billing
            .as_ref()
            .map_or_else(|| "usd".to_owned(), |b| b.currency.to_ascii_lowercase()),
        mrr: subscriptions.iter().map(|s| s.contribution).sum(),
        lifetime_paid,
        lifetime_refunded,
        invoices: f.invoices(Some(id), &all, 50, 0).await?.items,
        charges: f.charges(Some(id), &all, 50, 0).await?.items,
        refunds: f.refunds(Some(id), 50, 0).await?.items,
        disputes: f.disputes(Some(id), false, 50, 0).await?.items,
        movements: f.movements_of(id).await?,
        plans: ctx
            .db
            .plans()
            .list_all()
            .await?
            .into_iter()
            .filter(|p| p.price_monthly_cents > 0 || p.price_annual_monthly_cents > 0)
            .map(|p| PlanChoice {
                plan: p.plan,
                display_name: p.display_name,
                per_seat: p.per_seat,
                price_monthly_cents: p.price_monthly_cents,
                price_annual_monthly_cents: p.price_annual_monthly_cents,
            })
            .collect(),
        subscriptions,
        customer_id,
        stripe_url,
    }))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct TimelineQuery {
    /// Most entries, 1 to 500. Default 200.
    pub limit: Option<i64>,
}

/// A workspace's history, newest first: for a personal workspace, its
/// owner's account events and activity too.
#[utoipa::path(get, operation_id = "admin_workspace_timeline", path = "/api/v1/admin/workspaces/{id}/timeline", tag = "admin", security(("bearer" = [])),
    params(("id" = Uuid, Path), TimelineQuery),
    responses((status = 200, body = Vec<TimelineEvent>)))]
pub async fn workspace_timeline(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Query(q): Query<TimelineQuery>,
) -> Result<Json<Vec<TimelineEvent>>, ApiError> {
    admin(&principal)?;
    let (_, kind, owner) = ctx.db.admin().workspace(id).await?;
    let owner = owner.filter(|_| kind == "personal");
    Ok(Json(
        ctx.db
            .finance()
            .timeline(owner, id, q.limit.unwrap_or(200).clamp(1, 500))
            .await?,
    ))
}

// --- actions --------------------------------------------------------------------------------

/// What to do with a subscription.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum SubscriptionAction {
    /// Move to another plan and period, prorated.
    ChangePlan {
        plan: String,
        /// `monthly` or `annual`.
        period: String,
        reason: String,
    },
    /// Change the seat count, prorated.
    SetSeats { seats: i32, reason: String },
    /// Cancel at the end of the paid period, or now.
    Cancel { at_period_end: bool, reason: String },
    /// Undo a cancellation planned for the period end.
    Resume { reason: String },
    /// Give free days: the next charge moves out by `days`.
    ExtendTrial { days: i32, reason: String },
    /// Apply a Stripe coupon by its id.
    ApplyCoupon { coupon: String, reason: String },
    /// Stop charging for now (invoices are voided) or start again.
    PauseCollection { paused: bool, reason: String },
}

impl SubscriptionAction {
    fn reason(&self) -> &str {
        match self {
            Self::ChangePlan { reason, .. }
            | Self::SetSeats { reason, .. }
            | Self::Cancel { reason, .. }
            | Self::Resume { reason }
            | Self::ExtendTrial { reason, .. }
            | Self::ApplyCoupon { reason, .. }
            | Self::PauseCollection { reason, .. } => reason,
        }
    }

    fn name(&self) -> &'static str {
        match self {
            Self::ChangePlan { .. } => "change_plan",
            Self::SetSeats { .. } => "set_seats",
            Self::Cancel { .. } => "cancel",
            Self::Resume { .. } => "resume",
            Self::ExtendTrial { .. } => "extend_trial",
            Self::ApplyCoupon { .. } => "apply_coupon",
            Self::PauseCollection { .. } => "pause_collection",
        }
    }
}

fn form(pairs: &[(&str, String)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), v.clone()))
        .collect()
}

/// Changes a subscription in Stripe and in TexInk at once (plan, seats,
/// cancellation, free days, coupon, paused collection).
#[utoipa::path(post, operation_id = "admin_subscription_action", path = "/api/v1/admin/subscriptions/{id}/actions", tag = "admin", security(("bearer" = [])),
    params(("id" = String, Path)), request_body = SubscriptionAction,
    responses((status = 200, body = FinanceSubscription), (status = 400, body = texink_contracts::ErrorBody), (status = 503, body = texink_contracts::ErrorBody)))]
pub async fn subscription_action(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<String>,
    Json(action): Json<SubscriptionAction>,
) -> Result<Json<FinanceSubscription>, ApiError> {
    admin(&principal)?;
    let b = service(&ctx)?;
    let why = reason(action.reason())?;
    let Some((_, workspace)) = ctx.db.finance().subscription(&id).await? else {
        return Err(ApiError::new(ErrorCode::NotFound, "no such subscription"));
    };
    let stripe = &b.stripe;
    let current = stripe.subscription(&id).await.map_err(stripe_failed)?;
    let item = current["items"]["data"][0].clone();
    let item_id = item["id"].as_str().unwrap_or_default().to_owned();
    let mut detail = json!({ "subscription": id, "reason": why });
    let updated = match &action {
        SubscriptionAction::ChangePlan { plan, period, .. } => {
            let limits = ctx
                .db
                .plans()
                .get(plan)
                .await
                .map_err(|_| bad("no such plan"))?;
            let (period_key, interval) = match period.as_str() {
                "monthly" => ("monthly", "month"),
                "annual" => ("annual", "year"),
                _ => return Err(bad("period is monthly or annual")),
            };
            let mut f = form(&[
                ("items[0][id]", item_id.clone()),
                ("proration_behavior", "create_prorations".into()),
                ("metadata[texink_plan]", plan.clone()),
            ]);
            if let Some(price) = texink_api::finance::price_of(b, plan, period_key) {
                f.push(("items[0][price]".into(), price));
            } else {
                // No Stripe price for this plan: an inline price on the
                // subscription's product.
                let cents = if interval == "year" {
                    i64::from(limits.price_annual_monthly_cents) * 12
                } else {
                    i64::from(limits.price_monthly_cents)
                };
                if cents <= 0 {
                    return Err(bad("this plan has no price for that period"));
                }
                let product = item["price"]["product"]
                    .as_str()
                    .map(str::to_owned)
                    .or_else(|| item["price"]["product"]["id"].as_str().map(str::to_owned))
                    .ok_or_else(|| bad("the subscription has no product to price"))?;
                let p = "items[0][price_data]";
                f.extend([
                    (format!("{p}[product]"), product),
                    (format!("{p}[currency]"), b.currency.to_ascii_lowercase()),
                    (format!("{p}[unit_amount]"), cents.to_string()),
                    (format!("{p}[recurring][interval]"), interval.into()),
                ]);
            }
            detail["plan"] = json!(plan);
            detail["period"] = json!(period);
            stripe.update_subscription(&id, &f, None).await
        }
        SubscriptionAction::SetSeats { seats, .. } => {
            if !(1..=10_000).contains(seats) {
                return Err(bad("seats are 1 to 10000"));
            }
            detail["seats"] = json!(seats);
            stripe.set_quantity(&id, &item_id, *seats).await
        }
        SubscriptionAction::Cancel { at_period_end, .. } => {
            detail["at_period_end"] = json!(at_period_end);
            if *at_period_end {
                stripe
                    .update_subscription(
                        &id,
                        &form(&[("cancel_at_period_end", "true".into())]),
                        None,
                    )
                    .await
            } else {
                stripe.cancel_subscription_now(&id).await
            }
        }
        SubscriptionAction::Resume { .. } => {
            stripe
                .update_subscription(
                    &id,
                    &form(&[("cancel_at_period_end", "false".into())]),
                    None,
                )
                .await
        }
        SubscriptionAction::ExtendTrial { days, .. } => {
            if !(1..=365).contains(days) {
                return Err(bad("days are 1 to 365"));
            }
            // From the later of now, the current trial end and the paid
            // period end.
            let from = [
                current["trial_end"].as_i64(),
                current["current_period_end"].as_i64(),
                item["current_period_end"].as_i64(),
                Some(now().unix_timestamp()),
            ]
            .into_iter()
            .flatten()
            .max()
            .unwrap_or_else(|| now().unix_timestamp());
            let until = from + i64::from(*days) * 86_400;
            detail["days"] = json!(days);
            stripe
                .update_subscription(
                    &id,
                    &form(&[
                        ("trial_end", until.to_string()),
                        ("proration_behavior", "none".into()),
                    ]),
                    None,
                )
                .await
        }
        SubscriptionAction::ApplyCoupon { coupon, .. } => {
            let coupon = coupon.trim();
            if coupon.is_empty() || coupon.len() > 200 {
                return Err(bad("give the coupon's id"));
            }
            detail["coupon"] = json!(coupon);
            stripe
                .update_subscription(&id, &form(&[("discounts[0][coupon]", coupon.into())]), None)
                .await
        }
        SubscriptionAction::PauseCollection { paused, .. } => {
            detail["paused"] = json!(paused);
            let f = if *paused {
                form(&[("pause_collection[behavior]", "void".into())])
            } else {
                form(&[("pause_collection", String::new())])
            };
            stripe.update_subscription(&id, &f, None).await
        }
    }
    .map_err(stripe_failed)?;
    texink_api::finance::refresh_subscription(&ctx, b, &updated).await?;
    let label = match workspace {
        Some(w) => crate::workspace_label(&ctx, w).await.unwrap_or_default(),
        None => id.clone(),
    };
    record(
        &ctx,
        &principal,
        &format!("subscription.{}", action.name()),
        "workspace",
        workspace.map_or_else(|| id.clone(), |w| w.to_string()),
        label,
        detail,
    )
    .await?;
    let page = ctx
        .db
        .finance()
        .subscriptions(workspace, None, 100, 0)
        .await?;
    page.items
        .into_iter()
        .find(|s| s.id == id)
        .map(Json)
        .ok_or_else(|| ApiError::new(ErrorCode::NotFound, "no such subscription"))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RefundBody {
    /// Part of the payment to refund, in cents; the rest of it when absent.
    pub amount: Option<i64>,
    /// Kept in the audit log.
    pub reason: String,
    /// Stripe's reason: `requested_by_customer`, `duplicate` or `fraudulent`.
    pub stripe_reason: Option<String>,
}

/// Refunds a payment, in full or in part.
#[utoipa::path(post, operation_id = "admin_refund_charge", path = "/api/v1/admin/charges/{id}/refund", tag = "admin", security(("bearer" = [])),
    params(("id" = String, Path)), request_body = RefundBody,
    responses((status = 200, body = FinanceCharge), (status = 400, body = texink_contracts::ErrorBody)))]
pub async fn refund_charge(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<String>,
    Json(body): Json<RefundBody>,
) -> Result<Json<FinanceCharge>, ApiError> {
    admin(&principal)?;
    let b = service(&ctx)?;
    let why = reason(&body.reason)?;
    let f = ctx.db.finance();
    let Some((amount, refunded, currency, workspace)) = f.charge(&id).await? else {
        return Err(ApiError::new(ErrorCode::NotFound, "no such payment"));
    };
    let left = amount - refunded;
    let wanted = body.amount.unwrap_or(left);
    if wanted <= 0 || wanted > left {
        return Err(bad(format!(
            "refund between 0.01 and {} {currency}",
            money(left)
        )));
    }
    let stripe_reason = match body.stripe_reason.as_deref() {
        None | Some("") => None,
        Some(r @ ("requested_by_customer" | "duplicate" | "fraudulent")) => Some(r),
        Some(_) => return Err(bad("unknown Stripe reason")),
    };
    let reference = texink_contracts::new_id().to_string();
    let refund = b
        .stripe
        .refund_charge(&id, Some(wanted), stripe_reason, &reference)
        .await
        .map_err(stripe_failed)?;
    // Record it at once; the webhook brings the same objects again.
    let event = texink_billing::Event {
        id: format!("admin-refund-{reference}"),
        kind: "refund.created".into(),
        created: now().unix_timestamp(),
        data: texink_billing::EventData { object: refund },
    };
    texink_api::finance::handle_event(&ctx, b, &event).await?;
    if let Ok(charge) = b.stripe.get(&format!("/v1/charges/{id}"), &[]).await {
        let event = texink_billing::Event {
            id: format!("admin-charge-{reference}"),
            kind: "charge.refunded".into(),
            created: now().unix_timestamp(),
            data: texink_billing::EventData { object: charge },
        };
        texink_api::finance::handle_event(&ctx, b, &event).await?;
    }
    let label = match workspace {
        Some(w) => crate::workspace_label(&ctx, w).await.unwrap_or_default(),
        None => id.clone(),
    };
    record(
        &ctx,
        &principal,
        "payment.refund",
        "workspace",
        workspace.map_or_else(|| id.clone(), |w| w.to_string()),
        label,
        json!({ "charge": id, "amount": wanted, "currency": currency, "reason": why }),
    )
    .await?;
    let filter = ListFilter {
        q: Some(id.clone()),
        ..ListFilter::default()
    };
    f.charges(None, &filter, 1, 0)
        .await?
        .items
        .into_iter()
        .next()
        .map(Json)
        .ok_or_else(|| ApiError::new(ErrorCode::NotFound, "no such payment"))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RetryBody {
    pub reason: String,
}

/// Tries to collect an open invoice now, with the card on file.
#[utoipa::path(post, operation_id = "admin_retry_invoice", path = "/api/v1/admin/invoices/{id}/retry", tag = "admin", security(("bearer" = [])),
    params(("id" = String, Path)), request_body = RetryBody,
    responses((status = 200, body = FinanceInvoice), (status = 400, body = texink_contracts::ErrorBody)))]
pub async fn retry_invoice(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<String>,
    Json(body): Json<RetryBody>,
) -> Result<Json<FinanceInvoice>, ApiError> {
    admin(&principal)?;
    let b = service(&ctx)?;
    let why = reason(&body.reason)?;
    let f = ctx.db.finance();
    let Some(workspace) = f.invoice_workspace(&id).await? else {
        return Err(ApiError::new(ErrorCode::NotFound, "no such invoice"));
    };
    let outcome = b.stripe.pay_invoice(&id).await;
    // A declined card still changes the invoice: read it either way.
    let object = match &outcome {
        Ok(invoice) => Some(invoice.clone()),
        Err(_) => b.stripe.get(&format!("/v1/invoices/{id}"), &[]).await.ok(),
    };
    if let Some(object) = object {
        let event = texink_billing::Event {
            id: format!("admin-invoice-{}", texink_contracts::new_id()),
            kind: if outcome.is_ok() {
                "invoice.paid".into()
            } else {
                "invoice.payment_failed".into()
            },
            created: now().unix_timestamp(),
            data: texink_billing::EventData { object },
        };
        texink_api::finance::handle_event(&ctx, b, &event).await?;
    }
    let label = match workspace {
        Some(w) => crate::workspace_label(&ctx, w).await.unwrap_or_default(),
        None => id.clone(),
    };
    record(
        &ctx,
        &principal,
        "invoice.retry",
        "workspace",
        workspace.map_or_else(|| id.clone(), |w| w.to_string()),
        label,
        json!({ "invoice": id, "paid": outcome.is_ok(), "reason": why }),
    )
    .await?;
    outcome.map_err(stripe_failed)?;
    let filter = ListFilter {
        q: Some(id.clone()),
        ..ListFilter::default()
    };
    f.invoices(None, &filter, 1, 0)
        .await?
        .items
        .into_iter()
        .next()
        .map(Json)
        .ok_or_else(|| ApiError::new(ErrorCode::NotFound, "no such invoice"))
}
