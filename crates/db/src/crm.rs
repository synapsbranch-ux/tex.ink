//! Customer relations: email consent, lifecycle emails, segments,
//! campaigns, the health score, NPS answers and cancellation reasons.
//!
//! Segment filters are built at run time, so this module uses checked
//! runtime queries (`sqlx::query_as`) rather than the compile-time macros.

use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgPool, Postgres, QueryBuilder};
use texink_contracts::new_id;
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::DbResult;
use crate::admin::Page;

/// The kinds of automatic emails.
pub const LIFECYCLE_KINDS: [&str; 6] = [
    "welcome",
    "getting_started",
    "trial_ending",
    "payment_failed",
    "canceled",
    "winback",
];

/// Reasons people can give when they cancel.
pub const CANCEL_REASONS: [&str; 7] = [
    "too_expensive",
    "missing_feature",
    "switched",
    "not_using",
    "finished",
    "technical",
    "other",
];

/// Which customers a segment holds. Every field narrows the list; empty
/// means everyone.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default, deny_unknown_fields)]
pub struct SegmentFilter {
    /// Words in the email or name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub q: Option<String>,
    /// Current plans (`free`, `pro`, …).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub plans: Vec<String>,
    /// With a live paid subscription (or without one).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paying: Option<bool>,
    /// Health levels: `good`, `watch`, `risk`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub health: Vec<String>,
    /// Signed up in the last N days.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub joined_within_days: Option<i32>,
    /// Signed up more than N days ago.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub joined_more_than_days: Option<i32>,
    /// Used TexInk in the last N days.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_within_days: Option<i32>,
    /// Has not used TexInk for N days or more.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inactive_for_days: Option<i32>,
    /// Agreed to product news (or not).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub product_news: Option<bool>,
    /// Email domain, such as `univ-paris.fr` (subdomains match too).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email_domain: Option<String>,
    /// Billing country, ISO code such as `FR`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
    /// Their subscription ends at the end of the period.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub canceling: Option<bool>,
    /// Has a support conversation waiting on us.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open_ticket: Option<bool>,
}

/// One customer in a segment.
#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct SegmentMember {
    pub user_id: Uuid,
    pub email: String,
    pub display_name: String,
    /// Current plan: the live subscription's, else a grant's, else `free`.
    pub plan: String,
    /// Status of the live subscription, if any.
    pub subscription_status: Option<String>,
    pub canceling: bool,
    pub health_score: Option<i16>,
    pub health_level: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub last_active_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub joined_at: OffsetDateTime,
    pub product_news: bool,
    pub country: Option<String>,
}

/// The customer list every segment query starts from.
const BASE: &str = "WITH base AS (
    SELECT u.id AS user_id, u.email, u.display_name, u.created_at AS joined_at,
           u.email_verified,
           COALESCE(s.plan, g.plan, 'free') AS plan,
           s.status::text AS subscription_status,
           COALESCE(s.cancel_at_period_end, false) AS canceling,
           h.score AS health_score, h.level AS health_level,
           (SELECT max(a.day)::timestamptz FROM user_activity_days a WHERE a.user_id = u.id)
               AS last_active_at,
           COALESCE(p.product_news, false) AS product_news,
           (SELECT c.country FROM stripe_customers c WHERE c.workspace_id = w.id
             ORDER BY c.created_at DESC LIMIT 1) AS country,
           EXISTS (SELECT 1 FROM support_tickets t WHERE t.user_id = u.id AND t.status = 'open')
               AS open_ticket
      FROM users u
      JOIN workspaces w ON w.owner_id = u.id AND w.kind = 'personal'
      LEFT JOIN LATERAL (
          SELECT plan, status, cancel_at_period_end FROM subscriptions
           WHERE workspace_id = w.id AND status <> 'canceled'
           ORDER BY created_at DESC LIMIT 1) s ON true
      LEFT JOIN LATERAL (
          SELECT plan FROM plan_grants
           WHERE workspace_id = w.id AND revoked_at IS NULL AND starts_at <= now()
             AND (ends_at IS NULL OR ends_at > now())
           ORDER BY created_at DESC LIMIT 1) g ON true
      LEFT JOIN customer_health h ON h.user_id = u.id
      LEFT JOIN email_preferences p ON p.user_id = u.id
     WHERE u.deleted_at IS NULL AND u.banned_at IS NULL
) ";

const MEMBER_COLUMNS: &str = "user_id, email, display_name, plan, subscription_status, canceling, \
     health_score, health_level, last_active_at, joined_at, product_news, country";

fn days(n: i32) -> i32 {
    n.clamp(0, 36_500)
}

