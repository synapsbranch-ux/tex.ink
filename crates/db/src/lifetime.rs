//! Lifetime licences: one-time purchases and admin grants of a plan for the
//! life of the product. See the `lifetime_licenses` migration.

use serde::Serialize;
use sqlx::PgPool;
use texink_contracts::new_id;
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{DbError, DbResult};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
pub struct LifetimeLicense {
    pub id: Uuid,
    pub workspace_id: Uuid,
    pub buyer_id: Option<Uuid>,
    /// `solo`, `duo` or `team`.
    pub tier: String,
    /// `stripe` or `admin`.
    pub source: String,
    /// `pending`, `active`, `upgraded`, `refunded`, `revoked` or `expired`.
    pub status: String,
    pub amount_cents: i32,
    pub credit_cents: i32,
    pub refunded_cents: i32,
    pub currency: String,
    pub upgraded_from: Option<Uuid>,
    pub stripe_session_id: Option<String>,
    pub stripe_payment_intent: Option<String>,
    pub note: Option<String>,
    pub granted_by: Option<Uuid>,
    pub activated_at: Option<OffsetDateTime>,
    pub ended_at: Option<OffsetDateTime>,
    pub end_reason: Option<String>,
    pub created_at: OffsetDateTime,
}

/// A licence row with names, for lists.
#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct LifetimeRow {
    #[sqlx(flatten)]
    #[serde(flatten)]
    pub license: LifetimeLicense,
    pub workspace_name: String,
    /// `personal` or `team`.
    pub workspace_kind: String,
    pub buyer_email: Option<String>,
}

/// Sales figures.
#[derive(Debug, Clone, Default, Serialize, sqlx::FromRow)]
pub struct LifetimeTotals {
    /// Licences bought through Stripe and not refunded (an upgrade counts
    /// with the licence it replaced).
    pub sold: i64,
    pub granted: i64,
    pub active: i64,
    pub refunded: i64,
    pub revenue_cents: i64,
    pub refunded_cents: i64,
}

pub struct NewLicense<'a> {
    pub workspace_id: Uuid,
    pub buyer_id: Option<Uuid>,
    pub tier: &'a str,
    pub source: &'a str,
    pub status: &'a str,
    pub amount_cents: i32,
    pub credit_cents: i32,
    pub currency: &'a str,
    pub upgraded_from: Option<Uuid>,
    pub stripe_session_id: Option<&'a str>,
    pub note: Option<&'a str>,
    pub granted_by: Option<Uuid>,
}

const COLUMNS: &str = "l.id, l.workspace_id, l.buyer_id, l.tier, l.source, l.status, l.amount_cents, \
     l.credit_cents, l.refunded_cents, l.currency, l.upgraded_from, l.stripe_session_id, \
     l.stripe_payment_intent, l.note, l.granted_by, l.activated_at, l.ended_at, l.end_reason, \
     l.created_at";

pub struct Lifetime<'a> {
    pub(crate) pool: &'a PgPool,
}

