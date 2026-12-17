//! The finance copy of Stripe: every customer, subscription, invoice,
//! charge, refund, dispute and payout is written locally, so the admin
//! console can compute revenue figures (MRR, churn, cash) without asking
//! Stripe.
//!
//! Three paths keep it current:
//! - the webhook ([`handle_event`]) for each event as it happens;
//! - a one-time import of the whole history ([`backfill`]), which also
//!   rebuilds past MRR movements from each subscription's start and end;
//! - a periodic pass ([`sync`]) that replays events the webhook missed
//!   (Stripe keeps 30 days of them) and fills in Stripe's fees.

use serde_json::Value;
use texink_billing::Event;
use texink_db::DbError;
use texink_db::finance::{
    ChargeIn, CustomerIn, DisputeIn, InvoiceIn, PayoutIn, RefundIn, SubscriptionIn,
};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::ApiContext;
use crate::billing::{BillingService, META_PLAN, META_WORKSPACE};

/// Stripe events the finance copy reads. The Stripe webhook endpoint should
/// send all of these (docs/deploy.md).
pub const EVENT_TYPES: &[&str] = &[
    "customer.created",
    "customer.updated",
    "customer.deleted",
    "customer.subscription.created",
    "customer.subscription.updated",
    "customer.subscription.deleted",
    "customer.subscription.paused",
    "customer.subscription.resumed",
    "invoice.created",
    "invoice.finalized",
    "invoice.updated",
    "invoice.paid",
    "invoice.payment_succeeded",
    "invoice.payment_failed",
    "invoice.voided",
    "invoice.marked_uncollectible",
    "charge.succeeded",
    "charge.failed",
    "charge.refunded",
    "charge.updated",
    "charge.captured",
    "charge.refund.updated",
    "refund.created",
    "refund.updated",
    "refund.failed",
    "charge.dispute.created",
    "charge.dispute.updated",
    "charge.dispute.closed",
    "radar.early_fraud_warning.created",
    "radar.early_fraud_warning.updated",
    "payout.created",
    "payout.updated",
    "payout.paid",
    "payout.failed",
    "checkout.session.completed",
    "checkout.session.expired",
    "checkout.session.async_payment_succeeded",
    "checkout.session.async_payment_failed",
];

/// Most objects of one kind the import reads.
const BACKFILL_MAX: usize = 100_000;
/// Fees looked up per pass.
const FEES_PER_PASS: i64 = 200;
/// A pass that has not finished by then is assumed dead.
const LEASE_SECS: i32 = 1800;

#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error(transparent)]
    Db(#[from] DbError),
    #[error(transparent)]
    Stripe(#[from] texink_billing::StripeError),
}

// --- reading Stripe objects ------------------------------------------------------------

fn ts(v: &Value) -> Option<OffsetDateTime> {
    v.as_i64()
        .and_then(|t| OffsetDateTime::from_unix_timestamp(t).ok())
}

/// An expandable field: an id, or an object with one.
fn id_of(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Object(o) => o.get("id").and_then(Value::as_str).map(str::to_owned),
        _ => None,
    }
}

fn text(v: &Value) -> Option<String> {
    v.as_str().filter(|s| !s.is_empty()).map(str::to_owned)
}

fn amount(v: &Value) -> i64 {
    v.as_i64().unwrap_or(0)
}

fn currency(v: &Value) -> String {
    v.as_str().unwrap_or("usd").to_ascii_lowercase()
}

/// Monthly value of `amount` billed every `count` `interval`s.
fn monthly(amount: i64, interval: &str, count: i64) -> i64 {
    let count = count.max(1);
    let per_month = match interval {
        "year" => amount as f64 / 12.0,
        "week" => amount as f64 * 52.0 / 12.0,
        "day" => amount as f64 * 365.0 / 12.0,
        _ => amount as f64,
    } / count as f64;
    per_month.round() as i64
}

/// A coupon's effect on a monthly value.
fn discounted(mrr: i64, coupon: &Value, interval: &str, count: i64) -> i64 {
    if coupon.is_null() || coupon["duration"] == "once" {
        return mrr;
    }
    if let Some(p) = coupon["percent_off"].as_f64() {
        return (mrr as f64 * (100.0 - p).max(0.0) / 100.0).round() as i64;
    }
    if let Some(off) = coupon["amount_off"].as_i64() {
        return (mrr - monthly(off, interval, count)).max(0);
    }
    mrr
}

