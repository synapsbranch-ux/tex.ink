//! Paid plans through Stripe (B1): Checkout to subscribe, the Customer
//! Portal to manage, and webhooks that keep the `subscriptions` table (and
//! so every entitlement) in step with Stripe.

use std::collections::BTreeMap;

use serde_json::Value;
use texink_billing::{Stripe, SubscriptionState};
use texink_db::billing::{BillingPeriod, SubscriptionStatus};
use texink_db::notifications::{Kind, New};
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

use crate::ApiContext;

#[derive(Clone)]
pub struct BillingService {
    pub stripe: Stripe,
    pub webhook_secret: String,
    /// Stripe price ids by `<plan>_<monthly|annual>`.
    pub prices: BTreeMap<String, String>,
    pub currency: String,
    pub grace_days: u32,
    /// Most lifetime licences sold; 0 closes the offer.
    pub lifetime_cap: i64,
    /// Days during which a lifetime licence can be refunded in full.
    pub lifetime_refund_days: u32,
}

impl std::fmt::Debug for BillingService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BillingService")
            .field("currency", &self.currency)
            .finish_non_exhaustive()
    }
}

/// Metadata keys set on Checkout sessions and the subscriptions they make.
pub const META_KIND: &str = "texink_kind";
pub const META_WORKSPACE: &str = "texink_workspace";
pub const META_PLAN: &str = "texink_plan";
pub const KIND_SUBSCRIPTION: &str = "subscription";

pub fn period_key(period: BillingPeriod) -> &'static str {
    match period {
        BillingPeriod::Monthly => "monthly",
        BillingPeriod::Annual => "annual",
    }
}

impl BillingService {
    /// The plan a Stripe price stands for, when it is a configured one.
    pub fn plan_of_price(&self, price: &str) -> Option<String> {
        self.prices
            .iter()
            .find(|(_, id)| id.as_str() == price)
            .and_then(|(key, _)| key.rsplit_once('_').map(|(plan, _)| plan.to_owned()))
    }
}

fn status_of(stripe: &str) -> SubscriptionStatus {
    match stripe {
        "active" => SubscriptionStatus::Active,
        "trialing" => SubscriptionStatus::Trialing,
        "past_due" => SubscriptionStatus::PastDue,
        "unpaid" => SubscriptionStatus::Unpaid,
        "incomplete" => SubscriptionStatus::Incomplete,
        // canceled, incomplete_expired, paused
        _ => SubscriptionStatus::Canceled,
    }
}

