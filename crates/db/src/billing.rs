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

    /// The Stripe customer of a workspace's latest subscription.
    pub async fn customer_for(&self, workspace_id: Uuid) -> DbResult<Option<String>> {
        Ok(sqlx::query_scalar!(
            "SELECT stripe_customer_id FROM subscriptions WHERE workspace_id = $1
             ORDER BY created_at DESC LIMIT 1",
            workspace_id
        )
        .fetch_optional(self.pool)
        .await?)
    }

    /// The workspace a Stripe subscription belongs to.
    pub async fn workspace_of(&self, stripe_subscription_id: &str) -> DbResult<Option<Uuid>> {
        Ok(sqlx::query_scalar!(
            "SELECT workspace_id FROM subscriptions WHERE stripe_subscription_id = $1",
            stripe_subscription_id
        )
        .fetch_optional(self.pool)
        .await?)
    }

    /// The grace period of a subscription, when it is in one.
    pub async fn grace_of(&self, stripe_subscription_id: &str) -> DbResult<Option<OffsetDateTime>> {
        Ok(sqlx::query_scalar!(
            "SELECT grace_until FROM subscriptions WHERE stripe_subscription_id = $1",
            stripe_subscription_id
        )
        .fetch_optional(self.pool)
        .await?
        .flatten())
    }

    /// A payment failed: past due, with rights until `grace_until` (kept
    /// when a grace period already runs). Returns the workspace and the
    /// grace end, or `None` for an unknown subscription.
    pub async fn payment_failed(
        &self,
        stripe_subscription_id: &str,
        grace_until: OffsetDateTime,
    ) -> DbResult<Option<(Uuid, OffsetDateTime)>> {
        let row = sqlx::query!(
            r#"UPDATE subscriptions
               SET status = 'past_due', grace_until = COALESCE(grace_until, $2), updated_at = now()
               WHERE stripe_subscription_id = $1
               RETURNING workspace_id, grace_until AS "grace_until!""#,
            stripe_subscription_id,
            grace_until
        )
        .fetch_optional(self.pool)
        .await?;
        Ok(row.map(|r| (r.workspace_id, r.grace_until)))
    }

    /// A payment went through: back to active, grace period over. Returns
    /// whether the subscription was in trouble before.
    pub async fn payment_succeeded(&self, stripe_subscription_id: &str) -> DbResult<bool> {
        let row = sqlx::query_scalar!(
            r#"UPDATE subscriptions
               SET status = 'active', grace_until = NULL, updated_at = now()
               WHERE stripe_subscription_id = $1 AND status IN ('past_due', 'unpaid')
               RETURNING id"#,
            stripe_subscription_id
        )
        .fetch_optional(self.pool)
        .await?;
        Ok(row.is_some())
    }

    /// Team subscriptions whose seat count differs from the team's members:
    /// `(stripe subscription id, seats, members)`.
    pub async fn seat_mismatches(&self) -> DbResult<Vec<(String, i32, i32)>> {
        let rows = sqlx::query!(
            r#"SELECT s.stripe_subscription_id, s.seats,
                      (SELECT count(*) FROM workspace_members m
                       WHERE m.workspace_id = s.workspace_id)::int AS "members!"
               FROM subscriptions s
               JOIN workspaces w ON w.id = s.workspace_id AND w.kind = 'team'
               WHERE s.status IN ('active', 'trialing', 'past_due')"#
        )
        .fetch_all(self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .filter(|r| r.members.max(1) != r.seats)
            .map(|r| (r.stripe_subscription_id, r.seats, r.members.max(1)))
            .collect())
    }

    /// Who hears about a workspace's billing: the owner of a personal
    /// workspace, the owners and admins of a team.
    pub async fn billing_contacts(&self, workspace_id: Uuid) -> DbResult<Vec<Uuid>> {
        Ok(sqlx::query_scalar!(
            r#"SELECT owner_id AS "id!" FROM workspaces WHERE id = $1 AND owner_id IS NOT NULL
               UNION
               SELECT user_id FROM workspace_members
               WHERE workspace_id = $1 AND role = 'admin'"#,
            workspace_id
        )
        .fetch_all(self.pool)
        .await?)
    }
}