fn subscription_in(b: &BillingService, o: &Value) -> Option<SubscriptionIn> {
    let id = text(&o["id"])?;
    let customer_id = id_of(&o["customer"])?;
    let items = o["items"]["data"].as_array().cloned().unwrap_or_default();
    let first = items.first().cloned().unwrap_or(Value::Null);
    let price = &first["price"];
    let interval = price["recurring"]["interval"]
        .as_str()
        .unwrap_or("month")
        .to_owned();
    let interval_count = price["recurring"]["interval_count"].as_i64().unwrap_or(1);
    let mut mrr = 0;
    let mut quantity = 0;
    for item in &items {
        let p = &item["price"];
        let unit = p["unit_amount"].as_i64().or_else(|| {
            p["unit_amount_decimal"]
                .as_str()
                .and_then(|d| d.parse::<f64>().ok())
                .map(|d| d.round() as i64)
        });
        let q = item["quantity"].as_i64().unwrap_or(1);
        quantity += q;
        if let Some(unit) = unit {
            mrr += monthly(
                unit * q,
                p["recurring"]["interval"].as_str().unwrap_or("month"),
                p["recurring"]["interval_count"].as_i64().unwrap_or(1),
            );
        }
    }
    // Discounts: the older single `discount`, and `discounts` when expanded.
    mrr = discounted(mrr, &o["discount"]["coupon"], &interval, interval_count);
    for d in o["discounts"].as_array().into_iter().flatten() {
        let coupon = if d["coupon"].is_object() {
            &d["coupon"]
        } else {
            &d["source"]["coupon"]
        };
        mrr = discounted(mrr, coupon, &interval, interval_count);
    }
    let metadata = &o["metadata"];
    let plan = price["id"]
        .as_str()
        .and_then(|p| b.plan_of_price(p))
        .or_else(|| text(&metadata[META_PLAN]));
    let created_at = ts(&o["created"]).unwrap_or_else(OffsetDateTime::now_utc);
    Some(SubscriptionIn {
        id,
        customer_id,
        workspace_id: metadata[META_WORKSPACE]
            .as_str()
            .and_then(|w| Uuid::parse_str(w).ok()),
        status: text(&o["status"]).unwrap_or_else(|| "active".into()),
        plan,
        price_id: text(&price["id"]),
        product_id: id_of(&price["product"]),
        currency: currency(if o["currency"].is_string() {
            &o["currency"]
        } else {
            &price["currency"]
        }),
        interval,
        interval_count: i32::try_from(interval_count).unwrap_or(1),
        quantity: i32::try_from(quantity.max(1)).unwrap_or(1),
        mrr,
        cancel_at_period_end: o["cancel_at_period_end"].as_bool().unwrap_or(false),
        current_period_end: ts(&o["current_period_end"])
            .or_else(|| ts(&first["current_period_end"])),
        trial_end: ts(&o["trial_end"]),
        pause_collection: !o["pause_collection"].is_null(),
        started_at: ts(&o["start_date"]).unwrap_or(created_at),
        canceled_at: ts(&o["canceled_at"]),
        ended_at: ts(&o["ended_at"]),
        cancellation_reason: text(&o["cancellation_details"]["reason"]),
        cancellation_feedback: text(&o["cancellation_details"]["feedback"])
            .or_else(|| text(&o["cancellation_details"]["comment"])),
        created_at,
    })
}

/// What a subscription adds to MRR in its current state. A trial counts
/// once the subscription has paid before: free days given to a paying
/// customer are not churn.
fn contribution_with(s: &SubscriptionIn, paid_before: bool) -> i64 {
    match s.status.as_str() {
        "active" | "past_due" if !s.pause_collection => s.mrr,
        "trialing" if paid_before && !s.pause_collection => s.mrr,
        _ => 0,
    }
}

fn contribution(s: &SubscriptionIn) -> i64 {
    contribution_with(s, false)
}

