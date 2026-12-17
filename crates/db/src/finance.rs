//! Finance: the local copy of Stripe objects (customers, subscriptions,
//! invoices, charges, refunds, disputes, payouts), the MRR movements derived
//! from subscription changes, and the queries behind the admin finance
//! pages. Amounts are in the currency's smallest unit.

use serde::Serialize;
use sqlx::PgPool;
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::DbResult;
use crate::admin::Page;

// --- objects as written by the sync ---------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct CustomerIn {
    pub id: String,
    pub workspace_id: Option<Uuid>,
    pub email: Option<String>,
    pub name: Option<String>,
    pub country: Option<String>,
    pub delinquent: bool,
    pub deleted: bool,
    pub created_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone)]
pub struct SubscriptionIn {
    pub id: String,
    pub customer_id: String,
    pub workspace_id: Option<Uuid>,
    pub status: String,
    pub plan: Option<String>,
    pub price_id: Option<String>,
    pub product_id: Option<String>,
    pub currency: String,
    pub interval: String,
    pub interval_count: i32,
    pub quantity: i32,
    pub mrr: i64,
    pub cancel_at_period_end: bool,
    pub current_period_end: Option<OffsetDateTime>,
    pub trial_end: Option<OffsetDateTime>,
    pub pause_collection: bool,
    pub started_at: OffsetDateTime,
    pub canceled_at: Option<OffsetDateTime>,
    pub ended_at: Option<OffsetDateTime>,
    pub cancellation_reason: Option<String>,
    pub cancellation_feedback: Option<String>,
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone)]
pub struct InvoiceIn {
    pub id: String,
    pub customer_id: String,
    pub subscription_id: Option<String>,
    pub number: Option<String>,
    pub status: String,
    pub billing_reason: Option<String>,
    pub currency: String,
    pub subtotal: i64,
    pub tax: i64,
    pub total: i64,
    pub amount_due: i64,
    pub amount_paid: i64,
    pub amount_remaining: i64,
    pub attempt_count: i32,
    pub next_payment_attempt: Option<OffsetDateTime>,
    pub hosted_invoice_url: Option<String>,
    pub invoice_pdf: Option<String>,
    pub period_start: Option<OffsetDateTime>,
    pub period_end: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
    pub paid_at: Option<OffsetDateTime>,
    /// The event reports a failed attempt.
    pub failed: bool,
    /// When it failed, if not now (an import).
    pub failed_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone)]
pub struct ChargeIn {
    pub id: String,
    pub customer_id: Option<String>,
    pub invoice_id: Option<String>,
    pub payment_intent_id: Option<String>,
    pub balance_transaction: Option<String>,
    pub amount: i64,
    pub amount_refunded: i64,
    pub currency: String,
    pub status: String,
    pub description: Option<String>,
    pub failure_code: Option<String>,
    pub failure_message: Option<String>,
    pub card_brand: Option<String>,
    pub card_last4: Option<String>,
    pub country: Option<String>,
    pub disputed: bool,
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone)]
pub struct RefundIn {
    pub id: String,
    pub charge_id: Option<String>,
    pub payment_intent_id: Option<String>,
    pub amount: i64,
    pub currency: String,
    pub status: String,
    pub reason: Option<String>,
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone)]
pub struct DisputeIn {
    pub id: String,
    pub charge_id: Option<String>,
    pub amount: i64,
    pub currency: String,
    pub status: String,
    pub reason: Option<String>,
    pub evidence_due_by: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone)]
pub struct PayoutIn {
    pub id: String,
    pub amount: i64,
    pub currency: String,
    pub status: String,
    pub arrival_date: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
}

/// How far the sync has come.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SyncState {
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub backfilled_at: Option<OffsetDateTime>,
    /// Stripe events up to this Unix time are processed.
    pub events_until: i64,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub last_run_at: Option<OffsetDateTime>,
    pub last_error: Option<String>,
}

/// One MRR change.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Movement {
    pub subscription_id: String,
    pub customer_id: String,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub at: OffsetDateTime,
    /// `new`, `expansion`, `contraction`, `churn` or `reactivation`.
    pub kind: String,
    pub delta: i64,
    pub currency: String,
    pub plan: Option<String>,
}

// --- rows as the console shows them ------------------------------------------------

