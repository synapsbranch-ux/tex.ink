//! Subscriptions and manual plan grants, as read by entitlement resolution.

use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use texink_contracts::new_id;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::DbResult;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(type_name = "subscription_status", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum SubscriptionStatus {
    Incomplete,
    Trialing,
    Active,
    PastDue,
    Canceled,
    Unpaid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type)]
#[sqlx(type_name = "billing_period", rename_all = "lowercase")]
#[serde(rename_all = "lowercase")]
pub enum BillingPeriod {
    Monthly,
    Annual,
}

#[derive(Debug, Clone)]
pub struct Subscription {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub plan: String,
    pub status: SubscriptionStatus,
    pub period: BillingPeriod,
    pub seats: i32,
    pub current_period_end: OffsetDateTime,
    pub cancel_at_period_end: bool,
    pub grace_until: Option<OffsetDateTime>,
}

#[derive(Debug, Clone)]
pub struct PlanGrant {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub plan: String,
    pub seats: i32,
    pub reason: String,
    pub starts_at: OffsetDateTime,
    pub ends_at: Option<OffsetDateTime>,
    pub revoked_at: Option<OffsetDateTime>,
}

pub struct NewGrant<'a> {
    pub workspace_id: Uuid,
    pub plan: &'a str,
    pub seats: i32,
    pub reason: &'a str,
    pub granted_by: Option<Uuid>,
    pub ends_at: Option<OffsetDateTime>,
}

pub struct Billing<'a> {
    pub(crate) pool: &'a PgPool,
}

impl Billing<'_> {
    pub async fn subscriptions_for(&self, workspace_id: Uuid) -> DbResult<Vec<Subscription>> {
        Ok(sqlx::query_as!(
            Subscription,
            r#"SELECT id, workspace_id, plan, status AS "status: SubscriptionStatus",
                      period AS "period: BillingPeriod", seats, current_period_end,
                      cancel_at_period_end, grace_until
               FROM subscriptions WHERE workspace_id = $1"#,
            workspace_id
        )
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn grants_for(&self, workspace_id: Uuid) -> DbResult<Vec<PlanGrant>> {
        Ok(sqlx::query_as!(
            PlanGrant,
            r#"SELECT id, workspace_id, plan, seats, reason, starts_at, ends_at, revoked_at
               FROM plan_grants WHERE workspace_id = $1 AND revoked_at IS NULL"#,
            workspace_id
        )
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn grant(&self, new: NewGrant<'_>) -> DbResult<PlanGrant> {
        Ok(sqlx::query_as!(
            PlanGrant,
            r#"INSERT INTO plan_grants (id, workspace_id, plan, seats, reason, granted_by, ends_at)
               VALUES ($1, $2, $3, $4, $5, $6, $7)
               RETURNING id, workspace_id, plan, seats, reason, starts_at, ends_at, revoked_at"#,
            new_id(),
            new.workspace_id,
            new.plan,
            new.seats,
            new.reason,
            new.granted_by,
            new.ends_at,
        )
        .fetch_one(self.pool)
        .await?)
    }

    /// Inserts or updates a subscription by its Stripe id. Used by the
    /// billing webhook handler and by tests.
    #[allow(clippy::too_many_arguments)]
    pub async fn upsert_subscription(
        &self,
        workspace_id: Uuid,
        plan: &str,
        status: SubscriptionStatus,
        period: BillingPeriod,
        seats: i32,
        stripe_customer_id: &str,
        stripe_subscription_id: &str,
        current_period_end: OffsetDateTime,
        cancel_at_period_end: bool,
        grace_until: Option<OffsetDateTime>,
    ) -> DbResult<Subscription> {
        Ok(sqlx::query_as!(
            Subscription,
            r#"INSERT INTO subscriptions
                 (id, workspace_id, plan, status, period, seats, stripe_customer_id,
                  stripe_subscription_id, current_period_end, cancel_at_period_end, grace_until)
               VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
               ON CONFLICT (stripe_subscription_id) DO UPDATE SET
                 plan = EXCLUDED.plan, status = EXCLUDED.status, period = EXCLUDED.period,
                 seats = EXCLUDED.seats, current_period_end = EXCLUDED.current_period_end,
                 cancel_at_period_end = EXCLUDED.cancel_at_period_end,
                 grace_until = EXCLUDED.grace_until, updated_at = now()
               RETURNING id, workspace_id, plan, status AS "status: SubscriptionStatus",
                         period AS "period: BillingPeriod", seats, current_period_end,
                         cancel_at_period_end, grace_until"#,
            new_id(),
            workspace_id,
            plan,
            status as SubscriptionStatus,
            period as BillingPeriod,
            seats,
            stripe_customer_id,
            stripe_subscription_id,
            current_period_end,
            cancel_at_period_end,
            grace_until,
        )
        .fetch_one(self.pool)
        .await?)
    }
}
