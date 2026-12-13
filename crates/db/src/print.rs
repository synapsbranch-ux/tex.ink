//! Printed-copy orders (P1): what was ordered, payment and printer state.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::PgPool;
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::DbResult;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, sqlx::Type, ToSchema)]
#[sqlx(type_name = "print_order_status", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum OrderStatus {
    PendingPayment,
    Paid,
    Submitted,
    InProduction,
    Shipped,
    Canceled,
    Refunded,
    Failed,
}

#[derive(Debug, Clone)]
pub struct Order {
    pub id: Uuid,
    pub user_id: Uuid,
    pub project_id: Option<Uuid>,
    pub title: String,
    pub options: Value,
    pub pod_package_id: String,
    pub page_count: i32,
    pub quantity: i32,
    pub shipping_level: String,
    pub address: Value,
    pub currency: String,
    pub cost_cents: i64,
    pub price_cents: i64,
    pub interior_sha256: String,
    pub cover_sha256: String,
    pub status: OrderStatus,
    pub stripe_session_id: Option<String>,
    pub payment_intent: Option<String>,
    pub lulu_job_id: Option<i64>,
    pub lulu_status: Option<String>,
    pub status_message: Option<String>,
    pub tracking_urls: Vec<String>,
    pub carrier: Option<String>,
    pub arrival_min: Option<String>,
    pub arrival_max: Option<String>,
    pub paid_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
    pub updated_at: OffsetDateTime,
}

pub struct NewOrder<'a> {
    pub id: Uuid,
    pub user_id: Uuid,
    pub project_id: Uuid,
    pub title: &'a str,
    pub options: &'a Value,
    pub pod_package_id: &'a str,
    pub page_count: i32,
    pub quantity: i32,
    pub shipping_level: &'a str,
    pub address: &'a Value,
    pub currency: &'a str,
    pub cost_cents: i64,
    pub price_cents: i64,
    pub interior_sha256: &'a str,
    pub cover_sha256: &'a str,
}

/// What the printer last said about a job.
pub struct JobState<'a> {
    pub lulu_status: &'a str,
    pub status: OrderStatus,
    pub message: Option<&'a str>,
    pub tracking_urls: &'a [String],
    pub carrier: Option<&'a str>,
    pub arrival_min: Option<&'a str>,
    pub arrival_max: Option<&'a str>,
}

pub struct PrintOrders<'a> {
    pub(crate) pool: &'a PgPool,
}