fn customer_in(o: &Value, deleted: bool) -> Option<CustomerIn> {
    Some(CustomerIn {
        id: text(&o["id"])?,
        workspace_id: o["metadata"][META_WORKSPACE]
            .as_str()
            .and_then(|w| Uuid::parse_str(w).ok()),
        email: text(&o["email"]),
        name: text(&o["name"]),
        country: text(&o["address"]["country"])
            .or_else(|| text(&o["shipping"]["address"]["country"])),
        delinquent: o["delinquent"].as_bool().unwrap_or(false),
        deleted: deleted || o["deleted"].as_bool().unwrap_or(false),
        created_at: ts(&o["created"]),
    })
}

fn invoice_in(o: &Value, failed: bool) -> Option<InvoiceIn> {
    let tax = o["tax"].as_i64().unwrap_or_else(|| {
        o["total_taxes"]
            .as_array()
            .map(|t| t.iter().map(|x| amount(&x["amount"])).sum())
            .unwrap_or(0)
    });
    Some(InvoiceIn {
        id: text(&o["id"])?,
        customer_id: id_of(&o["customer"])?,
        subscription_id: texink_billing::invoice_subscription(o).map(str::to_owned),
        number: text(&o["number"]),
        status: text(&o["status"]).unwrap_or_else(|| "open".into()),
        billing_reason: text(&o["billing_reason"]),
        currency: currency(&o["currency"]),
        subtotal: amount(&o["subtotal"]),
        tax,
        total: amount(&o["total"]),
        amount_due: amount(&o["amount_due"]),
        amount_paid: amount(&o["amount_paid"]),
        amount_remaining: amount(&o["amount_remaining"]),
        attempt_count: o["attempt_count"]
            .as_i64()
            .and_then(|c| i32::try_from(c).ok())
            .unwrap_or(0),
        next_payment_attempt: ts(&o["next_payment_attempt"]),
        hosted_invoice_url: text(&o["hosted_invoice_url"]),
        invoice_pdf: text(&o["invoice_pdf"]),
        period_start: ts(&o["period_start"]),
        period_end: ts(&o["period_end"]),
        created_at: ts(&o["created"]).unwrap_or_else(OffsetDateTime::now_utc),
        paid_at: ts(&o["status_transitions"]["paid_at"]),
        failed,
        failed_at: None,
    })
}

fn charge_in(o: &Value) -> Option<ChargeIn> {
    let card = &o["payment_method_details"]["card"];
    Some(ChargeIn {
        id: text(&o["id"])?,
        customer_id: id_of(&o["customer"]),
        invoice_id: id_of(&o["invoice"]),
        payment_intent_id: id_of(&o["payment_intent"]),
        balance_transaction: id_of(&o["balance_transaction"]),
        amount: amount(&o["amount"]),
        amount_refunded: amount(&o["amount_refunded"]),
        currency: currency(&o["currency"]),
        status: text(&o["status"]).unwrap_or_else(|| "succeeded".into()),
        description: text(&o["description"]),
        failure_code: text(&o["failure_code"]),
        failure_message: text(&o["failure_message"]),
        card_brand: text(&card["brand"]),
        card_last4: text(&card["last4"]),
        country: text(&card["country"])
            .or_else(|| text(&o["billing_details"]["address"]["country"])),
        disputed: o["disputed"].as_bool().unwrap_or(false),
        created_at: ts(&o["created"]).unwrap_or_else(OffsetDateTime::now_utc),
    })
}

fn refund_in(o: &Value) -> Option<RefundIn> {
    Some(RefundIn {
        id: text(&o["id"])?,
        charge_id: id_of(&o["charge"]),
        payment_intent_id: id_of(&o["payment_intent"]),
        amount: amount(&o["amount"]),
        currency: currency(&o["currency"]),
        status: text(&o["status"]).unwrap_or_else(|| "succeeded".into()),
        reason: text(&o["reason"]),
        created_at: ts(&o["created"]).unwrap_or_else(OffsetDateTime::now_utc),
    })
}