impl Lifetime<'_> {
    pub async fn create(&self, new: NewLicense<'_>) -> DbResult<LifetimeLicense> {
        let active = new.status == "active";
        Ok(sqlx::query_as::<_, LifetimeLicense>(sqlx::AssertSqlSafe(format!(
            "INSERT INTO lifetime_licenses AS l (id, workspace_id, buyer_id, tier, source, status, \
             amount_cents, credit_cents, currency, upgraded_from, stripe_session_id, note, granted_by, \
             activated_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13, \
             CASE WHEN $14 THEN now() END) RETURNING {COLUMNS}"
        )))
        .bind(new_id())
        .bind(new.workspace_id)
        .bind(new.buyer_id)
        .bind(new.tier)
        .bind(new.source)
        .bind(new.status)
        .bind(new.amount_cents)
        .bind(new.credit_cents)
        .bind(new.currency)
        .bind(new.upgraded_from)
        .bind(new.stripe_session_id)
        .bind(new.note)
        .bind(new.granted_by)
        .bind(active)
        .fetch_one(self.pool)
        .await?)
    }

    pub async fn get(&self, id: Uuid) -> DbResult<LifetimeLicense> {
        sqlx::query_as::<_, LifetimeLicense>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS} FROM lifetime_licenses l WHERE l.id = $1"
        )))
        .bind(id)
        .fetch_optional(self.pool)
        .await?
        .ok_or(DbError::NotFound("lifetime licence"))
    }

    /// Active licences of a workspace, for entitlements.
    pub async fn active_for(&self, workspace_id: Uuid) -> DbResult<Vec<LifetimeLicense>> {
        Ok(
            sqlx::query_as::<_, LifetimeLicense>(sqlx::AssertSqlSafe(format!(
                "SELECT {COLUMNS} FROM lifetime_licenses l \
             WHERE l.workspace_id = $1 AND l.status = 'active' ORDER BY l.created_at"
            )))
            .bind(workspace_id)
            .fetch_all(self.pool)
            .await?,
        )
    }

    /// Licences a person bought or that sit on their workspaces (personal
    /// and the teams they belong to), newest first. Pending and expired
    /// checkouts are left out.
    pub async fn for_user(&self, user_id: Uuid) -> DbResult<Vec<LifetimeRow>> {
        Ok(sqlx::query_as::<_, LifetimeRow>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS}, w.name AS workspace_name, w.kind::text AS workspace_kind, u.email AS buyer_email \
             FROM lifetime_licenses l JOIN workspaces w ON w.id = l.workspace_id \
             LEFT JOIN users u ON u.id = l.buyer_id \
             WHERE l.status NOT IN ('pending', 'expired') AND (l.buyer_id = $1 OR w.owner_id = $1 \
                OR l.workspace_id IN (SELECT workspace_id FROM workspace_members WHERE user_id = $1)) \
             ORDER BY l.created_at DESC"
        )))
        .bind(user_id)
        .fetch_all(self.pool)
        .await?)
    }

    /// Every licence, newest first, for the admin console.
    pub async fn list(&self, limit: i64) -> DbResult<Vec<LifetimeRow>> {
        Ok(sqlx::query_as::<_, LifetimeRow>(sqlx::AssertSqlSafe(format!(
            "SELECT {COLUMNS}, w.name AS workspace_name, w.kind::text AS workspace_kind, u.email AS buyer_email \
             FROM lifetime_licenses l JOIN workspaces w ON w.id = l.workspace_id \
             LEFT JOIN users u ON u.id = l.buyer_id \
             WHERE l.status NOT IN ('pending', 'expired') \
             ORDER BY l.created_at DESC LIMIT $1"
        )))
        .bind(limit)
        .fetch_all(self.pool)
        .await?)
    }

    /// How many licences were sold: the count the sale cap applies to.
    /// Open checkouts of the last hour count too, so the cap holds while
    /// people pay.
    pub async fn sold_count(&self) -> DbResult<i64> {
        Ok(sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM lifetime_licenses WHERE source = 'stripe' AND upgraded_from IS NULL \
             AND (status IN ('active', 'upgraded') \
                  OR (status = 'pending' AND created_at > now() - interval '1 hour'))",
        )
        .fetch_one(self.pool)
        .await?)
    }

    pub async fn totals(&self) -> DbResult<LifetimeTotals> {
        Ok(sqlx::query_as::<_, LifetimeTotals>(
            "SELECT \
               count(*) FILTER (WHERE source = 'stripe' AND upgraded_from IS NULL AND status IN ('active', 'upgraded')) AS sold, \
               count(*) FILTER (WHERE source = 'admin' AND status = 'active') AS granted, \
               count(*) FILTER (WHERE status = 'active') AS active, \
               count(*) FILTER (WHERE status = 'refunded') AS refunded, \
               COALESCE(sum(amount_cents) FILTER (WHERE source = 'stripe' AND status <> 'pending' AND status <> 'expired'), 0)::bigint AS revenue_cents, \
               COALESCE(sum(refunded_cents), 0)::bigint AS refunded_cents \
             FROM lifetime_licenses",
        )
        .fetch_one(self.pool)
        .await?)
    }

    pub async fn by_session(&self, session: &str) -> DbResult<Option<LifetimeLicense>> {
        Ok(
            sqlx::query_as::<_, LifetimeLicense>(sqlx::AssertSqlSafe(format!(
                "SELECT {COLUMNS} FROM lifetime_licenses l WHERE l.stripe_session_id = $1"
            )))
            .bind(session)
            .fetch_optional(self.pool)
            .await?,
        )
    }

    pub async fn by_payment_intent(&self, intent: &str) -> DbResult<Option<LifetimeLicense>> {
        Ok(
            sqlx::query_as::<_, LifetimeLicense>(sqlx::AssertSqlSafe(format!(
                "SELECT {COLUMNS} FROM lifetime_licenses l WHERE l.stripe_payment_intent = $1"
            )))
            .bind(intent)
            .fetch_optional(self.pool)
            .await?,
        )
    }

    pub async fn set_session(&self, id: Uuid, session: &str) -> DbResult<()> {
        sqlx::query("UPDATE lifetime_licenses SET stripe_session_id = $2 WHERE id = $1")
            .bind(id)
            .bind(session)
            .execute(self.pool)
            .await?;
        Ok(())
    }

    /// Activates a paid checkout once. An upgrade retires the licence it
    /// replaces in the same transaction. Returns the licence when this call
    /// activated it.
    pub async fn activate(
        &self,
        session: &str,
        payment_intent: &str,
    ) -> DbResult<Option<LifetimeLicense>> {
        let mut tx = self.pool.begin().await?;
        let license = sqlx::query_as::<_, LifetimeLicense>(sqlx::AssertSqlSafe(format!(
            "UPDATE lifetime_licenses l SET status = 'active', activated_at = now(), \
             stripe_payment_intent = NULLIF($2, '') \
             WHERE l.stripe_session_id = $1 AND l.status IN ('pending', 'expired') RETURNING {COLUMNS}"
        )))
        .bind(session)
        .bind(payment_intent)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(l) = &license
            && let Some(old) = l.upgraded_from
        {
            sqlx::query(
                "UPDATE lifetime_licenses SET status = 'upgraded', ended_at = now(), \
                 end_reason = 'upgraded' WHERE id = $1 AND status = 'active'",
            )
            .bind(old)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(license)
    }

    pub async fn expire_pending(&self, session: &str) -> DbResult<()> {
        sqlx::query(
            "UPDATE lifetime_licenses SET status = 'expired' \
             WHERE stripe_session_id = $1 AND status = 'pending'",
        )
        .bind(session)
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Ends an active licence (`refunded` or `revoked`), recording what was
    /// paid back. A refunded upgrade gives the replaced licence back.
    pub async fn end(
        &self,
        id: Uuid,
        status: &str,
        reason: &str,
        refunded_cents: i32,
    ) -> DbResult<LifetimeLicense> {
        let mut tx = self.pool.begin().await?;
        let license = sqlx::query_as::<_, LifetimeLicense>(sqlx::AssertSqlSafe(format!(
            "UPDATE lifetime_licenses l SET status = $2, ended_at = now(), end_reason = $3, \
             refunded_cents = l.refunded_cents + $4 \
             WHERE l.id = $1 AND l.status = 'active' RETURNING {COLUMNS}"
        )))
        .bind(id)
        .bind(status)
        .bind(reason)
        .bind(refunded_cents)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(DbError::Conflict("this licence is not active"))?;
        if status == "refunded"
            && let Some(old) = license.upgraded_from
        {
            sqlx::query(
                "UPDATE lifetime_licenses SET status = 'active', ended_at = NULL, end_reason = NULL \
                 WHERE id = $1 AND status = 'upgraded'",
            )
            .bind(old)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(license)
    }

    /// Adds a refund made outside TexInk (Stripe dashboard) to a licence;
    /// a full refund ends it.
    pub async fn record_refund(
        &self,
        intent: &str,
        total_refunded_cents: i32,
    ) -> DbResult<Option<LifetimeLicense>> {
        let Some(license) = self.by_payment_intent(intent).await? else {
            return Ok(None);
        };
        let extra = total_refunded_cents - license.refunded_cents;
        if extra <= 0 {
            return Ok(None);
        }
        if license.status == "active" && total_refunded_cents >= license.amount_cents {
            return self
                .end(license.id, "refunded", "refunded on Stripe", extra)
                .await
                .map(Some);
        }
        sqlx::query(
            "UPDATE lifetime_licenses SET refunded_cents = $2 WHERE id = $1 AND refunded_cents < $2",
        )
        .bind(license.id)
        .bind(total_refunded_cents)
        .execute(self.pool)
        .await?;
        Ok(None)
    }
}
