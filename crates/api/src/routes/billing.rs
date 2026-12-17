//! Paid plans: the caller's subscription, Stripe Checkout to subscribe,
//! the Customer Portal to manage, and the Stripe webhook (shared with
//! printed copies).

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use texink_auth::Principal;
use texink_contracts::{ApiError, ErrorCode};
use texink_db::billing::{BillingPeriod, SubscriptionStatus};
use time::OffsetDateTime;
use utoipa::ToSchema;

use crate::billing::{
    BillingService, KIND_SUBSCRIPTION, META_KIND, META_PLAN, META_WORKSPACE, period_key,
};
use crate::{ApiContext, CurrentUser};

pub fn router() -> Router<ApiContext> {
    Router::new()
        .route("/me/billing", get(get_billing))
        .route("/me/billing/checkout", post(start_checkout))
        .route("/me/billing/portal", post(open_portal))
        .route("/integrations/stripe/webhook", post(stripe_webhook))
}

fn service(ctx: &ApiContext) -> Result<&BillingService, ApiError> {
    ctx.billing.as_ref().ok_or_else(|| {
        ApiError::new(
            ErrorCode::Unavailable,
            "paid plans are not set up on this installation",
        )
    })
}

/// Paying needs a person in a browser, not an access token.
pub(crate) fn require_session(principal: &Principal) -> Result<(), ApiError> {
    if matches!(principal.via, texink_auth::AuthMethod::Token { .. }) {
        return Err(ApiError::new(
            ErrorCode::Forbidden,
            "manage billing from the TexInk website",
        ));
    }
    Ok(())
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SubscriptionView {
    pub plan: String,
    pub plan_name: String,
    /// `monthly` or `annual`.
    pub period: String,
    pub seats: i32,
    /// `active`, `trialing`, `past_due`, `unpaid`, `incomplete` or `canceled`.
    pub status: String,
    #[serde(with = "time::serde::rfc3339")]
    pub current_period_end: OffsetDateTime,
    pub cancel_at_period_end: bool,
    /// Set after a failed payment: the plan holds until then.
    #[serde(with = "time::serde::rfc3339::option")]
    pub grace_until: Option<OffsetDateTime>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct BillingInfo {
    /// Paid plans can be bought on this installation.
    pub available: bool,
    /// The personal workspace's current subscription, if any.
    pub subscription: Option<SubscriptionView>,
    /// A Stripe customer exists, so the Customer Portal can open (invoices,
    /// card, cancel).
    pub can_manage: bool,
}

fn status_name(s: SubscriptionStatus) -> &'static str {
    match s {
        SubscriptionStatus::Incomplete => "incomplete",
        SubscriptionStatus::Trialing => "trialing",
        SubscriptionStatus::Active => "active",
        SubscriptionStatus::PastDue => "past_due",
        SubscriptionStatus::Canceled => "canceled",
        SubscriptionStatus::Unpaid => "unpaid",
    }
}

/// The caller's subscription (personal workspace) and what they can do.
#[utoipa::path(get, path = "/api/v1/me/billing", tag = "billing", security(("bearer" = [])),
    responses((status = 200, body = BillingInfo)))]