fn dispute_in(o: &Value) -> Option<DisputeIn> {
    Some(DisputeIn {
        id: text(&o["id"])?,
        charge_id: id_of(&o["charge"]),
        amount: amount(&o["amount"]),
        currency: currency(&o["currency"]),
        status: text(&o["status"]).unwrap_or_else(|| "needs_response".into()),
        reason: text(&o["reason"]),
        evidence_due_by: ts(&o["evidence_details"]["due_by"]),
        created_at: ts(&o["created"]).unwrap_or_else(OffsetDateTime::now_utc),
    })
}

fn payout_in(o: &Value) -> Option<PayoutIn> {
    Some(PayoutIn {
        id: text(&o["id"])?,
        amount: amount(&o["amount"]),
        currency: currency(&o["currency"]),
        status: text(&o["status"]).unwrap_or_else(|| "pending".into()),
        arrival_date: ts(&o["arrival_date"]),
        created_at: ts(&o["created"]).unwrap_or_else(OffsetDateTime::now_utc),
    })
}

// --- writing ------------------------------------------------------------------------------

/// Links the customer to the workspace it pays for, creating its row.
async fn touch(ctx: &ApiContext, customer: &str, workspace: Option<Uuid>) -> Result<(), DbError> {
    let f = ctx.db.finance();
    let workspace = match workspace {
        Some(w) => Some(w),
        None => f.workspace_of_customer(customer).await?,
    };
    f.touch_customer(customer, workspace).await
}

/// Writes a subscription and records its MRR change at `at`.
pub async fn save_subscription(
    ctx: &ApiContext,
    s: &SubscriptionIn,
    at: OffsetDateTime,
) -> Result<(), DbError> {
    let f = ctx.db.finance();
    touch(ctx, &s.customer_id, s.workspace_id).await?;
    f.upsert_subscription(s).await?;
    let paid = s.status == "trialing" && f.has_paid(&s.id).await?;
    let value = contribution_with(s, paid);
    // An ended subscription left on its end date, at the latest.
    let at = match s.ended_at {
        Some(end) if value == 0 => end.min(at),
        _ => at,
    };
    if let Some(m) = f.set_contribution(&s.id, value, at).await? {
        tracing::info!(subscription = %s.id, kind = %m.kind, delta = m.delta, "MRR movement");
    }
    Ok(())
}

/// Reads one subscription again with its discounts expanded, when the event
/// only names them.
async fn with_discounts(b: &BillingService, o: &Value) -> Value {
    let named = o["discounts"]
        .as_array()
        .is_some_and(|d| d.iter().any(Value::is_string));
    let Some(id) = o["id"].as_str().filter(|_| named) else {
        return o.clone();
    };
    match b
        .stripe
        .get(
            &format!("/v1/subscriptions/{id}"),
            &[("expand[]".into(), "discounts".into())],
        )
        .await
    {
        Ok(full) => full,
        Err(error) => {
            tracing::warn!(%error, subscription = id, "could not read discounts");
            o.clone()
        }
    }
}

/// Writes the object of one Stripe event to the finance copy.
pub async fn handle_event(
    ctx: &ApiContext,
    b: &BillingService,
    event: &Event,
) -> Result<(), DbError> {
    let o = &event.data.object;
    // Never in the future, whatever the clocks say.
    let at = ts(&Value::from(event.created))
        .unwrap_or_else(OffsetDateTime::now_utc)
        .min(OffsetDateTime::now_utc());
    let f = ctx.db.finance();
    let kind = event.kind.as_str();
    match kind {
        "customer.created" | "customer.updated" | "customer.deleted" => {
            if let Some(mut c) = customer_in(o, kind == "customer.deleted") {
                if c.workspace_id.is_none() {
                    c.workspace_id = f.workspace_of_customer(&c.id).await?;
                }
                f.upsert_customer(&c).await?;
            }
        }
        k if k.starts_with("customer.subscription.") => {
            let o = with_discounts(b, o).await;
            if let Some(s) = subscription_in(b, &o) {
                save_subscription(ctx, &s, at).await?;
            }
        }
        k if k.starts_with("invoice.") => {
            if let Some(i) = invoice_in(o, kind == "invoice.payment_failed") {
                touch(ctx, &i.customer_id, None).await?;
                f.upsert_invoice(&i).await?;
            }
        }
        k if k.starts_with("charge.dispute.") => {
            if let Some(d) = dispute_in(o) {
                f.upsert_dispute(&d).await?;
            }
        }
        "charge.refund.updated" | "refund.created" | "refund.updated" | "refund.failed" => {
            if let Some(r) = refund_in(o) {
                f.upsert_refund(&r).await?;
            }
        }
        k if k.starts_with("charge.") => {
            if let Some(c) = charge_in(o) {
                if let Some(customer) = &c.customer_id {
                    touch(ctx, customer, None).await?;
                }
                f.upsert_charge(&c).await?;
            }
            for r in o["refunds"]["data"].as_array().into_iter().flatten() {
                if let Some(r) = refund_in(r) {
                    f.upsert_refund(&r).await?;
                }
            }
        }
        k if k.starts_with("radar.early_fraud_warning.") => {
            if let Some(id) = o["id"].as_str() {
                let charge = &o["charge"];
                ctx.db
                    .ops()
                    .save_fraud_warning(
                        id,
                        id_of(charge).as_deref(),
                        o["fraud_type"].as_str().unwrap_or("unknown"),
                        o["actionable"].as_bool().unwrap_or(false),
                        id_of(&charge["customer"]).as_deref(),
                        charge["amount"].as_i64(),
                        charge["currency"].as_str(),
                        ts(&o["created"]).unwrap_or(at),
                    )
                    .await?;
            }
        }
        k if k.starts_with("payout.") => {
            if let Some(p) = payout_in(o) {
                f.upsert_payout(&p).await?;
            }
        }
        _ => {}
    }
    Ok(())
}