/// Adds the filter's conditions to a query over `base`.
fn push_filter(qb: &mut QueryBuilder<Postgres>, f: &SegmentFilter) {
    qb.push(" WHERE true");
    if let Some(q) = f.q.as_deref().map(str::trim).filter(|q| !q.is_empty()) {
        let like = format!(
            "%{}%",
            q.replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        );
        qb.push(" AND (email ILIKE ")
            .push_bind(like.clone())
            .push(" OR display_name ILIKE ")
            .push_bind(like)
            .push(")");
    }
    if !f.plans.is_empty() {
        qb.push(" AND plan = ANY(")
            .push_bind(f.plans.clone())
            .push(")");
    }
    match f.paying {
        Some(true) => {
            qb.push(" AND subscription_status IN ('active', 'trialing', 'past_due', 'unpaid')");
        }
        Some(false) => {
            qb.push(
                " AND (subscription_status IS NULL OR subscription_status NOT IN ('active', 'trialing', 'past_due', 'unpaid'))",
            );
        }
        None => {}
    }
    if !f.health.is_empty() {
        qb.push(" AND health_level = ANY(")
            .push_bind(f.health.clone())
            .push(")");
    }
    if let Some(n) = f.joined_within_days {
        qb.push(" AND joined_at >= now() - make_interval(days => ")
            .push_bind(days(n))
            .push(")");
    }
    if let Some(n) = f.joined_more_than_days {
        qb.push(" AND joined_at < now() - make_interval(days => ")
            .push_bind(days(n))
            .push(")");
    }
    if let Some(n) = f.active_within_days {
        qb.push(" AND last_active_at >= current_date - ")
            .push_bind(days(n))
            .push("::int");
    }
    if let Some(n) = f.inactive_for_days {
        qb.push(" AND COALESCE(last_active_at, joined_at) < current_date - ")
            .push_bind(days(n))
            .push("::int");
    }
    if let Some(b) = f.product_news {
        qb.push(" AND product_news = ").push_bind(b);
    }
    if let Some(d) = f
        .email_domain
        .as_deref()
        .map(|d| d.trim().trim_start_matches('@').to_ascii_lowercase())
        .filter(|d| !d.is_empty())
    {
        qb.push(" AND (lower(split_part(email, '@', 2)) = ")
            .push_bind(d.clone())
            .push(" OR lower(split_part(email, '@', 2)) LIKE ")
            .push_bind(format!("%.{d}"))
            .push(")");
    }
    if let Some(c) = f
        .country
        .as_deref()
        .map(|c| c.trim().to_ascii_uppercase())
        .filter(|c| !c.is_empty())
    {
        qb.push(" AND upper(country) = ").push_bind(c);
    }
    if let Some(b) = f.canceling {
        qb.push(" AND canceling = ").push_bind(b);
    }
    if let Some(b) = f.open_ticket {
        qb.push(" AND open_ticket = ").push_bind(b);
    }
}

/// A saved segment.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Segment {
    pub id: Uuid,
    pub name: String,
    pub filter: SegmentFilter,
    /// How many customers match now.
    pub members: i64,
    /// Of them, how many agreed to product news (campaign recipients).
    pub reachable: i64,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: OffsetDateTime,
}

#[derive(FromRow)]
struct SegmentRow {
    id: Uuid,
    name: String,
    filter: sqlx::types::Json<SegmentFilter>,
    created_at: OffsetDateTime,
    updated_at: OffsetDateTime,
}

/// An automatic email as the console shows it.
#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct LifecycleTemplate {
    pub kind: String,
    pub enabled: bool,
    pub subject: String,
    pub body: String,
    pub button: String,
    pub path: String,
    /// Sent in the last 30 days.
    pub sent_30d: i64,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: OffsetDateTime,
}

/// A person due an automatic email.
#[derive(Debug, Clone, FromRow)]
pub struct LifecycleTarget {
    pub user_id: Uuid,
    pub email: String,
    pub display_name: String,
    pub reference: String,
}

/// Someone's email choices.
#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct EmailPreferences {
    #[serde(skip)]
    pub user_id: Uuid,
    pub product_news: bool,
    pub tips: bool,
    #[serde(skip)]
    pub unsubscribe_token: String,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub product_news_at: Option<OffsetDateTime>,
}

/// A campaign in the console.
#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct Campaign {
    pub id: Uuid,
    pub name: String,
    pub subject: String,
    pub body: String,
    pub button: String,
    pub path: String,
    pub segment_id: Option<Uuid>,
    pub segment_name: Option<String>,
    #[schema(value_type = SegmentFilter)]
    pub filter: sqlx::types::Json<SegmentFilter>,
    /// `draft`, `sending`, `sent` or `canceled`.
    pub status: String,
    pub recipients: i32,
    pub sent: i64,
    pub failed: i64,
    pub skipped: i64,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub started_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub finished_at: Option<OffsetDateTime>,
}

/// The editable part of a campaign.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CampaignDraft {
    pub name: String,
    pub subject: String,
    pub body: String,
    #[serde(default)]
    pub button: String,
    #[serde(default)]
    pub path: String,
    /// The saved segment to send to; else `filter`.
    pub segment_id: Option<Uuid>,
    #[serde(default)]
    pub filter: SegmentFilter,
}

/// One queued campaign email.
#[derive(Debug, Clone, FromRow)]
pub struct QueuedSend {
    pub campaign_id: Uuid,
    pub user_id: Uuid,
    pub email: String,
    pub display_name: String,
    pub subject: String,
    pub body: String,
    pub button: String,
    pub path: String,
    pub product_news: bool,
    pub unsubscribe_token: Option<String>,
}

/// What the health score is computed from, per person.
#[derive(Debug, Clone, FromRow)]
pub struct HealthInput {
    pub user_id: Uuid,
    pub days_since_active: Option<i32>,
    pub active_last_14: i64,
    pub active_prev_14: i64,
    pub compiles_14: i64,
    pub failed_compiles_14: i64,
    pub payment_failing: bool,
    pub canceling: bool,
    pub tickets_waiting: i64,
    pub last_nps: Option<i16>,
}

/// One line explaining a health score.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema, PartialEq, Eq)]
pub struct HealthFactor {
    /// What it is about, in a few words.
    pub factor: String,
    /// What it adds to or takes from 100.
    pub points: i32,
}

/// A customer's health score.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Health {
    pub score: i16,
    pub level: String,
    pub factors: Vec<HealthFactor>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub computed_at: OffsetDateTime,
}

#[derive(FromRow)]
struct HealthRow {
    score: i16,
    level: String,
    factors: sqlx::types::Json<Vec<HealthFactor>>,
    computed_at: OffsetDateTime,
}

/// An NPS answer.
#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct NpsResponse {
    pub id: Uuid,
    pub user_id: Option<Uuid>,
    pub email: Option<String>,
    pub score: i16,
    pub comment: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
}

/// NPS over a period.
#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct NpsMonth {
    /// First day of the month, `YYYY-MM-01`.
    pub month: String,
    pub responses: i64,
    pub promoters: i64,
    pub detractors: i64,
}

/// A cancellation with its reason.
#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct CancelFeedback {
    pub id: Uuid,
    pub user_id: Option<Uuid>,
    pub email: Option<String>,
    pub reason: String,
    pub detail: Option<String>,
    pub offer: String,
    pub outcome: String,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
}