/// Who pays: the Stripe customer and the TexInk workspace behind it.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Payer {
    pub customer_id: Option<String>,
    pub email: Option<String>,
    pub workspace_id: Option<Uuid>,
    pub workspace_name: Option<String>,
    /// `personal` or `team`.
    pub workspace_kind: Option<String>,
    /// Owner of a personal workspace, to open their page.
    pub owner_id: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct FinanceSubscription {
    pub id: String,
    pub payer: Payer,
    pub status: String,
    pub plan: Option<String>,
    pub currency: String,
    pub interval: String,
    pub interval_count: i32,
    pub quantity: i32,
    pub mrr: i64,
    pub contribution: i64,
    pub cancel_at_period_end: bool,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub current_period_end: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub trial_end: Option<OffsetDateTime>,
    pub pause_collection: bool,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub started_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub canceled_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub ended_at: Option<OffsetDateTime>,
    pub cancellation_reason: Option<String>,
    pub cancellation_feedback: Option<String>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct FinanceInvoice {
    pub id: String,
    pub payer: Payer,
    pub subscription_id: Option<String>,
    pub number: Option<String>,
    pub status: String,
    pub billing_reason: Option<String>,
    pub currency: String,
    pub total: i64,
    pub amount_due: i64,
    pub amount_paid: i64,
    pub amount_remaining: i64,
    pub attempt_count: i32,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub next_payment_attempt: Option<OffsetDateTime>,
    pub hosted_invoice_url: Option<String>,
    pub invoice_pdf: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub paid_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub first_failed_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct FinanceCharge {
    pub id: String,
    pub payer: Payer,
    pub invoice_id: Option<String>,
    pub amount: i64,
    pub amount_refunded: i64,
    pub currency: String,
    pub status: String,
    pub description: Option<String>,
    pub failure_message: Option<String>,
    pub card_brand: Option<String>,
    pub card_last4: Option<String>,
    pub country: Option<String>,
    pub fee: Option<i64>,
    pub net: Option<i64>,
    pub disputed: bool,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct FinanceRefund {
    pub id: String,
    pub payer: Payer,
    pub charge_id: Option<String>,
    pub amount: i64,
    pub currency: String,
    pub status: String,
    pub reason: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct FinanceDispute {
    pub id: String,
    pub payer: Payer,
    pub charge_id: Option<String>,
    pub amount: i64,
    pub currency: String,
    pub status: String,
    pub reason: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub evidence_due_by: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
}

/// Money in one month.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct CashMonth {
    /// `YYYY-MM`.
    pub month: String,
    /// Successful payments.
    pub gross: i64,
    pub refunds: i64,
    /// Stripe fees, where known.
    pub fees: i64,
    /// Disputes lost.
    pub disputes_lost: i64,
    /// `gross - refunds - fees - disputes_lost`.
    pub net: i64,
    pub payments: i64,
}

/// MRR and paying customers for one group (plan, period, country).
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Slice {
    pub key: String,
    pub mrr: i64,
    pub customers: i64,
}

/// Failed payments: at risk now, recovered and lost lately.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Dunning {
    pub at_risk: i64,
    pub at_risk_invoices: i64,
    pub recovered: i64,
    pub recovered_invoices: i64,
    pub lost: i64,
    pub lost_invoices: i64,
}

#[derive(Debug, Default, Clone)]
pub struct ListFilter {
    pub status: Option<String>,
    pub q: Option<String>,
    pub failed_only: bool,
}

pub struct Finance<'a> {
    pub(crate) pool: &'a PgPool,
}

/// The payer columns, joined from `stripe_customers c` and `workspaces w`.
macro_rules! payer {
    ($r:expr) => {
        Payer {
            customer_id: $r.customer_id,
            email: $r.email,
            workspace_id: $r.workspace_id,
            workspace_name: $r.workspace_name,
            workspace_kind: $r.workspace_kind,
            owner_id: $r.owner_id,
        }
    };
}

impl Finance<'_> {
    // --- sync state ---------------------------------------------------------------

    pub async fn sync_state(&self) -> DbResult<SyncState> {
        Ok(sqlx::query_as!(
            SyncState,
            "SELECT backfilled_at, events_until, last_run_at, last_error FROM stripe_sync_state"
        )
        .fetch_one(self.pool)
        .await?)
    }

    /// Takes the sync lease for `secs`; false while another pass holds it.
    pub async fn take_sync_lease(&self, secs: i32) -> DbResult<bool> {
        Ok(sqlx::query!(
            "UPDATE stripe_sync_state SET running_until = now() + make_interval(secs => $1)
             WHERE running_until IS NULL OR running_until < now()",
            f64::from(secs)
        )
        .execute(self.pool)
        .await?
        .rows_affected()
            == 1)
    }

    pub async fn release_sync_lease(&self) -> DbResult<()> {
        sqlx::query!("UPDATE stripe_sync_state SET running_until = NULL")
            .execute(self.pool)
            .await?;
        Ok(())
    }

    pub async fn sync_ran(
        &self,
        backfilled: bool,
        events_until: Option<i64>,
        error: Option<&str>,
    ) -> DbResult<()> {
        sqlx::query!(
            "UPDATE stripe_sync_state SET
                last_run_at = now(), last_error = $1,
                backfilled_at = CASE WHEN $2 THEN now() ELSE backfilled_at END,
                events_until = GREATEST(events_until, COALESCE($3, events_until))",
            error,
            backfilled,
            events_until
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    // --- writes from the sync ---------------------------------------------------------

    /// The workspace a Stripe customer pays for, from TexInk's subscriptions.
    pub async fn workspace_of_customer(&self, customer: &str) -> DbResult<Option<Uuid>> {
        Ok(sqlx::query_scalar!(
            "SELECT workspace_id FROM subscriptions WHERE stripe_customer_id = $1
             UNION ALL
             SELECT workspace_id FROM stripe_customers WHERE id = $1 AND workspace_id IS NOT NULL
             LIMIT 1",
            customer
        )
        .fetch_optional(self.pool)
        .await?
        .flatten())
    }

    pub async fn upsert_customer(&self, c: &CustomerIn) -> DbResult<()> {
        sqlx::query!(
            "INSERT INTO stripe_customers
                (id, workspace_id, email, name, country, delinquent, deleted, created_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, COALESCE($8, now()))
             ON CONFLICT (id) DO UPDATE SET
                workspace_id = COALESCE(EXCLUDED.workspace_id, stripe_customers.workspace_id),
                email = COALESCE(EXCLUDED.email, stripe_customers.email),
                name = COALESCE(EXCLUDED.name, stripe_customers.name),
                country = COALESCE(EXCLUDED.country, stripe_customers.country),
                delinquent = EXCLUDED.delinquent,
                deleted = EXCLUDED.deleted OR stripe_customers.deleted,
                created_at = LEAST(EXCLUDED.created_at, stripe_customers.created_at),
                synced_at = now()",
            c.id,
            c.workspace_id,
            c.email,
            c.name,
            c.country,
            c.delinquent,
            c.deleted,
            c.created_at
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Makes sure a customer row exists (objects can arrive before their
    /// customer), linking the workspace when it is known.
    pub async fn touch_customer(&self, id: &str, workspace: Option<Uuid>) -> DbResult<()> {
        sqlx::query!(
            "INSERT INTO stripe_customers (id, workspace_id, created_at) VALUES ($1, $2, now())
             ON CONFLICT (id) DO UPDATE SET
                workspace_id = COALESCE(stripe_customers.workspace_id, EXCLUDED.workspace_id)",
            id,
            workspace
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Whether the subscription is already known.
    pub async fn has_subscription(&self, id: &str) -> DbResult<bool> {
        Ok(sqlx::query_scalar!(
            "SELECT EXISTS (SELECT 1 FROM stripe_subscriptions WHERE id = $1)",
            id
        )
        .fetch_one(self.pool)
        .await?
        .unwrap_or(false))
    }

    /// The subscription has had a paid invoice with money in it.
    pub async fn has_paid(&self, subscription: &str) -> DbResult<bool> {
        Ok(sqlx::query_scalar!(
            "SELECT EXISTS (SELECT 1 FROM stripe_invoices
                            WHERE subscription_id = $1 AND status = 'paid' AND amount_paid > 0)",
            subscription
        )
        .fetch_one(self.pool)
        .await?
        .unwrap_or(false))
    }

    /// Writes a subscription without touching its MRR contribution; see
    /// [`Finance::set_contribution`].
    pub async fn upsert_subscription(&self, s: &SubscriptionIn) -> DbResult<()> {
        sqlx::query!(
            "INSERT INTO stripe_subscriptions
                (id, customer_id, workspace_id, status, plan, price_id, product_id, currency,
                 interval, interval_count, quantity, mrr, cancel_at_period_end,
                 current_period_end, trial_end, pause_collection, started_at, canceled_at,
                 ended_at, cancellation_reason, cancellation_feedback, created_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16,
                     $17, $18, $19, $20, $21, $22)
             ON CONFLICT (id) DO UPDATE SET
                customer_id = EXCLUDED.customer_id,
                workspace_id = COALESCE(EXCLUDED.workspace_id, stripe_subscriptions.workspace_id),
                status = EXCLUDED.status,
                plan = COALESCE(EXCLUDED.plan, stripe_subscriptions.plan),
                price_id = EXCLUDED.price_id, product_id = EXCLUDED.product_id,
                currency = EXCLUDED.currency, interval = EXCLUDED.interval,
                interval_count = EXCLUDED.interval_count, quantity = EXCLUDED.quantity,
                mrr = EXCLUDED.mrr, cancel_at_period_end = EXCLUDED.cancel_at_period_end,
                current_period_end = EXCLUDED.current_period_end,
                trial_end = EXCLUDED.trial_end, pause_collection = EXCLUDED.pause_collection,
                started_at = EXCLUDED.started_at, canceled_at = EXCLUDED.canceled_at,
                ended_at = EXCLUDED.ended_at,
                cancellation_reason = EXCLUDED.cancellation_reason,
                cancellation_feedback = EXCLUDED.cancellation_feedback,
                synced_at = now()",
            s.id,
            s.customer_id,
            s.workspace_id,
            s.status,
            s.plan,
            s.price_id,
            s.product_id,
            s.currency,
            s.interval,
            s.interval_count,
            s.quantity,
            s.mrr,
            s.cancel_at_period_end,
            s.current_period_end,
            s.trial_end,
            s.pause_collection,
            s.started_at,
            s.canceled_at,
            s.ended_at,
            s.cancellation_reason,
            s.cancellation_feedback,
            s.created_at
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Sets what a subscription adds to MRR and records the movement when
    /// it changed, classified by the customer's MRR before and after: from
    /// nothing is `new` (or `reactivation` for a returning customer), to
    /// nothing is `churn`, else `expansion` or `contraction`.
    pub async fn set_contribution(
        &self,
        subscription: &str,
        value: i64,
        at: OffsetDateTime,
    ) -> DbResult<Option<Movement>> {
        let mut tx = self.pool.begin().await?;
        let Some(row) = sqlx::query!(
            "SELECT customer_id, contribution, currency, plan FROM stripe_subscriptions
             WHERE id = $1 FOR UPDATE",
            subscription
        )
        .fetch_optional(&mut *tx)
        .await?
        else {
            return Ok(None);
        };
        if row.contribution == value {
            return Ok(None);
        }
        // One customer at a time, so concurrent changes classify in order.
        sqlx::query!(
            "SELECT pg_advisory_xact_lock(hashtextextended($1, 7))",
            row.customer_id
        )
        .execute(&mut *tx)
        .await?;
        let before: i64 = sqlx::query_scalar!(
            "SELECT COALESCE(SUM(contribution), 0)::bigint FROM stripe_subscriptions
             WHERE customer_id = $1 AND currency = $2",
            row.customer_id,
            row.currency
        )
        .fetch_one(&mut *tx)
        .await?
        .unwrap_or(0);
        let after = before - row.contribution + value;
        let kind = if before <= 0 && after > 0 {
            let returning = sqlx::query_scalar!(
                "SELECT EXISTS (SELECT 1 FROM stripe_mrr_movements WHERE customer_id = $1)",
                row.customer_id
            )
            .fetch_one(&mut *tx)
            .await?
            .unwrap_or(false);
            if returning { "reactivation" } else { "new" }
        } else if after <= 0 {
            "churn"
        } else if value > row.contribution {
            "expansion"
        } else {
            "contraction"
        };
        let delta = value - row.contribution;
        sqlx::query!(
            "UPDATE stripe_subscriptions SET contribution = $2 WHERE id = $1",
            subscription,
            value
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query!(
            "INSERT INTO stripe_mrr_movements
                (subscription_id, customer_id, at, kind, delta, currency, plan)
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
            subscription,
            row.customer_id,
            at,
            kind,
            delta,
            row.currency,
            row.plan
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Some(Movement {
            subscription_id: subscription.to_owned(),
            customer_id: row.customer_id,
            at,
            kind: kind.to_owned(),
            delta,
            currency: row.currency,
            plan: row.plan,
        }))
    }

    pub async fn upsert_invoice(&self, i: &InvoiceIn) -> DbResult<()> {
        sqlx::query!(
            "INSERT INTO stripe_invoices
                (id, customer_id, subscription_id, number, status, billing_reason, currency,
                 subtotal, tax, total, amount_due, amount_paid, amount_remaining, attempt_count,
                 next_payment_attempt, hosted_invoice_url, invoice_pdf, period_start, period_end,
                 created_at, paid_at, first_failed_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16,
                     $17, $18, $19, $20, $21,
                     CASE WHEN $22 THEN COALESCE($23, now()) END)
             ON CONFLICT (id) DO UPDATE SET
                customer_id = EXCLUDED.customer_id,
                subscription_id = COALESCE(EXCLUDED.subscription_id, stripe_invoices.subscription_id),
                number = COALESCE(EXCLUDED.number, stripe_invoices.number),
                status = EXCLUDED.status, billing_reason = EXCLUDED.billing_reason,
                currency = EXCLUDED.currency, subtotal = EXCLUDED.subtotal, tax = EXCLUDED.tax,
                total = EXCLUDED.total, amount_due = EXCLUDED.amount_due,
                amount_paid = EXCLUDED.amount_paid, amount_remaining = EXCLUDED.amount_remaining,
                attempt_count = GREATEST(EXCLUDED.attempt_count, stripe_invoices.attempt_count),
                next_payment_attempt = EXCLUDED.next_payment_attempt,
                hosted_invoice_url = COALESCE(EXCLUDED.hosted_invoice_url, stripe_invoices.hosted_invoice_url),
                invoice_pdf = COALESCE(EXCLUDED.invoice_pdf, stripe_invoices.invoice_pdf),
                period_start = EXCLUDED.period_start, period_end = EXCLUDED.period_end,
                paid_at = COALESCE(EXCLUDED.paid_at, stripe_invoices.paid_at),
                first_failed_at = COALESCE(stripe_invoices.first_failed_at, EXCLUDED.first_failed_at),
                synced_at = now()",
            i.id,
            i.customer_id,
            i.subscription_id,
            i.number,
            i.status,
            i.billing_reason,
            i.currency,
            i.subtotal,
            i.tax,
            i.total,
            i.amount_due,
            i.amount_paid,
            i.amount_remaining,
            i.attempt_count,
            i.next_payment_attempt,
            i.hosted_invoice_url,
            i.invoice_pdf,
            i.period_start,
            i.period_end,
            i.created_at,
            i.paid_at,
            i.failed,
            i.failed_at
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    pub async fn upsert_charge(&self, c: &ChargeIn) -> DbResult<()> {
        sqlx::query!(
            "INSERT INTO stripe_charges
                (id, customer_id, invoice_id, payment_intent_id, balance_transaction, amount,
                 amount_refunded, currency, status, description, failure_code, failure_message,
                 card_brand, card_last4, country, disputed, created_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17)
             ON CONFLICT (id) DO UPDATE SET
                customer_id = COALESCE(EXCLUDED.customer_id, stripe_charges.customer_id),
                invoice_id = COALESCE(EXCLUDED.invoice_id, stripe_charges.invoice_id),
                payment_intent_id = COALESCE(EXCLUDED.payment_intent_id, stripe_charges.payment_intent_id),
                balance_transaction = COALESCE(EXCLUDED.balance_transaction, stripe_charges.balance_transaction),
                amount = EXCLUDED.amount, amount_refunded = EXCLUDED.amount_refunded,
                currency = EXCLUDED.currency, status = EXCLUDED.status,
                description = COALESCE(EXCLUDED.description, stripe_charges.description),
                failure_code = EXCLUDED.failure_code, failure_message = EXCLUDED.failure_message,
                card_brand = COALESCE(EXCLUDED.card_brand, stripe_charges.card_brand),
                card_last4 = COALESCE(EXCLUDED.card_last4, stripe_charges.card_last4),
                country = COALESCE(EXCLUDED.country, stripe_charges.country),
                disputed = EXCLUDED.disputed OR stripe_charges.disputed,
                synced_at = now()",
            c.id,
            c.customer_id,
            c.invoice_id,
            c.payment_intent_id,
            c.balance_transaction,
            c.amount,
            c.amount_refunded,
            c.currency,
            c.status,
            c.description,
            c.failure_code,
            c.failure_message,
            c.card_brand,
            c.card_last4,
            c.country,
            c.disputed,
            c.created_at
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Successful charges whose fee is not known yet: (charge, balance
    /// transaction).
    pub async fn charges_without_fee(&self, limit: i64) -> DbResult<Vec<(String, String)>> {
        Ok(sqlx::query!(
            "SELECT id, balance_transaction AS \"bt!\" FROM stripe_charges
             WHERE fee IS NULL AND balance_transaction IS NOT NULL AND status = 'succeeded'
             ORDER BY created_at DESC LIMIT $1",
            limit
        )
        .fetch_all(self.pool)
        .await?
        .into_iter()
        .map(|r| (r.id, r.bt))
        .collect())
    }

    pub async fn set_charge_fee(&self, charge: &str, fee: i64, net: i64) -> DbResult<()> {
        sqlx::query!(
            "UPDATE stripe_charges SET fee = $2, net = $3 WHERE id = $1",
            charge,
            fee,
            net
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    pub async fn upsert_refund(&self, r: &RefundIn) -> DbResult<()> {
        sqlx::query!(
            "INSERT INTO stripe_refunds
                (id, charge_id, payment_intent_id, amount, currency, status, reason, created_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
             ON CONFLICT (id) DO UPDATE SET
                charge_id = COALESCE(EXCLUDED.charge_id, stripe_refunds.charge_id),
                payment_intent_id = COALESCE(EXCLUDED.payment_intent_id, stripe_refunds.payment_intent_id),
                amount = EXCLUDED.amount, currency = EXCLUDED.currency,
                status = EXCLUDED.status, reason = COALESCE(EXCLUDED.reason, stripe_refunds.reason),
                synced_at = now()",
            r.id,
            r.charge_id,
            r.payment_intent_id,
            r.amount,
            r.currency,
            r.status,
            r.reason,
            r.created_at
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    pub async fn upsert_dispute(&self, d: &DisputeIn) -> DbResult<()> {
        sqlx::query!(
            "INSERT INTO stripe_disputes
                (id, charge_id, amount, currency, status, reason, evidence_due_by, created_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
             ON CONFLICT (id) DO UPDATE SET
                charge_id = COALESCE(EXCLUDED.charge_id, stripe_disputes.charge_id),
                amount = EXCLUDED.amount, currency = EXCLUDED.currency, status = EXCLUDED.status,
                reason = EXCLUDED.reason, evidence_due_by = EXCLUDED.evidence_due_by,
                synced_at = now()",
            d.id,
            d.charge_id,
            d.amount,
            d.currency,
            d.status,
            d.reason,
            d.evidence_due_by,
            d.created_at
        )
        .execute(self.pool)
        .await?;
        if let Some(charge) = &d.charge_id {
            sqlx::query!(
                "UPDATE stripe_charges SET disputed = true WHERE id = $1",
                charge
            )
            .execute(self.pool)
            .await?;
        }
        Ok(())
    }

    pub async fn upsert_payout(&self, p: &PayoutIn) -> DbResult<()> {
        sqlx::query!(
            "INSERT INTO stripe_payouts (id, amount, currency, status, arrival_date, created_at)
             VALUES ($1, $2, $3, $4, $5, $6)
             ON CONFLICT (id) DO UPDATE SET
                amount = EXCLUDED.amount, currency = EXCLUDED.currency, status = EXCLUDED.status,
                arrival_date = EXCLUDED.arrival_date, synced_at = now()",
            p.id,
            p.amount,
            p.currency,
            p.status,
            p.arrival_date,
            p.created_at
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    // --- reads for metrics -----------------------------------------------------------

    /// Every MRR movement in one currency, oldest first.
    pub async fn movements(&self, currency: &str) -> DbResult<Vec<Movement>> {
        Ok(sqlx::query_as!(
            Movement,
            "SELECT subscription_id, customer_id, at, kind, delta, currency, plan
             FROM stripe_mrr_movements WHERE currency = $1 ORDER BY at, id",
            currency
        )
        .fetch_all(self.pool)
        .await?)
    }

    /// Currencies with MRR movements, with how many.
    pub async fn currencies(&self) -> DbResult<Vec<(String, i64)>> {
        Ok(sqlx::query!(
            "SELECT currency, COUNT(*) AS \"n!\" FROM stripe_mrr_movements
             GROUP BY currency ORDER BY 2 DESC"
        )
        .fetch_all(self.pool)
        .await?
        .into_iter()
        .map(|r| (r.currency, r.n))
        .collect())
    }

    /// Money per month since `since` (a month start).
    pub async fn cash_by_month(
        &self,
        currency: &str,
        since: OffsetDateTime,
    ) -> DbResult<Vec<CashMonth>> {
        Ok(sqlx::query_as!(
            CashMonth,
            r#"WITH months AS (
                 SELECT generate_series(date_trunc('month', $2::timestamptz),
                                        date_trunc('month', now()), interval '1 month') AS m
               ),
               ch AS (
                 SELECT date_trunc('month', created_at) AS m, SUM(amount) AS gross,
                        SUM(COALESCE(fee, 0)) AS fees, COUNT(*) AS n
                 FROM stripe_charges
                 WHERE status = 'succeeded' AND currency = $1 AND created_at >= $2
                 GROUP BY 1
               ),
               re AS (
                 SELECT date_trunc('month', created_at) AS m, SUM(amount) AS refunds
                 FROM stripe_refunds
                 WHERE status IN ('succeeded', 'pending') AND currency = $1 AND created_at >= $2
                 GROUP BY 1
               ),
               di AS (
                 SELECT date_trunc('month', created_at) AS m, SUM(amount) AS lost
                 FROM stripe_disputes
                 WHERE status = 'lost' AND currency = $1 AND created_at >= $2
                 GROUP BY 1
               )
               SELECT to_char(months.m, 'YYYY-MM') AS "month!",
                      COALESCE(ch.gross, 0)::bigint AS "gross!",
                      COALESCE(re.refunds, 0)::bigint AS "refunds!",
                      COALESCE(ch.fees, 0)::bigint AS "fees!",
                      COALESCE(di.lost, 0)::bigint AS "disputes_lost!",
                      (COALESCE(ch.gross, 0) - COALESCE(re.refunds, 0) - COALESCE(ch.fees, 0)
                        - COALESCE(di.lost, 0))::bigint AS "net!",
                      COALESCE(ch.n, 0)::bigint AS "payments!"
               FROM months
               LEFT JOIN ch ON ch.m = months.m
               LEFT JOIN re ON re.m = months.m
               LEFT JOIN di ON di.m = months.m
               ORDER BY months.m"#,
            currency,
            since
        )
        .fetch_all(self.pool)
        .await?)
    }

    /// Paid print orders per month (cents), in one currency.
    pub async fn print_revenue_by_month(
        &self,
        currency: &str,
        since: OffsetDateTime,
    ) -> DbResult<Vec<(String, i64)>> {
        Ok(sqlx::query!(
            r#"SELECT to_char(date_trunc('month', created_at), 'YYYY-MM') AS "month!",
                      SUM(price_cents)::bigint AS "amount!"
               FROM print_orders
               WHERE status::text NOT IN ('pending_payment', 'canceled', 'refunded')
                 AND lower(currency) = lower($1) AND created_at >= $2
               GROUP BY 1 ORDER BY 1"#,
            currency,
            since
        )
        .fetch_all(self.pool)
        .await?
        .into_iter()
        .map(|r| (r.month, r.amount))
        .collect())
    }

    /// Paying subscriptions now, grouped by plan, billing period or country.
    pub async fn breakdown(&self, currency: &str) -> DbResult<[Vec<Slice>; 3]> {
        let plan = sqlx::query_as!(
            Slice,
            r#"SELECT COALESCE(plan, 'other') AS "key!", SUM(contribution)::bigint AS "mrr!",
                      COUNT(DISTINCT customer_id) AS "customers!"
               FROM stripe_subscriptions WHERE contribution > 0 AND currency = $1
               GROUP BY 1 ORDER BY 2 DESC"#,
            currency
        )
        .fetch_all(self.pool)
        .await?;
        let period = sqlx::query_as!(
            Slice,
            r#"SELECT CASE WHEN interval = 'year' THEN 'annual' ELSE 'monthly' END AS "key!",
                      SUM(contribution)::bigint AS "mrr!",
                      COUNT(DISTINCT customer_id) AS "customers!"
               FROM stripe_subscriptions WHERE contribution > 0 AND currency = $1
               GROUP BY 1 ORDER BY 2 DESC"#,
            currency
        )
        .fetch_all(self.pool)
        .await?;
        let country = sqlx::query_as!(
            Slice,
            r#"SELECT COALESCE(c.country, 'unknown') AS "key!",
                      SUM(s.contribution)::bigint AS "mrr!",
                      COUNT(DISTINCT s.customer_id) AS "customers!"
               FROM stripe_subscriptions s
               LEFT JOIN stripe_customers c ON c.id = s.customer_id
               WHERE s.contribution > 0 AND s.currency = $1
               GROUP BY 1 ORDER BY 2 DESC LIMIT 20"#,
            currency
        )
        .fetch_all(self.pool)
        .await?;
        Ok([plan, period, country])
    }

    /// Trials that ended in the window, and how many became paying.
    pub async fn trial_conversion(
        &self,
        from: OffsetDateTime,
        to: OffsetDateTime,
    ) -> DbResult<(i64, i64)> {
        let r = sqlx::query!(
            r#"SELECT COUNT(*) AS "ended!",
                      COUNT(*) FILTER (WHERE EXISTS (
                        SELECT 1 FROM stripe_mrr_movements m
                        WHERE m.subscription_id = s.id AND m.delta > 0
                          AND m.at >= s.trial_end - interval '1 day')) AS "converted!"
               FROM stripe_subscriptions s
               WHERE s.trial_end >= $1 AND s.trial_end < $2"#,
            from,
            to
        )
        .fetch_one(self.pool)
        .await?;
        Ok((r.ended, r.converted))
    }

    /// Failed payments: open now after a failure; recovered and lost since
    /// `since`.
    pub async fn dunning(&self, currency: &str, since: OffsetDateTime) -> DbResult<Dunning> {
        let r = sqlx::query!(
            r#"SELECT
                 COALESCE(SUM(amount_remaining) FILTER (WHERE status = 'open'), 0)::bigint AS "at_risk!",
                 COUNT(*) FILTER (WHERE status = 'open') AS "at_risk_invoices!",
                 COALESCE(SUM(amount_paid) FILTER (WHERE status = 'paid' AND paid_at >= $2), 0)::bigint AS "recovered!",
                 COUNT(*) FILTER (WHERE status = 'paid' AND paid_at >= $2) AS "recovered_invoices!",
                 COALESCE(SUM(amount_due) FILTER (WHERE status IN ('uncollectible', 'void') AND synced_at >= $2), 0)::bigint AS "lost!",
                 COUNT(*) FILTER (WHERE status IN ('uncollectible', 'void') AND synced_at >= $2) AS "lost_invoices!"
               FROM stripe_invoices
               WHERE currency = $1 AND (first_failed_at IS NOT NULL OR attempt_count > 1)"#,
            currency,
            since
        )
        .fetch_one(self.pool)
        .await?;
        Ok(Dunning {
            at_risk: r.at_risk,
            at_risk_invoices: r.at_risk_invoices,
            recovered: r.recovered,
            recovered_invoices: r.recovered_invoices,
            lost: r.lost,
            lost_invoices: r.lost_invoices,
        })
    }

    /// Lifetime money of one workspace: (paid, refunded).
    pub async fn lifetime_paid(&self, workspace: Uuid) -> DbResult<(i64, i64)> {
        let r = sqlx::query!(
            r#"SELECT COALESCE(SUM(ch.amount), 0)::bigint AS "paid!",
                      COALESCE(SUM(ch.amount_refunded), 0)::bigint AS "refunded!"
               FROM stripe_charges ch JOIN stripe_customers c ON c.id = ch.customer_id
               WHERE c.workspace_id = $1 AND ch.status = 'succeeded'"#,
            workspace
        )
        .fetch_one(self.pool)
        .await?;
        Ok((r.paid, r.refunded))
    }

    // --- lists ------------------------------------------------------------------------

    pub async fn subscriptions(
        &self,
        workspace: Option<Uuid>,
        status: Option<&str>,
        limit: i64,
        offset: i64,
    ) -> DbResult<Page<FinanceSubscription>> {
        let rows = sqlx::query!(
            r#"SELECT s.id, s.customer_id AS "customer_id?", c.email AS "email?",
                      COALESCE(s.workspace_id, c.workspace_id) AS workspace_id,
                      w.name AS "workspace_name?", w.kind::text AS workspace_kind,
                      w.owner_id AS "owner_id?",
                      s.status, s.plan, s.currency, s.interval, s.interval_count, s.quantity,
                      s.mrr, s.contribution, s.cancel_at_period_end, s.current_period_end,
                      s.trial_end, s.pause_collection, s.started_at, s.canceled_at, s.ended_at,
                      s.cancellation_reason, s.cancellation_feedback,
                      COUNT(*) OVER () AS "total!"
               FROM stripe_subscriptions s
               LEFT JOIN stripe_customers c ON c.id = s.customer_id
               LEFT JOIN workspaces w ON w.id = COALESCE(s.workspace_id, c.workspace_id)
               WHERE ($1::uuid IS NULL OR COALESCE(s.workspace_id, c.workspace_id) = $1)
                 AND ($2::text IS NULL OR s.status = $2
                      OR ($2 = 'ending' AND s.cancel_at_period_end AND s.ended_at IS NULL)
                      OR ($2 = 'trialing_soon' AND s.status = 'trialing'
                          AND s.trial_end < now() + interval '3 days'))
               ORDER BY s.created_at DESC
               LIMIT $3 OFFSET $4"#,
            workspace,
            status,
            limit,
            offset
        )
        .fetch_all(self.pool)
        .await?;
        let total = rows.first().map_or(0, |r| r.total);
        Ok(Page {
            total,
            items: rows
                .into_iter()
                .map(|r| FinanceSubscription {
                    id: r.id,
                    payer: payer!(r),
                    status: r.status,
                    plan: r.plan,
                    currency: r.currency,
                    interval: r.interval,
                    interval_count: r.interval_count,
                    quantity: r.quantity,
                    mrr: r.mrr,
                    contribution: r.contribution,
                    cancel_at_period_end: r.cancel_at_period_end,
                    current_period_end: r.current_period_end,
                    trial_end: r.trial_end,
                    pause_collection: r.pause_collection,
                    started_at: r.started_at,
                    canceled_at: r.canceled_at,
                    ended_at: r.ended_at,
                    cancellation_reason: r.cancellation_reason,
                    cancellation_feedback: r.cancellation_feedback,
                })
                .collect(),
        })
    }

    /// One subscription with the workspace paying for it.
    pub async fn subscription(&self, id: &str) -> DbResult<Option<(String, Option<Uuid>)>> {
        Ok(sqlx::query!(
            "SELECT s.customer_id AS \"customer_id!\", COALESCE(s.workspace_id, c.workspace_id) AS workspace_id
             FROM stripe_subscriptions s LEFT JOIN stripe_customers c ON c.id = s.customer_id
             WHERE s.id = $1",
            id
        )
        .fetch_optional(self.pool)
        .await?
        .map(|r| (r.customer_id, r.workspace_id)))
    }

    /// Invoices, newest first. `failed_only` keeps open invoices after a
    /// failed payment.
    pub async fn invoices(
        &self,
        workspace: Option<Uuid>,
        f: &ListFilter,
        limit: i64,
        offset: i64,
    ) -> DbResult<Page<FinanceInvoice>> {
        let q = f.q.as_deref().map(|q| format!("%{}%", q.trim()));
        let rows = sqlx::query!(
            r#"SELECT i.id, i.customer_id AS "customer_id?", c.email AS "email?",
                      c.workspace_id AS "workspace_id?", w.name AS "workspace_name?",
                      w.kind::text AS workspace_kind, w.owner_id AS "owner_id?",
                      i.subscription_id, i.number, i.status, i.billing_reason, i.currency,
                      i.total, i.amount_due, i.amount_paid, i.amount_remaining, i.attempt_count,
                      i.next_payment_attempt, i.hosted_invoice_url, i.invoice_pdf, i.created_at,
                      i.paid_at, i.first_failed_at,
                      COUNT(*) OVER () AS "total_rows!"
               FROM stripe_invoices i
               LEFT JOIN stripe_customers c ON c.id = i.customer_id
               LEFT JOIN workspaces w ON w.id = c.workspace_id
               WHERE ($1::uuid IS NULL OR c.workspace_id = $1)
                 AND ($2::text IS NULL OR i.status = $2)
                 AND (NOT $3 OR (i.status = 'open'
                                 AND (i.first_failed_at IS NOT NULL OR i.attempt_count > 1)))
                 AND ($4::text IS NULL OR c.email ILIKE $4 OR i.number ILIKE $4 OR i.id = $5)
               ORDER BY i.created_at DESC
               LIMIT $6 OFFSET $7"#,
            workspace,
            f.status,
            f.failed_only,
            q,
            f.q.as_deref().map(str::trim),
            limit,
            offset
        )
        .fetch_all(self.pool)
        .await?;
        let total = rows.first().map_or(0, |r| r.total_rows);
        Ok(Page {
            total,
            items: rows
                .into_iter()
                .map(|r| FinanceInvoice {
                    id: r.id,
                    payer: payer!(r),
                    subscription_id: r.subscription_id,
                    number: r.number,
                    status: r.status,
                    billing_reason: r.billing_reason,
                    currency: r.currency,
                    total: r.total,
                    amount_due: r.amount_due,
                    amount_paid: r.amount_paid,
                    amount_remaining: r.amount_remaining,
                    attempt_count: r.attempt_count,
                    next_payment_attempt: r.next_payment_attempt,
                    hosted_invoice_url: r.hosted_invoice_url,
                    invoice_pdf: r.invoice_pdf,
                    created_at: r.created_at,
                    paid_at: r.paid_at,
                    first_failed_at: r.first_failed_at,
                })
                .collect(),
        })
    }

    /// The workspace an invoice was billed to.
    pub async fn invoice_workspace(&self, id: &str) -> DbResult<Option<Option<Uuid>>> {
        Ok(sqlx::query_scalar!(
            "SELECT c.workspace_id FROM stripe_invoices i
             LEFT JOIN stripe_customers c ON c.id = i.customer_id WHERE i.id = $1",
            id
        )
        .fetch_optional(self.pool)
        .await?)
    }

    pub async fn charges(
        &self,
        workspace: Option<Uuid>,
        f: &ListFilter,
        limit: i64,
        offset: i64,
    ) -> DbResult<Page<FinanceCharge>> {
        let q = f.q.as_deref().map(|q| format!("%{}%", q.trim()));
        let rows = sqlx::query!(
            r#"SELECT ch.id, ch.customer_id AS "customer_id?", c.email AS "email?",
                      c.workspace_id AS "workspace_id?", w.name AS "workspace_name?",
                      w.kind::text AS workspace_kind, w.owner_id AS "owner_id?",
                      ch.invoice_id, ch.amount, ch.amount_refunded, ch.currency, ch.status,
                      ch.description, ch.failure_message, ch.card_brand, ch.card_last4,
                      ch.country, ch.fee, ch.net, ch.disputed, ch.created_at,
                      COUNT(*) OVER () AS "total!"
               FROM stripe_charges ch
               LEFT JOIN stripe_customers c ON c.id = ch.customer_id
               LEFT JOIN workspaces w ON w.id = c.workspace_id
               WHERE ($1::uuid IS NULL OR c.workspace_id = $1)
                 AND ($2::text IS NULL OR ch.status = $2
                      OR ($2 = 'refunded' AND ch.amount_refunded > 0))
                 AND ($3::text IS NULL OR c.email ILIKE $3 OR ch.id = $4
                      OR ch.card_last4 = $4)
               ORDER BY ch.created_at DESC
               LIMIT $5 OFFSET $6"#,
            workspace,
            f.status,
            q,
            f.q.as_deref().map(str::trim),
            limit,
            offset
        )
        .fetch_all(self.pool)
        .await?;
        let total = rows.first().map_or(0, |r| r.total);
        Ok(Page {
            total,
            items: rows
                .into_iter()
                .map(|r| FinanceCharge {
                    id: r.id,
                    payer: payer!(r),
                    invoice_id: r.invoice_id,
                    amount: r.amount,
                    amount_refunded: r.amount_refunded,
                    currency: r.currency,
                    status: r.status,
                    description: r.description,
                    failure_message: r.failure_message,
                    card_brand: r.card_brand,
                    card_last4: r.card_last4,
                    country: r.country,
                    fee: r.fee,
                    net: r.net,
                    disputed: r.disputed,
                    created_at: r.created_at,
                })
                .collect(),
        })
    }

    /// A charge: (amount, already refunded, currency, workspace).
    pub async fn charge(&self, id: &str) -> DbResult<Option<(i64, i64, String, Option<Uuid>)>> {
        Ok(sqlx::query!(
            "SELECT ch.amount AS \"amount!\", ch.amount_refunded AS \"amount_refunded!\", ch.currency AS \"currency!\", c.workspace_id AS \"workspace_id?\"
             FROM stripe_charges ch LEFT JOIN stripe_customers c ON c.id = ch.customer_id
             WHERE ch.id = $1",
            id
        )
        .fetch_optional(self.pool)
        .await?
        .map(|r| (r.amount, r.amount_refunded, r.currency, r.workspace_id)))
    }

    pub async fn refunds(
        &self,
        workspace: Option<Uuid>,
        limit: i64,
        offset: i64,
    ) -> DbResult<Page<FinanceRefund>> {
        let rows = sqlx::query!(
            r#"SELECT r.id, ch.customer_id AS "customer_id?", c.email AS "email?",
                      c.workspace_id AS "workspace_id?", w.name AS "workspace_name?",
                      w.kind::text AS workspace_kind, w.owner_id AS "owner_id?",
                      r.charge_id, r.amount, r.currency, r.status, r.reason, r.created_at,
                      COUNT(*) OVER () AS "total!"
               FROM stripe_refunds r
               LEFT JOIN stripe_charges ch ON ch.id = r.charge_id
               LEFT JOIN stripe_customers c ON c.id = ch.customer_id
               LEFT JOIN workspaces w ON w.id = c.workspace_id
               WHERE ($1::uuid IS NULL OR c.workspace_id = $1)
               ORDER BY r.created_at DESC
               LIMIT $2 OFFSET $3"#,
            workspace,
            limit,
            offset
        )
        .fetch_all(self.pool)
        .await?;
        let total = rows.first().map_or(0, |r| r.total);
        Ok(Page {
            total,
            items: rows
                .into_iter()
                .map(|r| FinanceRefund {
                    id: r.id,
                    payer: payer!(r),
                    charge_id: r.charge_id,
                    amount: r.amount,
                    currency: r.currency,
                    status: r.status,
                    reason: r.reason,
                    created_at: r.created_at,
                })
                .collect(),
        })
    }

    /// Disputes; `open_only` keeps those still to answer or under review.
    pub async fn disputes(
        &self,
        workspace: Option<Uuid>,
        open_only: bool,
        limit: i64,
        offset: i64,
    ) -> DbResult<Page<FinanceDispute>> {
        let rows = sqlx::query!(
            r#"SELECT d.id, ch.customer_id AS "customer_id?", c.email AS "email?",
                      c.workspace_id AS "workspace_id?", w.name AS "workspace_name?",
                      w.kind::text AS workspace_kind, w.owner_id AS "owner_id?",
                      d.charge_id, d.amount, d.currency, d.status, d.reason, d.evidence_due_by,
                      d.created_at, COUNT(*) OVER () AS "total!"
               FROM stripe_disputes d
               LEFT JOIN stripe_charges ch ON ch.id = d.charge_id
               LEFT JOIN stripe_customers c ON c.id = ch.customer_id
               LEFT JOIN workspaces w ON w.id = c.workspace_id
               WHERE ($1::uuid IS NULL OR c.workspace_id = $1)
                 AND (NOT $2 OR d.status IN ('needs_response', 'warning_needs_response',
                                             'under_review', 'warning_under_review'))
               ORDER BY d.evidence_due_by NULLS LAST, d.created_at DESC
               LIMIT $3 OFFSET $4"#,
            workspace,
            open_only,
            limit,
            offset
        )
        .fetch_all(self.pool)
        .await?;
        let total = rows.first().map_or(0, |r| r.total);
        Ok(Page {
            total,
            items: rows
                .into_iter()
                .map(|r| FinanceDispute {
                    id: r.id,
                    payer: payer!(r),
                    charge_id: r.charge_id,
                    amount: r.amount,
                    currency: r.currency,
                    status: r.status,
                    reason: r.reason,
                    evidence_due_by: r.evidence_due_by,
                    created_at: r.created_at,
                })
                .collect(),
        })
    }

    /// MRR movements of one workspace, newest first.
    pub async fn movements_of(&self, workspace: Uuid) -> DbResult<Vec<Movement>> {
        Ok(sqlx::query_as!(
            Movement,
            "SELECT m.subscription_id, m.customer_id, m.at, m.kind, m.delta, m.currency, m.plan
             FROM stripe_mrr_movements m JOIN stripe_customers c ON c.id = m.customer_id
             WHERE c.workspace_id = $1 ORDER BY m.at DESC, m.id DESC LIMIT 200",
            workspace
        )
        .fetch_all(self.pool)
        .await?)
    }

    /// The Stripe customer of a workspace, if any.
    pub async fn customer_of(&self, workspace: Uuid) -> DbResult<Option<String>> {
        Ok(sqlx::query_scalar!(
            "SELECT stripe_customer_id FROM subscriptions WHERE workspace_id = $1
             UNION ALL
             SELECT id FROM stripe_customers WHERE workspace_id = $1
             LIMIT 1",
            workspace
        )
        .fetch_optional(self.pool)
        .await?
        .flatten())
    }

    /// Payouts, newest first.
    pub async fn payouts(
        &self,
        limit: i64,
    ) -> DbResult<Vec<(String, i64, String, String, Option<OffsetDateTime>)>> {
        Ok(sqlx::query!(
            "SELECT id, amount, currency, status, arrival_date FROM stripe_payouts
             ORDER BY created_at DESC LIMIT $1",
            limit
        )
        .fetch_all(self.pool)
        .await?
        .into_iter()
        .map(|r| (r.id, r.amount, r.currency, r.status, r.arrival_date))
        .collect())
    }
}

/// One entry of a customer's history.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct TimelineEvent {
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub at: OffsetDateTime,
    /// `account`, `activity`, `project`, `compile`, `ai`, `team`, `billing`,
    /// `payment`, `refund`, `dispute` or `admin`.
    pub kind: String,
    pub title: String,
    pub detail: Option<String>,
    /// Money involved, in the currency's smallest unit.
    pub amount: Option<i64>,
    pub currency: Option<String>,
    /// What the entry is about: a project id, an invoice URL.
    pub link: Option<String>,
    /// The entry went badly (failed payment, dispute, ban).
    pub alert: bool,
}

impl Finance<'_> {
    /// The history of a workspace (and of its owner, for a personal one),
    /// newest first: account events, daily activity, projects, compiles and
    /// AI per day, team changes, billing and admin actions.
    pub async fn timeline(
        &self,
        user: Option<Uuid>,
        workspace: Uuid,
        limit: i64,
    ) -> DbResult<Vec<TimelineEvent>> {
        Ok(sqlx::query_as!(
            TimelineEvent,
            r#"SELECT at AS "at!", kind AS "kind!", title AS "title!", detail, amount, currency,
                      link, alert AS "alert!"
               FROM (
                 SELECT u.created_at AS at, 'account' AS kind, 'Signed up' AS title,
                        u.email AS detail, NULL::bigint AS amount, NULL::text AS currency,
                        NULL::text AS link, false AS alert
                 FROM users u WHERE u.id = $1
                 UNION ALL
                 SELECT u.banned_at, 'account', 'Banned', u.ban_reason, NULL, NULL, NULL, true
                 FROM users u WHERE u.id = $1 AND u.banned_at IS NOT NULL
                 UNION ALL
                 SELECT d.day::timestamptz + interval '12 hours', 'activity', 'Used the app',
                        NULL, NULL, NULL, NULL, false
                 FROM user_activity_days d
                 WHERE d.user_id = $1 AND d.day > (now() AT TIME ZONE 'UTC')::date - 60
                 UNION ALL
                 SELECT p.created_at, 'project', 'Created a project', p.name, NULL, NULL,
                        p.id::text, false
                 FROM projects p WHERE p.owner_id = $1 OR p.workspace_id = $2
                 UNION ALL
                 SELECT date_trunc('day', c.queued_at) + interval '12 hours', 'compile',
                        count(*) || CASE WHEN count(*) = 1 THEN ' compile' ELSE ' compiles' END,
                        CASE WHEN count(*) FILTER (WHERE c.state::text IN ('failed', 'timed_out', 'errored')) > 0
                             THEN count(*) FILTER (WHERE c.state::text IN ('failed', 'timed_out', 'errored')) || ' failed'
                        END,
                        NULL, NULL, NULL, false
                 FROM compiles c
                 WHERE (c.requested_by = $1 OR c.workspace_id = $2)
                   AND c.queued_at > now() - interval '60 days'
                 GROUP BY date_trunc('day', c.queued_at)
                 UNION ALL
                 SELECT date_trunc('day', a.created_at) + interval '12 hours', 'ai',
                        count(*) || CASE WHEN count(*) = 1 THEN ' AI request' ELSE ' AI requests' END,
                        round(sum(a.millicredits) / 1000.0, 1) || ' credits',
                        NULL, NULL, NULL, false
                 FROM ai_usage a
                 WHERE (a.user_id = $1 OR a.workspace_id = $2)
                   AND a.created_at > now() - interval '60 days'
                 GROUP BY date_trunc('day', a.created_at)
                 UNION ALL
                 SELECT e.created_at, 'team', replace(e.action, '_', ' '),
                        concat_ws(' · ', w.name, e.subject_email, e.detail), NULL, NULL, NULL, false
                 FROM team_events e JOIN workspaces w ON w.id = e.workspace_id
                 WHERE e.workspace_id = $2 OR e.subject_user_id = $1
                 UNION ALL
                 SELECT m.at, 'billing',
                        CASE m.kind WHEN 'new' THEN 'Started paying'
                                    WHEN 'reactivation' THEN 'Came back'
                                    WHEN 'expansion' THEN 'Upgraded'
                                    WHEN 'contraction' THEN 'Downgraded'
                                    ELSE 'Stopped paying' END,
                        m.plan, m.delta, m.currency, NULL, m.kind = 'churn'
                 FROM stripe_mrr_movements m JOIN stripe_customers c ON c.id = m.customer_id
                 WHERE c.workspace_id = $2
                 UNION ALL
                 SELECT COALESCE(s.canceled_at, s.synced_at), 'billing',
                        'Asked to cancel', s.cancellation_reason, NULL, NULL, NULL, true
                 FROM stripe_subscriptions s JOIN stripe_customers c ON c.id = s.customer_id
                 WHERE c.workspace_id = $2 AND s.cancel_at_period_end AND s.ended_at IS NULL
                 UNION ALL
                 SELECT COALESCE(i.paid_at, i.created_at), 'payment',
                        CASE WHEN i.status = 'paid' THEN 'Invoice paid'
                             WHEN i.status = 'open' AND i.first_failed_at IS NOT NULL THEN 'Payment failed'
                             WHEN i.status = 'open' THEN 'Invoice open'
                             ELSE 'Invoice ' || i.status END,
                        i.number,
                        CASE WHEN i.status = 'paid' THEN i.amount_paid ELSE i.amount_due END,
                        i.currency, i.hosted_invoice_url,
                        i.status IN ('uncollectible') OR (i.status = 'open' AND i.first_failed_at IS NOT NULL)
                 FROM stripe_invoices i JOIN stripe_customers c ON c.id = i.customer_id
                 WHERE c.workspace_id = $2 AND i.status <> 'draft' AND i.total > 0
                 UNION ALL
                 SELECT ch.created_at, 'payment', 'Payment failed', ch.failure_message,
                        ch.amount, ch.currency, NULL, true
                 FROM stripe_charges ch JOIN stripe_customers c ON c.id = ch.customer_id
                 WHERE c.workspace_id = $2 AND ch.status = 'failed' AND ch.invoice_id IS NULL
                 UNION ALL
                 SELECT r.created_at, 'refund', 'Refunded', r.reason, r.amount, r.currency, NULL, false
                 FROM stripe_refunds r JOIN stripe_charges ch ON ch.id = r.charge_id
                 JOIN stripe_customers c ON c.id = ch.customer_id
                 WHERE c.workspace_id = $2
                 UNION ALL
                 SELECT d.created_at, 'dispute', 'Disputed a payment',
                        concat_ws(' · ', d.reason, d.status), d.amount, d.currency, NULL, true
                 FROM stripe_disputes d JOIN stripe_charges ch ON ch.id = d.charge_id
                 JOIN stripe_customers c ON c.id = ch.customer_id
                 WHERE c.workspace_id = $2
                 UNION ALL
                 SELECT g.created_at, 'admin', 'AI credits granted', g.reason,
                        NULL, NULL, NULL, false
                 FROM ai_credit_grants g WHERE g.workspace_id = $2
                 UNION ALL
                 SELECT g.created_at, 'admin', 'Plan granted: ' || g.plan, g.reason,
                        NULL, NULL, NULL, false
                 FROM plan_grants g WHERE g.workspace_id = $2
                 UNION ALL
                 SELECT a.created_at, 'admin', replace(a.action, '.', ' '),
                        'by ' || a.actor_email, NULL, NULL, NULL, false
                 FROM admin_audit a
                 WHERE (a.target_kind = 'user' AND a.target_id = $1::text)
                    OR (a.target_kind IN ('workspace', 'team') AND a.target_id = $2::text)
                 UNION ALL
                 SELECT st.created_at, 'support',
                        'Asked support #' || st.number, st.subject, NULL, NULL,
                        st.id::text, st.status = 'open'
                 FROM support_tickets st WHERE st.user_id = $1
                 UNION ALL
                 SELECT n.created_at, 'note', 'Note', left(n.body, 200), NULL, NULL, NULL,
                        false
                 FROM customer_notes n WHERE n.user_id = $1 OR n.workspace_id = $2
                 UNION ALL
                 SELECT r.created_at, 'nps', 'Gave NPS ' || r.score || '/10', r.comment, NULL,
                        NULL, NULL, r.score <= 6
                 FROM nps_responses r WHERE r.user_id = $1
                 UNION ALL
                 SELECT f.created_at, 'cancel',
                        CASE f.outcome WHEN 'canceled' THEN 'Canceled the plan'
                                       WHEN 'paused' THEN 'Paused instead of canceling'
                                       WHEN 'discounted' THEN 'Took a discount to stay'
                                       ELSE 'Started to cancel, then kept the plan' END,
                        replace(f.reason, '_', ' ') || COALESCE(': ' || f.detail, ''),
                        NULL, NULL, NULL, f.outcome = 'canceled'
                 FROM cancel_feedback f WHERE f.user_id = $1
                 UNION ALL
                 SELECT ls.sent_at, 'email', 'Email: ' || replace(ls.kind, '_', ' '), NULL,
                        NULL, NULL, NULL, false
                 FROM lifecycle_sends ls WHERE ls.user_id = $1
                 UNION ALL
                 SELECT cs.sent_at, 'email', 'Email: ' || c.name, c.subject, NULL, NULL, NULL,
                        false
                 FROM campaign_sends cs JOIN campaigns c ON c.id = cs.campaign_id
                 WHERE cs.user_id = $1 AND cs.state = 'sent' AND cs.sent_at IS NOT NULL
               ) t
               ORDER BY at DESC
               LIMIT $3"#,
            user,
            workspace,
            limit
        )
        .fetch_all(self.pool)
        .await?)
    }
}