// --- import and periodic sync ----------------------------------------------------------

/// What one sync pass did.
#[derive(Debug, Default, Clone, serde::Serialize, utoipa::ToSchema)]
pub struct SyncReport {
    /// The pass imported the whole history.
    pub backfilled: bool,
    pub objects: usize,
    pub events: usize,
    pub fees: usize,
}

/// One sync pass: the full import the first time (or when `full`), then
/// missed events and Stripe fees. Skipped while another pass runs.
pub async fn sync(ctx: &ApiContext, full: bool) -> Result<SyncReport, SyncError> {
    let Some(b) = ctx.billing.as_ref() else {
        return Ok(SyncReport::default());
    };
    if !ctx.db.finance().take_sync_lease(LEASE_SECS).await? {
        return Ok(SyncReport::default());
    }
    let result = run(ctx, b, full).await;
    ctx.db.finance().release_sync_lease().await?;
    let error = result.as_ref().err().map(ToString::to_string);
    if let Some(e) = &error {
        tracing::warn!(error = %e, "finance sync failed");
        ctx.db.finance().sync_ran(false, None, Some(e)).await?;
    }
    result
}

async fn run(ctx: &ApiContext, b: &BillingService, full: bool) -> Result<SyncReport, SyncError> {
    let f = ctx.db.finance();
    let state = f.sync_state().await?;
    let mut report = SyncReport::default();
    if full || state.backfilled_at.is_none() {
        let started = OffsetDateTime::now_utc().unix_timestamp();
        report.objects = backfill(ctx, b).await?;
        report.backfilled = true;
        // Events from before the import are in it already.
        f.sync_ran(true, Some(started.max(state.events_until)), None)
            .await?;
    } else {
        let (events, until) = replay(ctx, state.events_until).await?;
        report.events = events;
        f.sync_ran(false, Some(until), None).await?;
    }
    report.fees = fees(ctx, b).await?;
    Ok(report)
}