pub async fn get_billing(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<BillingInfo>, ApiError> {
    let workspace = ctx
        .db
        .users()
        .personal_workspace(principal.user_id())
        .await?;
    Ok(Json(billing_info(&ctx, workspace).await?))
}

/// The billing state of a workspace.
pub(crate) async fn billing_info(
    ctx: &ApiContext,
    workspace: uuid::Uuid,
) -> Result<BillingInfo, ApiError> {
    let subs = ctx.db.billing().subscriptions_for(workspace).await?;
    // The live one first; else the most recent.
    let current = subs
        .iter()
        .find(|s| s.status != SubscriptionStatus::Canceled)
        .or_else(|| subs.iter().max_by_key(|s| s.current_period_end));
    let subscription = match current {
        Some(s) => Some(SubscriptionView {
            plan_name: ctx
                .db
                .plans()
                .get(&s.plan)
                .await
                .map(|p| p.display_name)
                .unwrap_or_else(|_| s.plan.clone()),
            plan: s.plan.clone(),
            period: period_key(s.period).to_owned(),
            seats: s.seats,
            status: status_name(s.status).to_owned(),
            current_period_end: s.current_period_end,
            cancel_at_period_end: s.cancel_at_period_end,
            grace_until: s.grace_until,
        }),
        None => None,
    };
    let can_manage =
        ctx.billing.is_some() && ctx.db.billing().customer_for(workspace).await?.is_some();
    Ok(BillingInfo {
        available: ctx.billing.is_some(),
        subscription,
        can_manage,
    })
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CheckoutRequest {
    pub plan: String,
    /// `monthly` or `annual`.
    pub period: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RedirectUrl {
    /// Send the browser here (Stripe).
    pub url: String,
}

/// Starts Stripe Checkout for a personal plan. A workspace with a live
/// subscription changes it in the Customer Portal instead.
#[utoipa::path(post, path = "/api/v1/me/billing/checkout", tag = "billing", security(("bearer" = [])),
    request_body = CheckoutRequest,
    responses((status = 200, body = RedirectUrl), (status = 400, body = texink_contracts::ErrorBody),
        (status = 409, body = texink_contracts::ErrorBody), (status = 503, body = texink_contracts::ErrorBody)))]
pub async fn start_checkout(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Json(body): Json<CheckoutRequest>,
) -> Result<Json<RedirectUrl>, ApiError> {
    let plan = ctx
        .db
        .plans()
        .get(&body.plan)
        .await
        .map_err(|_| ApiError::new(ErrorCode::BadRequest, "no such plan"))?;
    if plan.per_seat {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            "team plans are bought for a team workspace",
        ));
    }
    let workspace = ctx
        .db
        .users()
        .personal_workspace(principal.user_id())
        .await?;
    let url = checkout(
        &ctx,
        &principal,
        workspace,
        &plan,
        &body.period,
        1,
        "/account/plan",
    )
    .await?;
    Ok(Json(RedirectUrl { url }))
}

/// Starts Stripe Checkout for `plan` on `workspace` with `quantity` seats,
/// returning to `return_path`. A workspace with a live subscription changes
/// it in the Customer Portal instead.
pub(crate) async fn checkout(
    ctx: &ApiContext,
    principal: &Principal,
    workspace: uuid::Uuid,
    plan: &texink_db::plans::PlanLimits,
    period: &str,
    quantity: i32,
    return_path: &str,
) -> Result<String, ApiError> {
    require_session(principal)?;
    let b = service(ctx)?;
    ctx.limits.check(
        crate::ratelimit::Bucket::TokenAdmin,
        &format!("billing:{}", principal.user_id()),
    )?;
    let period = match period {
        "monthly" => BillingPeriod::Monthly,
        "annual" => BillingPeriod::Annual,
        _ => {
            return Err(ApiError::new(
                ErrorCode::BadRequest,
                "period must be monthly or annual",
            ));
        }
    };
    let cents = match period {
        BillingPeriod::Monthly => plan.price_monthly_cents,
        BillingPeriod::Annual => plan.price_annual_monthly_cents * 12,
    };
    if cents <= 0 {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            "this plan is free: nothing to pay",
        ));
    }
    let subs = ctx.db.billing().subscriptions_for(workspace).await?;
    if subs.iter().any(|s| {
        !matches!(
            s.status,
            SubscriptionStatus::Canceled | SubscriptionStatus::Incomplete
        )
    }) {
        return Err(ApiError::new(
            ErrorCode::Conflict,
            "there is already a plan: change it from Manage billing",
        ));
    }
    let customer = ctx.db.billing().customer_for(workspace).await?;
    let key = format!("{}_{}", plan.plan, period_key(period));
    let interval = match period {
        BillingPeriod::Monthly => "month",
        BillingPeriod::Annual => "year",
    };
    let name = format!("TexInk {}", plan.display_name);
    let price = match b.prices.get(&key) {
        Some(id) => texink_billing::PlanPrice::Id(id),
        None => texink_billing::PlanPrice::Inline {
            amount: i64::from(cents),
            currency: &b.currency,
            interval,
            name: &name,
        },
    };
    let reference = texink_contracts::new_id().to_string();
    let workspace_text = workspace.to_string();
    let success = format!("{}{return_path}?checkout=success", ctx.public_url);
    let cancel = format!("{}{return_path}", ctx.public_url);
    let session = b
        .stripe
        .create_subscription_checkout(&texink_billing::SubscriptionCheckout {
            price,
            quantity: quantity.max(1),
            customer: customer.as_deref(),
            customer_email: Some(principal.user.email.as_str()).filter(|e| !e.is_empty()),
            success_url: &success,
            cancel_url: &cancel,
            reference: &reference,
            metadata: &[
                (META_KIND, KIND_SUBSCRIPTION),
                (META_WORKSPACE, &workspace_text),
                (META_PLAN, &plan.plan),
            ],
        })
        .await
        .map_err(stripe_error)?;
    session
        .url
        .ok_or_else(|| ApiError::internal("Stripe returned no Checkout URL"))
}