/// Handles a Stripe event about subscriptions or their invoices. Unknown
/// events and subscriptions TexInk did not start are ignored.
pub async fn handle_event(
    ctx: &ApiContext,
    b: &BillingService,
    kind: &str,
    object: &Value,
) -> Result<(), texink_db::DbError> {
    match kind {
        "customer.subscription.created"
        | "customer.subscription.updated"
        | "customer.subscription.deleted" => {
            let Some(state) = SubscriptionState::from_object(object) else {
                tracing::warn!(kind, "unreadable subscription event");
                return Ok(());
            };
            sync_subscription(ctx, b, kind, &state).await
        }
        "invoice.payment_failed" => {
            let Some(sub) = texink_billing::invoice_subscription(object) else {
                return Ok(());
            };
            let grace =
                OffsetDateTime::now_utc() + Duration::days(i64::from(b.grace_days.clamp(1, 60)));
            if let Some((workspace, until)) = ctx.db.billing().payment_failed(sub, grace).await? {
                let date = until.date();
                notify(
                    ctx,
                    workspace,
                    "A payment for your plan failed",
                    &format!(
                        "Update your card by {} {}, {} to keep your plan. After that, the workspace moves to the Free plan.",
                        date.month(),
                        date.day(),
                        date.year()
                    ),
                )
                .await;
            }
            Ok(())
        }
        "invoice.paid" | "invoice.payment_succeeded" => {
            let Some(sub) = texink_billing::invoice_subscription(object) else {
                return Ok(());
            };
            if ctx.db.billing().payment_succeeded(sub).await?
                && let Some(workspace) = ctx.db.billing().workspace_of(sub).await?
            {
                notify(
                    ctx,
                    workspace,
                    "Payment received",
                    "Thank you. Your plan continues as before.",
                )
                .await;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Brings the `subscriptions` table (and so entitlements) in line with a
/// subscription read from Stripe, as its webhook would.
pub async fn sync_subscription_state(
    ctx: &ApiContext,
    b: &BillingService,
    s: &SubscriptionState,
) -> Result<(), texink_db::DbError> {
    let kind = if s.status == "canceled" {
        "customer.subscription.deleted"
    } else {
        "customer.subscription.updated"
    };
    sync_subscription(ctx, b, kind, s).await
}

async fn sync_subscription(
    ctx: &ApiContext,
    b: &BillingService,
    kind: &str,
    s: &SubscriptionState,
) -> Result<(), texink_db::DbError> {
    let known = ctx.db.billing().workspace_of(&s.id).await?;
    let workspace = match known {
        Some(id) => id,
        None => {
            if s.metadata.get(META_KIND).map(String::as_str) != Some(KIND_SUBSCRIPTION) {
                return Ok(());
            }
            match s
                .metadata
                .get(META_WORKSPACE)
                .and_then(|w| Uuid::parse_str(w).ok())
            {
                Some(id) => id,
                None => return Ok(()),
            }
        }
    };
    // A price from the Portal names the plan; otherwise the plan chosen at
    // Checkout.
    let plan = s
        .price_id
        .as_deref()
        .and_then(|p| b.plan_of_price(p))
        .or_else(|| s.metadata.get(META_PLAN).cloned());
    let Some(plan) = plan else {
        tracing::warn!(subscription = %s.id, "subscription without a plan");
        return Ok(());
    };
    if ctx.db.plans().get(&plan).await.is_err() {
        tracing::warn!(subscription = %s.id, %plan, "subscription for an unknown plan");
        return Ok(());
    }
    let status = if kind == "customer.subscription.deleted" {
        SubscriptionStatus::Canceled
    } else {
        status_of(&s.status)
    };
    let period = if s.interval == "year" {
        BillingPeriod::Annual
    } else {
        BillingPeriod::Monthly
    };
    let mut period_end = OffsetDateTime::from_unix_timestamp(s.current_period_end)
        .unwrap_or_else(|_| OffsetDateTime::now_utc());
    // A deleted subscription has ended: a canceled one otherwise keeps its
    // rights until the end of the paid period.
    if kind == "customer.subscription.deleted" {
        period_end = period_end.min(OffsetDateTime::now_utc());
    }
    // The grace period starts with the failed invoice; keep it while past due.
    let grace = if status == SubscriptionStatus::PastDue {
        ctx.db.billing().grace_of(&s.id).await?.or_else(|| {
            Some(OffsetDateTime::now_utc() + Duration::days(i64::from(b.grace_days.clamp(1, 60))))
        })
    } else {
        None
    };
    let before = ctx
        .db
        .billing()
        .subscriptions_for(workspace)
        .await?
        .into_iter()
        .next()
        .map(|b| (b.plan, b.status, b.seats, b.cancel_at_period_end));
    ctx.db
        .billing()
        .upsert_subscription(
            workspace,
            &plan,
            status,
            period,
            s.quantity,
            &s.customer,
            &s.id,
            period_end,
            s.cancel_at_period_end,
            grace,
        )
        .await?;
    tracing::info!(subscription = %s.id, %workspace, %plan, ?status, "subscription synced");
    let after = (plan.clone(), status, s.quantity, s.cancel_at_period_end);
    if before.as_ref() != Some(&after) && ctx.db.teams().get(workspace).await.is_ok() {
        // Plan and seat changes belong in the team's audit log.
        let state = serde_json::to_value(status)
            .ok()
            .and_then(|v| v.as_str().map(|v| v.replace('_', " ")))
            .unwrap_or_default();
        let seats = if s.quantity == 1 { "seat" } else { "seats" };
        let mut detail = format!("{plan}, {state}, {} {seats}", s.quantity);
        if s.cancel_at_period_end {
            detail.push_str(", ends at period end");
        }
        if let Err(error) = ctx
            .db
            .teams()
            .record(
                workspace,
                None,
                "subscription_changed",
                None,
                None,
                Some(&detail),
            )
            .await
        {
            tracing::warn!(%error, %workspace, "could not record the subscription change");
        }
    }
    let name = ctx
        .db
        .plans()
        .get(&plan)
        .await
        .map(|p| p.display_name)
        .unwrap_or(plan);
    match (kind, known) {
        ("customer.subscription.created", _) | ("customer.subscription.updated", None)
            if matches!(
                status,
                SubscriptionStatus::Active | SubscriptionStatus::Trialing
            ) =>
        {
            notify(
                ctx,
                workspace,
                &format!("Welcome to {name}"),
                "Your new plan is active.",
            )
            .await;
        }
        ("customer.subscription.deleted", Some(_)) => {
            notify(
                ctx,
                workspace,
                &format!("Your {name} plan has ended"),
                "The workspace is on the Free plan now. Your projects are all still here.",
            )
            .await;
        }
        _ => {}
    }
    Ok(())
}

/// Tells the workspace's billing contacts (in the app, and by email unless
/// they turned billing emails off).
async fn notify(ctx: &ApiContext, workspace: Uuid, title: &str, body: &str) {
    let contacts = match ctx.db.billing().billing_contacts(workspace).await {
        Ok(c) => c,
        Err(error) => {
            tracing::warn!(%error, "no billing contacts");
            return;
        }
    };
    for user in contacts {
        if let Err(error) = ctx
            .db
            .notifications()
            .create(New {
                user_id: user,
                kind: Kind::Billing,
                project_id: None,
                actor_id: None,
                title,
                body,
                url: "/account/plan",
            })
            .await
        {
            tracing::warn!(%error, "could not notify about billing");
        }
    }
}

/// Keeps team seat counts in step with membership (the `billing.seats`
/// job). Returns how many subscriptions changed.
pub async fn sync_seats(ctx: &ApiContext) -> Result<usize, texink_db::DbError> {
    let Some(b) = ctx.billing.as_ref() else {
        return Ok(0);
    };
    let mut changed = 0;
    for (subscription, seats, members) in ctx.db.billing().seat_mismatches().await? {
        let item = match b.stripe.subscription(&subscription).await {
            Ok(object) => object["items"]["data"][0]["id"].as_str().map(str::to_owned),
            Err(error) => {
                tracing::warn!(%error, %subscription, "could not read a subscription");
                continue;
            }
        };
        let Some(item) = item else { continue };
        match b.stripe.set_quantity(&subscription, &item, members).await {
            Ok(object) => {
                if let Some(state) = SubscriptionState::from_object(&object) {
                    sync_subscription(ctx, b, "customer.subscription.updated", &state).await?;
                }
                tracing::info!(%subscription, from = seats, to = members, "seats synced");
                changed += 1;
            }
            Err(error) => tracing::warn!(%error, %subscription, "could not change seats"),
        }
    }
    Ok(changed)
}