/// Imports every object from Stripe, oldest first, and rebuilds the MRR
/// history of subscriptions seen for the first time: a `new` movement when
/// paying began (after any trial) and a `churn` when it ended. Plan changes
/// before the import are not visible, only the current price.
pub async fn backfill(ctx: &ApiContext, b: &BillingService) -> Result<usize, SyncError> {
    let f = ctx.db.finance();
    let s = &b.stripe;
    let mut count = 0;
    let list = |path: &'static str, extra: Vec<(String, String)>| async move {
        let mut objects = s.list_all(path, &extra, BACKFILL_MAX).await?;
        objects.reverse();
        Ok::<_, texink_billing::StripeError>(objects)
    };

    for o in list("/v1/customers", vec![]).await? {
        if let Some(mut c) = customer_in(&o, false) {
            if c.workspace_id.is_none() {
                c.workspace_id = f.workspace_of_customer(&c.id).await?;
            }
            f.upsert_customer(&c).await?;
            count += 1;
        }
    }

    // Subscriptions: write them all, then replay their history in time
    // order so each movement is classified against the customer's MRR then.
    let mut history: Vec<(OffsetDateTime, String, i64)> = Vec::new();
    let now = OffsetDateTime::now_utc();
    for o in list(
        "/v1/subscriptions",
        vec![
            ("status".into(), "all".into()),
            ("expand[]".into(), "data.discounts".into()),
        ],
    )
    .await?
    {
        let Some(sub) = subscription_in(b, &o) else {
            continue;
        };
        count += 1;
        let known = f.has_subscription(&sub.id).await?;
        touch(ctx, &sub.customer_id, sub.workspace_id).await?;
        f.upsert_subscription(&sub).await?;
        // Stripe is the source of truth: a plan whose webhook was missed is
        // put right on the workspace too.
        if let Some(state) = texink_billing::SubscriptionState::from_object(&o) {
            crate::billing::sync_subscription_state(ctx, b, &state).await?;
        }
        if known {
            let paid = sub.status == "trialing" && f.has_paid(&sub.id).await?;
            history.push((now, sub.id.clone(), contribution_with(&sub, paid)));
            continue;
        }
        let paying_from = match sub.trial_end {
            Some(t) if t > sub.started_at => t,
            _ => sub.started_at,
        };
        match sub.ended_at {
            // Paid for a while, then ended.
            Some(end) if end > paying_from && sub.mrr > 0 => {
                history.push((paying_from, sub.id.clone(), sub.mrr));
                history.push((end, sub.id.clone(), 0));
            }
            Some(_) => {}
            None => {
                let value = contribution(&sub);
                if value > 0 {
                    history.push((paying_from.min(now), sub.id.clone(), value));
                }
            }
        }
    }
    history.sort_by_key(|h| h.0);
    for (at, id, value) in history {
        f.set_contribution(&id, value, at).await?;
    }

    for o in list("/v1/invoices", vec![]).await? {
        // An open invoice that Stripe already tried to charge has failed.
        let failed = o["status"] == "open"
            && (o["attempted"] == true || o["attempt_count"].as_i64().unwrap_or(0) > 0);
        if let Some(mut i) = invoice_in(&o, failed) {
            // The import does not know when it failed: about when it was due.
            i.failed_at = failed.then_some(i.created_at);
            touch(ctx, &i.customer_id, None).await?;
            f.upsert_invoice(&i).await?;
            count += 1;
        }
    }
    for o in list("/v1/charges", vec![]).await? {
        if let Some(c) = charge_in(&o) {
            if let Some(customer) = &c.customer_id {
                touch(ctx, customer, None).await?;
            }
            f.upsert_charge(&c).await?;
            count += 1;
        }
    }
    for o in list("/v1/refunds", vec![]).await? {
        if let Some(r) = refund_in(&o) {
            f.upsert_refund(&r).await?;
            count += 1;
        }
    }
    for o in list("/v1/disputes", vec![]).await? {
        if let Some(d) = dispute_in(&o) {
            f.upsert_dispute(&d).await?;
            count += 1;
        }
    }
    for o in list("/v1/payouts", vec![]).await? {
        if let Some(p) = payout_in(&o) {
            f.upsert_payout(&p).await?;
            count += 1;
        }
    }
    tracing::info!(objects = count, "Stripe history imported");
    Ok(count)
}

/// Replays events since `since` (Unix time) that were not processed yet,
/// oldest first. Returns how many ran and the newest event time seen.
async fn replay(ctx: &ApiContext, since: i64) -> Result<(usize, i64), SyncError> {
    let Some(b) = ctx.billing.as_ref() else {
        return Ok((0, since));
    };
    let mut params = vec![("created[gt]".to_owned(), since.to_string())];
    for t in EVENT_TYPES {
        params.push(("types[]".into(), (*t).into()));
    }
    let mut events = b.stripe.list_all("/v1/events", &params, 10_000).await?;
    events.reverse();
    let mut until = since;
    let mut ran = 0;
    for raw in events {
        let Ok(event) = serde_json::from_value::<Event>(raw) else {
            continue;
        };
        until = until.max(event.created);
        if !ctx.db.github().first_delivery("stripe", &event.id).await? {
            continue;
        }
        if let Err(error) = crate::routes::billing::process_stripe_event(ctx, &event).await {
            ctx.db.github().forget_delivery("stripe", &event.id).await?;
            return Err(error.into());
        }
        ran += 1;
    }
    Ok((ran, until))
}