/// Opens the Stripe Customer Portal: change plan, card, invoices, cancel.
#[utoipa::path(post, path = "/api/v1/me/billing/portal", tag = "billing", security(("bearer" = [])),
    responses((status = 200, body = RedirectUrl), (status = 404, body = texink_contracts::ErrorBody),
        (status = 503, body = texink_contracts::ErrorBody)))]
pub async fn open_portal(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<RedirectUrl>, ApiError> {
    let workspace = ctx
        .db
        .users()
        .personal_workspace(principal.user_id())
        .await?;
    let url = portal(&ctx, &principal, workspace, "/account/plan").await?;
    Ok(Json(RedirectUrl { url }))
}

/// The Customer Portal of `workspace`, returning to `return_path`.
pub(crate) async fn portal(
    ctx: &ApiContext,
    principal: &Principal,
    workspace: uuid::Uuid,
    return_path: &str,
) -> Result<String, ApiError> {
    require_session(principal)?;
    let b = service(ctx)?;
    let customer = ctx
        .db
        .billing()
        .customer_for(workspace)
        .await?
        .ok_or_else(|| ApiError::not_found("billing account"))?;
    b.stripe
        .create_portal(&customer, &format!("{}{return_path}", ctx.public_url))
        .await
        .map_err(stripe_error)
}

fn stripe_error(error: texink_billing::StripeError) -> ApiError {
    tracing::warn!(%error, "Stripe call failed");
    ApiError::new(
        ErrorCode::Unavailable,
        "the payment service could not be reached; try again in a moment",
    )
}

/// Stripe's webhook: subscriptions, their invoices, and payments of print
/// orders. Signed and processed once.
#[utoipa::path(post, path = "/api/v1/integrations/stripe/webhook", tag = "billing",
    responses((status = 200), (status = 400)))]
pub async fn stripe_webhook(
    State(ctx): State<ApiContext>,
    headers: HeaderMap,
    body: Bytes,
) -> StatusCode {
    let secret = match (&ctx.billing, &ctx.print) {
        (Some(b), _) => b.webhook_secret.clone(),
        (None, Some(p)) => p.webhook_secret.clone(),
        (None, None) => return StatusCode::NOT_FOUND,
    };
    let signature = headers
        .get("stripe-signature")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let now = OffsetDateTime::now_utc().unix_timestamp();
    let Some(event) = texink_billing::verify_webhook(&secret, &body, signature, now) else {
        return StatusCode::BAD_REQUEST;
    };
    match ctx.db.github().first_delivery("stripe", &event.id).await {
        Ok(true) => {}
        Ok(false) => return StatusCode::OK,
        Err(error) => {
            tracing::warn!(%error, "Stripe delivery not recorded");
            return StatusCode::INTERNAL_SERVER_ERROR;
        }
    }
    match process_stripe_event(&ctx, &event).await {
        Ok(()) => StatusCode::OK,
        Err(error) => {
            tracing::warn!(%error, kind = %event.kind, "Stripe webhook failed");
            // Let Stripe retry.
            let _ = ctx.db.github().forget_delivery("stripe", &event.id).await;
            StatusCode::INTERNAL_SERVER_ERROR
        }
    }
}

/// Runs one Stripe event through every handler: print orders, lifetime
/// licences or subscriptions, then the finance copy, which reads them all.
/// Used by the webhook and by the finance sync when it replays events the
/// webhook missed.
pub async fn process_stripe_event(
    ctx: &ApiContext,
    event: &texink_billing::Event,
) -> Result<(), texink_db::DbError> {
    route_stripe_event(ctx, event).await?;
    if let Some(b) = ctx.billing.as_ref() {
        crate::finance::handle_event(ctx, b, event).await?;
    }
    Ok(())
}

/// Routes one verified Stripe event to print orders, lifetime licences or
/// subscriptions.
async fn route_stripe_event(
    ctx: &ApiContext,
    event: &texink_billing::Event,
) -> Result<(), texink_db::DbError> {
    let object = &event.data.object;
    if object["metadata"][META_KIND] == "print_order" {
        if ctx.print.is_some() {
            super::print::handle_stripe_event(ctx, &event.kind, object).await?;
        }
        return Ok(());
    }
    if super::lifetime::is_lifetime_event(object) || event.kind == "charge.refunded" {
        super::lifetime::handle_stripe_event(ctx, &event.kind, object).await?;
        if event.kind != "charge.refunded" {
            return Ok(());
        }
    }
    if let Some(b) = ctx.billing.as_ref() {
        crate::billing::handle_event(ctx, b, &event.kind, object).await?;
    }
    Ok(())
}