impl PrintOrders<'_> {
    pub async fn create(&self, new: NewOrder<'_>) -> DbResult<()> {
        sqlx::query!(
            "INSERT INTO print_orders (id, user_id, project_id, title, options, pod_package_id,
                 page_count, quantity, shipping_level, address, currency, cost_cents,
                 price_cents, interior_sha256, cover_sha256)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15)",
            new.id,
            new.user_id,
            new.project_id,
            new.title,
            new.options,
            new.pod_package_id,
            new.page_count,
            new.quantity,
            new.shipping_level,
            new.address,
            new.currency,
            new.cost_cents,
            new.price_cents,
            new.interior_sha256,
            new.cover_sha256
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    pub async fn set_session(&self, id: Uuid, session: &str) -> DbResult<()> {
        sqlx::query!(
            "UPDATE print_orders SET stripe_session_id = $2, updated_at = now() WHERE id = $1",
            id,
            session
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    pub async fn get(&self, id: Uuid) -> DbResult<Option<Order>> {
        Ok(sqlx::query_as!(
            Order,
            r#"SELECT id, user_id, project_id, title, options, pod_package_id, page_count,
                quantity, shipping_level, address, currency, cost_cents, price_cents,
                interior_sha256, cover_sha256, status AS "status: OrderStatus",
                stripe_session_id, payment_intent, lulu_job_id, lulu_status, status_message,
                tracking_urls, carrier, arrival_min, arrival_max, paid_at, created_at,
                updated_at
               FROM print_orders WHERE id = $1"#,
            id
        )
        .fetch_optional(self.pool)
        .await?)
    }

    pub async fn get_by_session(&self, session: &str) -> DbResult<Option<Order>> {
        let id = sqlx::query_scalar!(
            "SELECT id FROM print_orders WHERE stripe_session_id = $1",
            session
        )
        .fetch_optional(self.pool)
        .await?;
        match id {
            Some(id) => self.get(id).await,
            None => Ok(None),
        }
    }

    pub async fn by_lulu(&self, job: i64) -> DbResult<Option<Order>> {
        Ok(sqlx::query_as!(
            Order,
            r#"SELECT id, user_id, project_id, title, options, pod_package_id, page_count,
                quantity, shipping_level, address, currency, cost_cents, price_cents,
                interior_sha256, cover_sha256, status AS "status: OrderStatus",
                stripe_session_id, payment_intent, lulu_job_id, lulu_status, status_message,
                tracking_urls, carrier, arrival_min, arrival_max, paid_at, created_at,
                updated_at
               FROM print_orders WHERE lulu_job_id = $1"#,
            job
        )
        .fetch_optional(self.pool)
        .await?)
    }

    pub async fn list(&self, user_id: Uuid, limit: i64) -> DbResult<Vec<Order>> {
        Ok(sqlx::query_as!(
            Order,
            r#"SELECT id, user_id, project_id, title, options, pod_package_id, page_count,
                quantity, shipping_level, address, currency, cost_cents, price_cents,
                interior_sha256, cover_sha256, status AS "status: OrderStatus",
                stripe_session_id, payment_intent, lulu_job_id, lulu_status, status_message,
                tracking_urls, carrier, arrival_min, arrival_max, paid_at, created_at,
                updated_at
               FROM print_orders WHERE user_id = $1 ORDER BY created_at DESC LIMIT $2"#,
            user_id,
            limit
        )
        .fetch_all(self.pool)
        .await?)
    }

    /// Stripe says the session was paid: moves a pending order to paid,
    /// once. Returns the order when this call moved it.
    pub async fn mark_paid(&self, session: &str, payment_intent: &str) -> DbResult<Option<Order>> {
        let id = sqlx::query_scalar!(
            "UPDATE print_orders SET status = 'paid', payment_intent = $2, paid_at = now(),
                 updated_at = now()
             WHERE stripe_session_id = $1 AND status IN ('pending_payment', 'canceled')
               AND payment_intent IS NULL
             RETURNING id",
            session,
            payment_intent
        )
        .fetch_optional(self.pool)
        .await?;
        match id {
            Some(id) => self.get(id).await,
            None => Ok(None),
        }
    }

    /// Moves an order between states when it is in one of `from`.
    pub async fn transition(
        &self,
        id: Uuid,
        from: &[OrderStatus],
        to: OrderStatus,
        message: Option<&str>,
    ) -> DbResult<bool> {
        Ok(sqlx::query!(
            "UPDATE print_orders SET status = $3, status_message = COALESCE($4, status_message),
                 updated_at = now()
             WHERE id = $1 AND status = ANY($2)",
            id,
            from as &[OrderStatus],
            to as OrderStatus,
            message
        )
        .execute(self.pool)
        .await?
        .rows_affected()
            > 0)
    }

    pub async fn submitted(&self, id: Uuid, job: i64, lulu_status: &str) -> DbResult<()> {
        sqlx::query!(
            "UPDATE print_orders SET status = 'submitted', lulu_job_id = $2, lulu_status = $3,
                 status_message = NULL, updated_at = now()
             WHERE id = $1 AND status IN ('paid', 'failed')",
            id,
            job,
            lulu_status
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Records the printer's state. Returns true when the order's status
    /// changed.
    pub async fn record_job(&self, id: Uuid, state: JobState<'_>) -> DbResult<bool> {
        let before = sqlx::query_scalar!(
            r#"SELECT status AS "status: OrderStatus" FROM print_orders WHERE id = $1 FOR UPDATE"#,
            id
        )
        .fetch_optional(self.pool)
        .await?;
        sqlx::query!(
            "UPDATE print_orders SET lulu_status = $2, status = $3,
                 status_message = COALESCE($4, status_message),
                 tracking_urls = CASE WHEN cardinality($5::text[]) > 0 THEN $5 ELSE tracking_urls END,
                 carrier = COALESCE($6, carrier), arrival_min = COALESCE($7, arrival_min),
                 arrival_max = COALESCE($8, arrival_max), updated_at = now()
             WHERE id = $1",
            id,
            state.lulu_status,
            state.status as OrderStatus,
            state.message,
            state.tracking_urls,
            state.carrier,
            state.arrival_min,
            state.arrival_max
        )
        .execute(self.pool)
        .await?;
        Ok(before != Some(state.status))
    }

    /// Orders whose printer state is worth asking about, oldest news first.
    pub async fn to_poll(&self, quiet_secs: i64, limit: i64) -> DbResult<Vec<Order>> {
        Ok(sqlx::query_as!(
            Order,
            r#"SELECT id, user_id, project_id, title, options, pod_package_id, page_count,
                quantity, shipping_level, address, currency, cost_cents, price_cents,
                interior_sha256, cover_sha256, status AS "status: OrderStatus",
                stripe_session_id, payment_intent, lulu_job_id, lulu_status, status_message,
                tracking_urls, carrier, arrival_min, arrival_max, paid_at, created_at,
                updated_at
               FROM print_orders WHERE (status IN ('submitted', 'in_production')
                      AND updated_at < now() - make_interval(secs => $1))
                  OR status = 'paid'
                  OR (status = 'failed' AND lulu_job_id IS NULL
                      AND updated_at < now() - make_interval(secs => $1))
               ORDER BY updated_at LIMIT $2"#,
            quiet_secs as f64,
            limit
        )
        .fetch_all(self.pool)
        .await?)
    }

    /// Unpaid orders older than a day are canceled.
    pub async fn expire_unpaid(&self) -> DbResult<u64> {
        Ok(sqlx::query!(
            "UPDATE print_orders SET status = 'canceled', updated_at = now(),
                 status_message = 'Payment was not completed.'
             WHERE status = 'pending_payment' AND created_at < now() - interval '1 day'"
        )
        .execute(self.pool)
        .await?
        .rows_affected())
    }
}