/// A count per label.
#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct LabelCount {
    pub label: String,
    pub count: i64,
}

/// A new cancellation answer.
pub struct NewCancelFeedback<'a> {
    pub user_id: Uuid,
    pub workspace_id: Uuid,
    pub subscription_id: Option<&'a str>,
    pub reason: &'a str,
    pub detail: Option<&'a str>,
    pub offer: &'a str,
    pub outcome: &'a str,
}

pub struct Crm<'a> {
    pub(crate) pool: &'a PgPool,
}

impl Crm<'_> {
    // ---- Segments -------------------------------------------------------

    /// The customers matching `filter`, most recently active first.
    pub async fn members(
        &self,
        filter: &SegmentFilter,
        limit: i64,
        offset: i64,
    ) -> DbResult<Page<SegmentMember>> {
        let mut count = QueryBuilder::new(BASE);
        count.push("SELECT count(*) FROM base");
        push_filter(&mut count, filter);
        let (total,): (i64,) = count.build_query_as().fetch_one(self.pool).await?;
        let mut qb = QueryBuilder::new(BASE);
        qb.push(format!("SELECT {MEMBER_COLUMNS} FROM base"));
        push_filter(&mut qb, filter);
        qb.push(" ORDER BY last_active_at DESC NULLS LAST, joined_at DESC LIMIT ")
            .push_bind(limit)
            .push(" OFFSET ")
            .push_bind(offset);
        let items = qb.build_query_as().fetch_all(self.pool).await?;
        Ok(Page { total, items })
    }

    /// How many match, and how many of them agreed to product news and
    /// have a verified address.
    pub async fn counts(&self, filter: &SegmentFilter) -> DbResult<(i64, i64)> {
        let mut qb = QueryBuilder::new(BASE);
        qb.push(
            "SELECT count(*), count(*) FILTER (WHERE product_news AND email_verified) FROM base",
        );
        push_filter(&mut qb, filter);
        Ok(qb.build_query_as().fetch_one(self.pool).await?)
    }

    /// Everyone matching, for an export.
    pub async fn all_members(&self, filter: &SegmentFilter) -> DbResult<Vec<SegmentMember>> {
        let mut qb = QueryBuilder::new(BASE);
        qb.push(format!("SELECT {MEMBER_COLUMNS} FROM base"));
        push_filter(&mut qb, filter);
        qb.push(" ORDER BY joined_at LIMIT 100000");
        Ok(qb.build_query_as().fetch_all(self.pool).await?)
    }

    async fn segment_view(&self, row: SegmentRow) -> DbResult<Segment> {
        let (members, reachable) = self.counts(&row.filter).await?;
        Ok(Segment {
            id: row.id,
            name: row.name,
            filter: row.filter.0,
            members,
            reachable,
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
    }

    pub async fn segments(&self) -> DbResult<Vec<Segment>> {
        let rows: Vec<SegmentRow> = sqlx::query_as(
            "SELECT id, name, filter, created_at, updated_at FROM segments ORDER BY name",
        )
        .fetch_all(self.pool)
        .await?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(self.segment_view(row).await?);
        }
        Ok(out)
    }

    pub async fn segment(&self, id: Uuid) -> DbResult<Option<Segment>> {
        let row: Option<SegmentRow> = sqlx::query_as(
            "SELECT id, name, filter, created_at, updated_at FROM segments WHERE id = $1",
        )
        .bind(id)
        .fetch_optional(self.pool)
        .await?;
        match row {
            Some(row) => Ok(Some(self.segment_view(row).await?)),
            None => Ok(None),
        }
    }

    pub async fn create_segment(
        &self,
        name: &str,
        filter: &SegmentFilter,
        by: Uuid,
    ) -> DbResult<Uuid> {
        let id = new_id();
        sqlx::query("INSERT INTO segments (id, name, filter, created_by) VALUES ($1, $2, $3, $4)")
            .bind(id)
            .bind(name)
            .bind(sqlx::types::Json(filter))
            .bind(by)
            .execute(self.pool)
            .await?;
        Ok(id)
    }

    pub async fn update_segment(
        &self,
        id: Uuid,
        name: Option<&str>,
        filter: Option<&SegmentFilter>,
    ) -> DbResult<bool> {
        let done = sqlx::query(
            "UPDATE segments SET name = COALESCE($2, name), filter = COALESCE($3, filter),
                    updated_at = now() WHERE id = $1",
        )
        .bind(id)
        .bind(name)
        .bind(filter.map(sqlx::types::Json))
        .execute(self.pool)
        .await?;
        Ok(done.rows_affected() > 0)
    }

    pub async fn delete_segment(&self, id: Uuid) -> DbResult<bool> {
        let done = sqlx::query("DELETE FROM segments WHERE id = $1")
            .bind(id)
            .execute(self.pool)
            .await?;
        Ok(done.rows_affected() > 0)
    }

    // ---- Email preferences ----------------------------------------------

    /// Someone's choices, made with the defaults on first need.
    pub async fn preferences(&self, user: Uuid) -> DbResult<EmailPreferences> {
        Ok(sqlx::query_as(
            "INSERT INTO email_preferences (user_id, unsubscribe_token)
             VALUES ($1, replace(gen_random_uuid()::text, '-', '') || replace(gen_random_uuid()::text, '-', ''))
             ON CONFLICT (user_id) DO UPDATE SET user_id = excluded.user_id
             RETURNING user_id, product_news, tips, unsubscribe_token, product_news_at",
        )
        .bind(user)
        .fetch_one(self.pool)
        .await?)
    }

    pub async fn set_preferences(
        &self,
        user: Uuid,
        product_news: Option<bool>,
        tips: Option<bool>,
    ) -> DbResult<EmailPreferences> {
        self.preferences(user).await?;
        Ok(sqlx::query_as(
            "UPDATE email_preferences SET
                product_news_at = CASE WHEN $2::boolean IS NOT NULL AND $2 <> product_news
                                       THEN now() ELSE product_news_at END,
                product_news = COALESCE($2, product_news),
                tips = COALESCE($3, tips),
                updated_at = now()
              WHERE user_id = $1
             RETURNING user_id, product_news, tips, unsubscribe_token, product_news_at",
        )
        .bind(user)
        .bind(product_news)
        .bind(tips)
        .fetch_one(self.pool)
        .await?)
    }

    /// The choices behind an unsubscribe link, with the address.
    pub async fn by_token(&self, token: &str) -> DbResult<Option<(EmailPreferences, String)>> {
        let row: Option<(Uuid, bool, bool, String, Option<OffsetDateTime>, String)> =
            sqlx::query_as(
                "SELECT p.user_id, p.product_news, p.tips, p.unsubscribe_token, p.product_news_at, u.email
                   FROM email_preferences p JOIN users u ON u.id = p.user_id
                  WHERE p.unsubscribe_token = $1",
            )
            .bind(token)
            .fetch_optional(self.pool)
            .await?;
        Ok(row.map(
            |(user_id, product_news, tips, unsubscribe_token, at, email)| {
                (
                    EmailPreferences {
                        user_id,
                        product_news,
                        tips,
                        unsubscribe_token,
                        product_news_at: at,
                    },
                    email,
                )
            },
        ))
    }

    // ---- Lifecycle emails -----------------------------------------------

    pub async fn templates(&self) -> DbResult<Vec<LifecycleTemplate>> {
        Ok(sqlx::query_as(
            "SELECT t.kind, t.enabled, t.subject, t.body, t.button, t.path, t.updated_at,
                    (SELECT count(*) FROM lifecycle_sends s
                      WHERE s.kind = t.kind AND s.sent_at > now() - interval '30 days') AS sent_30d
               FROM lifecycle_templates t
              ORDER BY array_position(ARRAY['welcome','getting_started','trial_ending',
                       'payment_failed','canceled','winback'], t.kind)",
        )
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn template(&self, kind: &str) -> DbResult<Option<LifecycleTemplate>> {
        Ok(self.templates().await?.into_iter().find(|t| t.kind == kind))
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn update_template(
        &self,
        kind: &str,
        enabled: Option<bool>,
        subject: Option<&str>,
        body: Option<&str>,
        button: Option<&str>,
        path: Option<&str>,
        by: Uuid,
    ) -> DbResult<bool> {
        let done = sqlx::query(
            "UPDATE lifecycle_templates SET enabled = COALESCE($2, enabled),
                    subject = COALESCE($3, subject), body = COALESCE($4, body),
                    button = COALESCE($5, button), path = COALESCE($6, path),
                    updated_by = $7, updated_at = now()
              WHERE kind = $1",
        )
        .bind(kind)
        .bind(enabled)
        .bind(subject)
        .bind(body)
        .bind(button)
        .bind(path)
        .bind(by)
        .execute(self.pool)
        .await?;
        Ok(done.rows_affected() > 0)
    }

    /// Claims an email before sending it; false when it already went.
    pub async fn claim_send(&self, user: Uuid, kind: &str, reference: &str) -> DbResult<bool> {
        let done = sqlx::query(
            "INSERT INTO lifecycle_sends (user_id, kind, ref) VALUES ($1, $2, $3)
             ON CONFLICT DO NOTHING",
        )
        .bind(user)
        .bind(kind)
        .bind(reference)
        .execute(self.pool)
        .await?;
        Ok(done.rows_affected() > 0)
    }

    /// Gives a claim back after a failed send, so the next run retries.
    pub async fn release_send(&self, user: Uuid, kind: &str, reference: &str) -> DbResult<()> {
        sqlx::query("DELETE FROM lifecycle_sends WHERE user_id = $1 AND kind = $2 AND ref = $3")
            .bind(user)
            .bind(kind)
            .bind(reference)
            .execute(self.pool)
            .await?;
        Ok(())
    }

    /// People due an automatic email of `kind` now.
    pub async fn lifecycle_targets(
        &self,
        kind: &str,
        limit: i64,
    ) -> DbResult<Vec<LifecycleTarget>> {
        // Every query returns user_id, email, display_name, reference and
        // skips people who already got that email for that reference.
        let sql = match kind {
            // Signed up in the last two days (after a few minutes).
            "welcome" => {
                "SELECT u.id AS user_id, u.email, u.display_name, '' AS reference
                   FROM users u
                  WHERE u.email_verified AND u.deleted_at IS NULL AND u.banned_at IS NULL
                    AND u.created_at BETWEEN now() - interval '2 days' AND now() - interval '5 minutes'
                    AND NOT EXISTS (SELECT 1 FROM lifecycle_sends s
                                     WHERE s.user_id = u.id AND s.kind = 'welcome')
                  ORDER BY u.created_at LIMIT $1"
            }
            // Two to seven days in and nothing compiled yet; tips on.
            "getting_started" => {
                "SELECT u.id AS user_id, u.email, u.display_name, '' AS reference
                   FROM users u
                   LEFT JOIN email_preferences p ON p.user_id = u.id
                  WHERE u.email_verified AND u.deleted_at IS NULL AND u.banned_at IS NULL
                    AND u.created_at BETWEEN now() - interval '7 days' AND now() - interval '2 days'
                    AND COALESCE(p.tips, true)
                    AND NOT EXISTS (SELECT 1 FROM compiles c
                                     WHERE c.requested_by = u.id AND c.state = 'succeeded')
                    AND NOT EXISTS (SELECT 1 FROM lifecycle_sends s
                                     WHERE s.user_id = u.id AND s.kind = 'getting_started')
                  ORDER BY u.created_at LIMIT $1"
            }
            // A trial ending within three days.
            "trial_ending" => {
                "SELECT u.id AS user_id, u.email, u.display_name, s.id AS reference
                   FROM stripe_subscriptions s
                   JOIN workspaces w ON w.id = s.workspace_id AND w.kind = 'personal'
                   JOIN users u ON u.id = w.owner_id
                  WHERE s.status = 'trialing' AND NOT s.cancel_at_period_end
                    AND s.trial_end BETWEEN now() AND now() + interval '3 days'
                    AND u.deleted_at IS NULL
                    AND NOT EXISTS (SELECT 1 FROM lifecycle_sends l WHERE l.user_id = u.id
                                     AND l.kind = 'trial_ending' AND l.ref = s.id)
                  LIMIT $1"
            }
            // An open invoice whose payment failed in the last two days.
            "payment_failed" => {
                "SELECT u.id AS user_id, u.email, u.display_name, i.id AS reference
                   FROM stripe_invoices i
                   JOIN stripe_customers c ON c.id = i.customer_id
                   JOIN workspaces w ON w.id = c.workspace_id AND w.kind = 'personal'
                   JOIN users u ON u.id = w.owner_id
                  WHERE i.status = 'open' AND i.first_failed_at > now() - interval '2 days'
                    AND u.deleted_at IS NULL
                    AND NOT EXISTS (SELECT 1 FROM lifecycle_sends l WHERE l.user_id = u.id
                                     AND l.kind = 'payment_failed' AND l.ref = i.id)
                  LIMIT $1"
            }
            // A paid plan that ended in the last two days.
            "canceled" => {
                "SELECT u.id AS user_id, u.email, u.display_name, s.id AS reference
                   FROM stripe_subscriptions s
                   JOIN workspaces w ON w.id = s.workspace_id AND w.kind = 'personal'
                   JOIN users u ON u.id = w.owner_id
                  WHERE s.status = 'canceled' AND s.ended_at > now() - interval '2 days'
                    AND u.deleted_at IS NULL
                    AND NOT EXISTS (SELECT 1 FROM lifecycle_sends l WHERE l.user_id = u.id
                                     AND l.kind = 'canceled' AND l.ref = s.id)
                  LIMIT $1"
            }
            // Thirty days after the end, still not back, and agreed to news.
            "winback" => {
                "SELECT u.id AS user_id, u.email, u.display_name, s.id AS reference
                   FROM stripe_subscriptions s
                   JOIN workspaces w ON w.id = s.workspace_id AND w.kind = 'personal'
                   JOIN users u ON u.id = w.owner_id
                   JOIN email_preferences p ON p.user_id = u.id AND p.product_news
                  WHERE s.status = 'canceled'
                    AND s.ended_at BETWEEN now() - interval '35 days' AND now() - interval '30 days'
                    AND u.deleted_at IS NULL AND u.banned_at IS NULL
                    AND NOT EXISTS (SELECT 1 FROM subscriptions l WHERE l.workspace_id = w.id
                                     AND l.status <> 'canceled')
                    AND NOT EXISTS (SELECT 1 FROM lifecycle_sends l WHERE l.user_id = u.id
                                     AND l.kind = 'winback' AND l.ref = s.id)
                  LIMIT $1"
            }
            _ => return Ok(Vec::new()),
        };
        Ok(sqlx::query_as(sql).bind(limit).fetch_all(self.pool).await?)
    }

    /// The automatic emails someone got, newest first.
    pub async fn sends_of(&self, user: Uuid) -> DbResult<Vec<(String, OffsetDateTime)>> {
        Ok(sqlx::query_as(
            "SELECT kind, sent_at FROM lifecycle_sends WHERE user_id = $1
              UNION ALL
             SELECT 'campaign:' || c.name, s.sent_at FROM campaign_sends s
               JOIN campaigns c ON c.id = s.campaign_id
              WHERE s.user_id = $1 AND s.state = 'sent' AND s.sent_at IS NOT NULL
              ORDER BY 2 DESC LIMIT 100",
        )
        .bind(user)
        .fetch_all(self.pool)
        .await?)
    }

    // ---- Campaigns -------------------------------------------------------

    const CAMPAIGN_SELECT: &'static str = "SELECT c.id, c.name, c.subject, c.body, c.button, c.path,
            c.segment_id, g.name AS segment_name, c.filter, c.status, c.recipients,
            (SELECT count(*) FROM campaign_sends s WHERE s.campaign_id = c.id AND s.state = 'sent') AS sent,
            (SELECT count(*) FROM campaign_sends s WHERE s.campaign_id = c.id AND s.state = 'failed') AS failed,
            (SELECT count(*) FROM campaign_sends s WHERE s.campaign_id = c.id AND s.state = 'skipped') AS skipped,
            c.created_at, c.started_at, c.finished_at
       FROM campaigns c LEFT JOIN segments g ON g.id = c.segment_id";

    pub async fn campaigns(&self) -> DbResult<Vec<Campaign>> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{} ORDER BY c.created_at DESC",
            Self::CAMPAIGN_SELECT
        )))
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn campaign(&self, id: Uuid) -> DbResult<Option<Campaign>> {
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{} WHERE c.id = $1",
            Self::CAMPAIGN_SELECT
        )))
        .bind(id)
        .fetch_optional(self.pool)
        .await?)
    }

    pub async fn create_campaign(&self, d: &CampaignDraft, by: Uuid) -> DbResult<Uuid> {
        let id = new_id();
        sqlx::query(
            "INSERT INTO campaigns (id, name, subject, body, button, path, segment_id, filter, created_by)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
        )
        .bind(id)
        .bind(&d.name)
        .bind(&d.subject)
        .bind(&d.body)
        .bind(&d.button)
        .bind(&d.path)
        .bind(d.segment_id)
        .bind(sqlx::types::Json(&d.filter))
        .bind(by)
        .execute(self.pool)
        .await?;
        Ok(id)
    }

    /// Changes a draft; false when it is not a draft any more.
    pub async fn update_campaign(&self, id: Uuid, d: &CampaignDraft) -> DbResult<bool> {
        let done = sqlx::query(
            "UPDATE campaigns SET name = $2, subject = $3, body = $4, button = $5, path = $6,
                    segment_id = $7, filter = $8, updated_at = now()
              WHERE id = $1 AND status = 'draft'",
        )
        .bind(id)
        .bind(&d.name)
        .bind(&d.subject)
        .bind(&d.body)
        .bind(&d.button)
        .bind(&d.path)
        .bind(d.segment_id)
        .bind(sqlx::types::Json(&d.filter))
        .execute(self.pool)
        .await?;
        Ok(done.rows_affected() > 0)
    }

    pub async fn delete_campaign(&self, id: Uuid) -> DbResult<bool> {
        let done = sqlx::query("DELETE FROM campaigns WHERE id = $1 AND status = 'draft'")
            .bind(id)
            .execute(self.pool)
            .await?;
        Ok(done.rows_affected() > 0)
    }

    /// Queues the campaign for everyone in `filter` who agreed to product
    /// news and has a verified address, in one transaction. Returns the
    /// number queued, or None when it is not a draft any more.
    pub async fn start_campaign(&self, id: Uuid, filter: &SegmentFilter) -> DbResult<Option<i64>> {
        let mut tx = self.pool.begin().await?;
        let started = sqlx::query(
            "UPDATE campaigns SET status = 'sending', started_at = now(), filter = $2, updated_at = now()
              WHERE id = $1 AND status = 'draft'",
        )
        .bind(id)
        .bind(sqlx::types::Json(filter))
        .execute(&mut *tx)
        .await?;
        if started.rows_affected() == 0 {
            return Ok(None);
        }
        let mut qb = QueryBuilder::new(BASE);
        qb.push("INSERT INTO campaign_sends (campaign_id, user_id) SELECT ")
            .push_bind(id)
            .push(", user_id FROM base");
        push_filter(&mut qb, filter);
        qb.push(" AND product_news AND email_verified ON CONFLICT DO NOTHING");
        let queued = qb.build().execute(&mut *tx).await?.rows_affected();
        let queued = i64::try_from(queued).unwrap_or(i64::MAX);
        sqlx::query("UPDATE campaigns SET recipients = $2 WHERE id = $1")
            .bind(id)
            .bind(i32::try_from(queued).unwrap_or(i32::MAX))
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(Some(queued))
    }

    /// Stops a campaign that is sending: what is still queued is skipped.
    pub async fn cancel_campaign(&self, id: Uuid) -> DbResult<bool> {
        let mut tx = self.pool.begin().await?;
        let done = sqlx::query(
            "UPDATE campaigns SET status = 'canceled', finished_at = now(), updated_at = now()
              WHERE id = $1 AND status = 'sending'",
        )
        .bind(id)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE campaign_sends SET state = 'skipped' WHERE campaign_id = $1 AND state = 'queued'",
        )
        .bind(id)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(done.rows_affected() > 0)
    }

    /// The next queued emails of campaigns being sent.
    pub async fn queued_sends(&self, limit: i64) -> DbResult<Vec<QueuedSend>> {
        Ok(sqlx::query_as(
            "SELECT s.campaign_id, s.user_id, u.email, u.display_name, c.subject, c.body,
                    c.button, c.path, COALESCE(p.product_news, false) AS product_news,
                    p.unsubscribe_token
               FROM campaign_sends s
               JOIN campaigns c ON c.id = s.campaign_id AND c.status = 'sending'
               JOIN users u ON u.id = s.user_id
               LEFT JOIN email_preferences p ON p.user_id = s.user_id
              WHERE s.state = 'queued'
              ORDER BY s.campaign_id, s.user_id
              LIMIT $1",
        )
        .bind(limit)
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn mark_campaign_send(
        &self,
        campaign: Uuid,
        user: Uuid,
        state: &str,
        error: Option<&str>,
    ) -> DbResult<()> {
        sqlx::query(
            "UPDATE campaign_sends SET state = $3, error = $4,
                    sent_at = CASE WHEN $3 = 'sent' THEN now() ELSE sent_at END
              WHERE campaign_id = $1 AND user_id = $2",
        )
        .bind(campaign)
        .bind(user)
        .bind(state)
        .bind(error)
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Marks campaigns with nothing left in the queue as sent.
    pub async fn finish_campaigns(&self) -> DbResult<u64> {
        Ok(sqlx::query(
            "UPDATE campaigns c SET status = 'sent', finished_at = now(), updated_at = now()
              WHERE c.status = 'sending'
                AND NOT EXISTS (SELECT 1 FROM campaign_sends s
                                 WHERE s.campaign_id = c.id AND s.state = 'queued')",
        )
        .execute(self.pool)
        .await?
        .rows_affected())
    }

    // ---- Health ----------------------------------------------------------

    /// Inputs of the score for people active in the last 90 days, paying
    /// or new.
    pub async fn health_inputs(&self) -> DbResult<Vec<HealthInput>> {
        Ok(sqlx::query_as(
            "SELECT u.id AS user_id,
                    (current_date - (SELECT max(a.day) FROM user_activity_days a WHERE a.user_id = u.id))::int
                        AS days_since_active,
                    (SELECT count(*) FROM user_activity_days a WHERE a.user_id = u.id
                        AND a.day > current_date - 14) AS active_last_14,
                    (SELECT count(*) FROM user_activity_days a WHERE a.user_id = u.id
                        AND a.day <= current_date - 14 AND a.day > current_date - 28) AS active_prev_14,
                    (SELECT count(*) FROM compiles c WHERE c.requested_by = u.id AND NOT c.auto
                        AND c.queued_at > now() - interval '14 days'
                        AND c.state IN ('succeeded', 'failed', 'timed_out', 'errored')) AS compiles_14,
                    (SELECT count(*) FROM compiles c WHERE c.requested_by = u.id AND NOT c.auto
                        AND c.queued_at > now() - interval '14 days'
                        AND c.state IN ('failed', 'timed_out', 'errored')) AS failed_compiles_14,
                    EXISTS (SELECT 1 FROM subscriptions s WHERE s.workspace_id = w.id
                             AND s.status IN ('past_due', 'unpaid')) AS payment_failing,
                    EXISTS (SELECT 1 FROM subscriptions s WHERE s.workspace_id = w.id
                             AND s.status <> 'canceled' AND s.cancel_at_period_end) AS canceling,
                    (SELECT count(*) FROM support_tickets t WHERE t.user_id = u.id
                        AND t.status = 'open' AND t.last_customer_at < now() - interval '2 days')
                        AS tickets_waiting,
                    (SELECT n.score FROM nps_responses n WHERE n.user_id = u.id
                        AND n.created_at > now() - interval '180 days'
                      ORDER BY n.created_at DESC LIMIT 1) AS last_nps
               FROM users u
               JOIN workspaces w ON w.owner_id = u.id AND w.kind = 'personal'
              WHERE u.deleted_at IS NULL
                AND (u.created_at > now() - interval '90 days'
                     OR EXISTS (SELECT 1 FROM user_activity_days a WHERE a.user_id = u.id
                                 AND a.day > current_date - 90)
                     OR EXISTS (SELECT 1 FROM subscriptions s WHERE s.workspace_id = w.id
                                 AND s.status <> 'canceled'))",
        )
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn save_health(
        &self,
        user: Uuid,
        score: i16,
        level: &str,
        factors: &[HealthFactor],
    ) -> DbResult<()> {
        sqlx::query(
            "INSERT INTO customer_health (user_id, score, level, factors, computed_at)
             VALUES ($1, $2, $3, $4, now())
             ON CONFLICT (user_id) DO UPDATE SET score = excluded.score, level = excluded.level,
                 factors = excluded.factors, computed_at = now()",
        )
        .bind(user)
        .bind(score)
        .bind(level)
        .bind(sqlx::types::Json(factors))
        .execute(self.pool)
        .await?;
        Ok(())
    }

    pub async fn health(&self, user: Uuid) -> DbResult<Option<Health>> {
        let row: Option<HealthRow> = sqlx::query_as(
            "SELECT score, level, factors, computed_at FROM customer_health WHERE user_id = $1",
        )
        .bind(user)
        .fetch_optional(self.pool)
        .await?;
        Ok(row.map(|r| Health {
            score: r.score,
            level: r.level,
            factors: r.factors.0,
            computed_at: r.computed_at,
        }))
    }

    // ---- NPS -------------------------------------------------------------

    /// Whether to ask someone now: in for two weeks, not asked for 90 days.
    pub async fn should_ask_nps(&self, user: Uuid) -> DbResult<bool> {
        let (ask,): (bool,) = sqlx::query_as(
            "SELECT u.created_at < now() - interval '14 days'
                AND NOT EXISTS (SELECT 1 FROM nps_prompts p WHERE p.user_id = u.id
                                 AND p.last_asked_at > now() - interval '90 days')
               FROM users u WHERE u.id = $1",
        )
        .bind(user)
        .fetch_one(self.pool)
        .await?;
        Ok(ask)
    }

    pub async fn mark_nps_asked(&self, user: Uuid) -> DbResult<()> {
        sqlx::query(
            "INSERT INTO nps_prompts (user_id) VALUES ($1)
             ON CONFLICT (user_id) DO UPDATE SET last_asked_at = now()",
        )
        .bind(user)
        .execute(self.pool)
        .await?;
        Ok(())
    }

    pub async fn add_nps(&self, user: Uuid, score: i16, comment: Option<&str>) -> DbResult<Uuid> {
        let id = new_id();
        sqlx::query(
            "INSERT INTO nps_responses (id, user_id, score, comment) VALUES ($1, $2, $3, $4)",
        )
        .bind(id)
        .bind(user)
        .bind(score)
        .bind(comment)
        .execute(self.pool)
        .await?;
        self.mark_nps_asked(user).await?;
        Ok(id)
    }

    pub async fn nps_responses(
        &self,
        user: Option<Uuid>,
        limit: i64,
        offset: i64,
    ) -> DbResult<Page<NpsResponse>> {
        let (total,): (i64,) = sqlx::query_as(
            "SELECT count(*) FROM nps_responses WHERE ($1::uuid IS NULL OR user_id = $1)",
        )
        .bind(user)
        .fetch_one(self.pool)
        .await?;
        let items = sqlx::query_as(
            "SELECT n.id, n.user_id, u.email, n.score, n.comment, n.created_at
               FROM nps_responses n LEFT JOIN users u ON u.id = n.user_id
              WHERE ($1::uuid IS NULL OR n.user_id = $1)
              ORDER BY n.created_at DESC LIMIT $2 OFFSET $3",
        )
        .bind(user)
        .bind(limit)
        .bind(offset)
        .fetch_all(self.pool)
        .await?;
        Ok(Page { total, items })
    }

    /// Answers per month over the last `months` months, oldest first.
    pub async fn nps_months(&self, months: i32) -> DbResult<Vec<NpsMonth>> {
        Ok(sqlx::query_as(
            "SELECT to_char(m, 'YYYY-MM-DD') AS month,
                    count(n.id) AS responses,
                    count(n.id) FILTER (WHERE n.score >= 9) AS promoters,
                    count(n.id) FILTER (WHERE n.score <= 6) AS detractors
               FROM generate_series(date_trunc('month', now()) - make_interval(months => $1 - 1),
                                    date_trunc('month', now()), interval '1 month') AS m
               LEFT JOIN nps_responses n ON date_trunc('month', n.created_at) = m
              GROUP BY m ORDER BY m",
        )
        .bind(months.clamp(1, 36))
        .fetch_all(self.pool)
        .await?)
    }

    // ---- Cancellations ----------------------------------------------------

    /// The Stripe id of a workspace's live subscription.
    pub async fn live_stripe_subscription(&self, workspace: Uuid) -> DbResult<Option<String>> {
        Ok(sqlx::query_scalar(
            "SELECT stripe_subscription_id FROM subscriptions
              WHERE workspace_id = $1 AND status <> 'canceled'
              ORDER BY created_at DESC LIMIT 1",
        )
        .bind(workspace)
        .fetch_optional(self.pool)
        .await?)
    }

    pub async fn add_cancel_feedback(&self, f: &NewCancelFeedback<'_>) -> DbResult<Uuid> {
        let id = new_id();
        sqlx::query(
            "INSERT INTO cancel_feedback (id, user_id, workspace_id, subscription_id, reason,
                                          detail, offer, outcome)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
        )
        .bind(id)
        .bind(f.user_id)
        .bind(f.workspace_id)
        .bind(f.subscription_id)
        .bind(f.reason)
        .bind(f.detail)
        .bind(f.offer)
        .bind(f.outcome)
        .execute(self.pool)
        .await?;
        Ok(id)
    }

    pub async fn cancel_feedback(
        &self,
        user: Option<Uuid>,
        limit: i64,
        offset: i64,
    ) -> DbResult<Page<CancelFeedback>> {
        let (total,): (i64,) = sqlx::query_as(
            "SELECT count(*) FROM cancel_feedback WHERE ($1::uuid IS NULL OR user_id = $1)",
        )
        .bind(user)
        .fetch_one(self.pool)
        .await?;
        let items = sqlx::query_as(
            "SELECT f.id, f.user_id, u.email, f.reason, f.detail, f.offer, f.outcome, f.created_at
               FROM cancel_feedback f LEFT JOIN users u ON u.id = f.user_id
              WHERE ($1::uuid IS NULL OR f.user_id = $1)
              ORDER BY f.created_at DESC LIMIT $2 OFFSET $3",
        )
        .bind(user)
        .bind(limit)
        .bind(offset)
        .fetch_all(self.pool)
        .await?;
        Ok(Page { total, items })
    }

    /// Counts by reason and by outcome over the last `days` days.
    pub async fn cancel_breakdown(
        &self,
        days: i32,
    ) -> DbResult<(Vec<LabelCount>, Vec<LabelCount>)> {
        let reasons = sqlx::query_as(
            "SELECT reason AS label, count(*) AS count FROM cancel_feedback
              WHERE created_at > now() - make_interval(days => $1)
              GROUP BY reason ORDER BY count(*) DESC, reason",
        )
        .bind(days)
        .fetch_all(self.pool)
        .await?;
        let outcomes = sqlx::query_as(
            "SELECT outcome AS label, count(*) AS count FROM cancel_feedback
              WHERE created_at > now() - make_interval(days => $1)
              GROUP BY outcome ORDER BY count(*) DESC, outcome",
        )
        .bind(days)
        .fetch_all(self.pool)
        .await?;
        Ok((reasons, outcomes))
    }
}

/// Scores a customer from 0 to 100, with the reasons.
pub fn score_health(i: &HealthInput) -> (i16, &'static str, Vec<HealthFactor>) {
    let mut factors = Vec::new();
    let mut add = |factor: &str, points: i32| {
        factors.push(HealthFactor {
            factor: factor.to_owned(),
            points,
        });
    };
    match i.days_since_active {
        None => add("Never used the app", -40),
        Some(d) if d > 30 => add("Inactive for over 30 days", -40),
        Some(d) if d > 14 => add("Inactive for over 14 days", -25),
        Some(d) if d > 7 => add("Inactive for over 7 days", -10),
        _ => {}
    }
    if i.active_prev_14 >= 4 && i.active_last_14 * 2 < i.active_prev_14 {
        add("Uses the app half as often as before", -15);
    }
    if i.compiles_14 >= 5 && i.failed_compiles_14 * 2 > i.compiles_14 {
        add("Most compiles fail", -15);
    }
    if i.payment_failing {
        add("A payment is failing", -30);
    }
    if i.canceling {
        add("Plan ends at the end of the period", -25);
    }
    if i.tickets_waiting > 0 {
        add("Waiting on support for over 2 days", -10);
    }
    match i.last_nps {
        Some(s) if s <= 6 => add("Gave a low NPS score", -15),
        Some(s) if s >= 9 => add("Gave a high NPS score", 5),
        _ => {}
    }
    let total: i32 = 100 + factors.iter().map(|f| f.points).sum::<i32>();
    let score = i16::try_from(total.clamp(0, 100)).unwrap_or(0);
    let level = if score >= 70 {
        "good"
    } else if score >= 40 {
        "watch"
    } else {
        "risk"
    };
    (score, level, factors)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input() -> HealthInput {
        HealthInput {
            user_id: Uuid::nil(),
            days_since_active: Some(1),
            active_last_14: 6,
            active_prev_14: 6,
            compiles_14: 10,
            failed_compiles_14: 1,
            payment_failing: false,
            canceling: false,
            tickets_waiting: 0,
            last_nps: None,
        }
    }

    #[test]
    fn active_customers_are_healthy() {
        let (score, level, factors) = score_health(&input());
        assert_eq!((score, level), (100, "good"));
        assert!(factors.is_empty());
    }

    #[test]
    fn warning_signs_add_up() {
        let mut i = input();
        i.days_since_active = Some(20);
        i.payment_failing = true;
        i.last_nps = Some(3);
        let (score, level, factors) = score_health(&i);
        assert_eq!(score, 100 - 25 - 30 - 15);
        assert_eq!(level, "risk");
        assert_eq!(factors.len(), 3);
    }

    #[test]
    fn scores_stay_in_range() {
        let mut i = input();
        i.days_since_active = None;
        i.payment_failing = true;
        i.canceling = true;
        i.tickets_waiting = 2;
        i.last_nps = Some(0);
        i.compiles_14 = 10;
        i.failed_compiles_14 = 9;
        assert_eq!(score_health(&i).0, 0);
        i = input();
        i.last_nps = Some(10);
        assert_eq!(score_health(&i).0, 100);
    }

    #[test]
    fn filters_round_trip_without_empty_fields() {
        let f = SegmentFilter {
            plans: vec!["pro".into()],
            inactive_for_days: Some(30),
            ..SegmentFilter::default()
        };
        let json = serde_json::to_value(&f).unwrap_or_default();
        assert_eq!(
            json,
            serde_json::json!({ "plans": ["pro"], "inactive_for_days": 30 })
        );
        let back: SegmentFilter = serde_json::from_value(json).unwrap_or_default();
        assert_eq!(back, f);
    }
}