/// Fills in Stripe's fee and net amount of recent payments.
async fn fees(ctx: &ApiContext, b: &BillingService) -> Result<usize, SyncError> {
    let f = ctx.db.finance();
    let mut done = 0;
    for (charge, bt) in f.charges_without_fee(FEES_PER_PASS).await? {
        match b
            .stripe
            .get(&format!("/v1/balance_transactions/{bt}"), &[])
            .await
        {
            Ok(t) => {
                f.set_charge_fee(&charge, amount(&t["fee"]), amount(&t["net"]))
                    .await?;
                done += 1;
            }
            Err(error) => {
                tracing::warn!(%error, %charge, "no balance transaction");
            }
        }
    }
    Ok(done)
}

/// The price ids configured per plan, for the console's plan change.
pub fn price_of(b: &BillingService, plan: &str, period: &str) -> Option<String> {
    b.prices.get(&format!("{plan}_{period}")).cloned()
}

/// Re-reads one subscription from Stripe into the finance copy (after an
/// admin action, without waiting for the webhook).
pub async fn refresh_subscription(
    ctx: &ApiContext,
    b: &BillingService,
    object: &Value,
) -> Result<(), DbError> {
    let o = with_discounts(b, object).await;
    if let Some(s) = subscription_in(b, &o) {
        save_subscription(ctx, &s, OffsetDateTime::now_utc()).await?;
    }
    if let Some(state) = texink_billing::SubscriptionState::from_object(&o) {
        crate::billing::sync_subscription_state(ctx, b, &state).await?;
    }
    Ok(())
}

/// Monthly values by plan, for tests and the console's estimates.
pub fn monthly_value(amount: i64, interval: &str, count: i64) -> i64 {
    monthly(amount, interval, count)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;

    #[test]
    fn monthly_values() {
        assert_eq!(monthly(1200, "month", 1), 1200);
        assert_eq!(monthly(12000, "year", 1), 1000);
        assert_eq!(monthly(3000, "month", 3), 1000);
        assert_eq!(monthly(100, "week", 1), 433);
    }

    #[test]
    fn coupons() {
        let pct = serde_json::json!({ "percent_off": 25.0, "duration": "forever" });
        assert_eq!(discounted(1000, &pct, "month", 1), 750);
        let off = serde_json::json!({ "amount_off": 1200, "duration": "repeating" });
        assert_eq!(discounted(1000, &off, "year", 1), 900);
        let once = serde_json::json!({ "percent_off": 50.0, "duration": "once" });
        assert_eq!(discounted(1000, &once, "month", 1), 1000);
    }

    #[test]
    fn contribution_follows_status() {
        let b = BillingService {
            stripe: texink_billing::Stripe::new("sk", "http://127.0.0.1:1").unwrap(),
            webhook_secret: String::new(),
            prices: BTreeMap::new(),
            currency: "usd".into(),
            grace_days: 7,
            lifetime_cap: 0,
            lifetime_refund_days: 0,
        };
        let o = serde_json::json!({
            "id": "sub_1", "customer": "cus_1", "status": "trialing", "created": 1,
            "start_date": 1, "trial_end": 100, "metadata": { "texink_plan": "pro" },
            "items": { "data": [{ "quantity": 2, "price": {
                "id": "price_x", "unit_amount": 900, "currency": "eur",
                "recurring": { "interval": "month", "interval_count": 1 } } }] }
        });
        let mut s = subscription_in(&b, &o).unwrap();
        assert_eq!(s.mrr, 1800);
        assert_eq!(s.currency, "eur");
        assert_eq!(s.plan.as_deref(), Some("pro"));
        assert_eq!(contribution(&s), 0);
        s.status = "past_due".into();
        assert_eq!(contribution(&s), 1800);
    }
}
