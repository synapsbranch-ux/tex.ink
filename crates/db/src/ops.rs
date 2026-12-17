//! Back office phase 4: feature flags, installation settings, abuse
//! signals, privacy (GDPR) requests, the public status page, product
//! analytics and the background job queue.
//!
//! Like `crm`, this module uses checked runtime queries.

use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgPool};
use texink_contracts::new_id;
use time::{Date, OffsetDateTime};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::DbResult;
use crate::admin::Page;

/// Throwaway-address services. Sign-ups from them are listed on the abuse
/// page and, when blocking is on, refused.
pub const DISPOSABLE_DOMAINS: &[&str] = &[
    "10minutemail.com",
    "20minutemail.com",
    "33mail.com",
    "byom.de",
    "discard.email",
    "dispostable.com",
    "dropmail.me",
    "emailondeck.com",
    "fakeinbox.com",
    "fakemail.net",
    "getairmail.com",
    "getnada.com",
    "guerrillamail.com",
    "guerrillamail.net",
    "guerrillamail.org",
    "guerrillamailblock.com",
    "harakirimail.com",
    "inboxbear.com",
    "inboxkitten.com",
    "incognitomail.org",
    "jetable.org",
    "mail-temp.com",
    "mailcatch.com",
    "maildrop.cc",
    "mailinator.com",
    "mailinator.net",
    "mailnesia.com",
    "mailpoof.com",
    "mailsac.com",
    "mintemail.com",
    "moakt.com",
    "mohmal.com",
    "mytemp.email",
    "nada.email",
    "sharklasers.com",
    "spam4.me",
    "spambox.us",
    "spamgourmet.com",
    "temp-mail.io",
    "temp-mail.org",
    "tempail.com",
    "tempinbox.com",
    "tempmail.dev",
    "tempmail.net",
    "tempmailo.com",
    "tempr.email",
    "throwawaymail.com",
    "trashmail.com",
    "trashmail.de",
    "trashmail.net",
    "yopmail.com",
    "yopmail.fr",
    "yopmail.net",
];

/// Big email providers, left out of the "many sign-ups from one domain" list.
pub const COMMON_DOMAINS: &[&str] = &[
    "gmail.com",
    "googlemail.com",
    "outlook.com",
    "hotmail.com",
    "live.com",
    "yahoo.com",
    "icloud.com",
    "me.com",
    "proton.me",
    "protonmail.com",
    "gmx.com",
    "gmx.de",
    "orange.fr",
    "free.fr",
    "example.com",
];

/// The domain part of an address, lowercased.
pub fn email_domain(email: &str) -> String {
    email
        .rsplit_once('@')
        .map(|(_, d)| d.trim().to_ascii_lowercase())
        .unwrap_or_default()
}

/// Whether `domain` (or a parent of it) is a throwaway-address service.
pub fn is_disposable(domain: &str) -> bool {
    let domain = domain.to_ascii_lowercase();
    DISPOSABLE_DOMAINS
        .iter()
        .any(|d| domain == *d || domain.ends_with(&format!(".{d}")))
}

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_owned()).collect()
}

// ---- Types ---------------------------------------------------------------------

/// A feature that can be turned on for some accounts.
#[derive(Debug, Clone, Serialize, ToSchema, FromRow)]
pub struct FeatureFlag {
    pub key: String,
    pub description: String,
    /// On for everyone.
    pub everyone: bool,
    /// On for this share of accounts (0 to 100).
    pub percent: i16,
    /// On for accounts on these plans.
    pub plans: Vec<String>,
    /// Accounts forced on.
    pub forced_on: i64,
    /// Accounts forced off.
    pub forced_off: i64,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: OffsetDateTime,
}

/// The rules of a flag.
#[derive(Debug, Clone, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct FlagRules {
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub everyone: bool,
    #[serde(default)]
    pub percent: i16,
    #[serde(default)]
    pub plans: Vec<String>,
}

/// An account with a flag forced on or off.
#[derive(Debug, Clone, Serialize, ToSchema, FromRow)]
pub struct FlagOverride {
    pub user_id: Uuid,
    pub email: String,
    pub display_name: String,
    pub enabled: bool,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
}

/// A recent sign-up that looks like abuse.
#[derive(Debug, Clone, Serialize, ToSchema, FromRow)]
pub struct SuspectSignup {
    pub user_id: Uuid,
    pub email: String,
    pub display_name: String,
    /// `disposable` or `blocked`.
    pub reason: String,
    pub banned: bool,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
}

/// Sign-ups from one domain in a short time.
#[derive(Debug, Clone, Serialize, ToSchema, FromRow)]
pub struct DomainBurst {
    pub domain: String,
    pub signups: i64,
    pub blocked: bool,
}

/// An account using far more than others.
#[derive(Debug, Clone, Serialize, ToSchema, FromRow)]
pub struct HeavyUser {
    pub user_id: Uuid,
    pub email: String,
    pub display_name: String,
    pub banned: bool,
    /// Compiles, projects created or AI calls, by list.
    pub count: i64,
    /// Compile seconds or AI cost in micro-USD, by list.
    pub amount: i64,
}

/// A Stripe Radar early fraud warning.
#[derive(Debug, Clone, Serialize, ToSchema, FromRow)]
pub struct FraudWarning {
    pub id: String,
    pub charge_id: Option<String>,
    pub fraud_type: String,
    pub actionable: bool,
    pub amount: Option<i64>,
    pub currency: Option<String>,
    pub user_id: Option<Uuid>,
    pub email: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
}

/// A domain whose sign-ups are refused.
#[derive(Debug, Clone, Serialize, ToSchema, FromRow)]
pub struct BlockedDomain {
    pub domain: String,
    pub reason: String,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
}

/// A request for a copy of someone's data or to erase it.
#[derive(Debug, Clone, Serialize, ToSchema, FromRow)]
pub struct PrivacyRequest {
    pub id: Uuid,
    pub user_id: Option<Uuid>,
    pub email: String,
    /// `export` or `deletion`.
    pub kind: String,
    /// `open`, `processing`, `done`, `failed` or `canceled`.
    pub status: String,
    /// `user` (asked in the app) or `admin` (entered for them).
    pub source: String,
    pub note: String,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub due_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub completed_at: Option<OffsetDateTime>,
    pub size_bytes: Option<i64>,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub expires_at: Option<OffsetDateTime>,
    pub error: Option<String>,
    #[serde(skip)]
    pub blob_sha256: Option<String>,
}

/// An incident or maintenance on the status page.
#[derive(Debug, Clone, Serialize, ToSchema, FromRow)]
pub struct Incident {
    pub id: Uuid,
    pub title: String,
    /// `minor`, `major` or `maintenance`.
    pub impact: String,
    /// `investigating`, `identified`, `monitoring` or `resolved`.
    pub status: String,
    pub components: Vec<String>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub resolved_at: Option<OffsetDateTime>,
    #[sqlx(skip)]
    pub updates: Vec<IncidentUpdate>,
}

#[derive(Debug, Clone, Serialize, ToSchema, FromRow)]
pub struct IncidentUpdate {
    #[serde(skip)]
    pub incident_id: Uuid,
    pub status: String,
    pub message: String,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
}

/// A new incident.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewIncident {
    pub title: String,
    pub impact: String,
    pub status: String,
    #[serde(default)]
    pub components: Vec<String>,
    pub message: String,
}

/// One day of automatic checks of a component.
#[derive(Debug, Clone, Serialize, ToSchema, FromRow)]
pub struct CheckDay {
    pub component: String,
    #[schema(value_type = String, format = Date)]
    #[serde(with = "date_format")]
    pub day: Date,
    pub total: i32,
    pub ok: i32,
}

/// The latest automatic check of a component.
#[derive(Debug, Clone, Serialize, ToSchema, FromRow)]
pub struct LastCheck {
    pub component: String,
    pub last_ok: bool,
    /// Failed checks in a row (0 when the last one passed).
    pub failures_in_row: i32,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub last_at: OffsetDateTime,
}

mod date_format {
    use serde::Serializer;
    use time::Date;
    use time::macros::format_description;

    pub fn serialize<S: Serializer>(date: &Date, s: S) -> Result<S::Ok, S::Error> {
        let text = date
            .format(format_description!("[year]-[month]-[day]"))
            .map_err(serde::ser::Error::custom)?;
        s.serialize_str(&text)
    }
}

/// How far new accounts get.
#[derive(Debug, Clone, Serialize, ToSchema, FromRow)]
pub struct Funnel {
    pub signed_up: i64,
    pub created_project: i64,
    pub compiled: i64,
    pub shared: i64,
    pub subscribed: i64,
}

/// Active users on a day: that day, the 7 and the 30 days up to it.
#[derive(Debug, Clone, Serialize, ToSchema, FromRow)]
pub struct ActiveDay {
    #[schema(value_type = String, format = Date)]
    #[serde(with = "date_format")]
    pub day: Date,
    pub dau: i64,
    pub wau: i64,
    pub mau: i64,
}

/// People who signed up in a week and how many came back each week after.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SignupCohort {
    #[schema(value_type = String, format = Date)]
    #[serde(with = "date_format")]
    pub week: Date,
    pub size: i64,
    /// Active in week 1, 2, … after signing up (only weeks already over).
    pub returned: Vec<i64>,
}

/// How many active people used a feature.
#[derive(Debug, Clone, Serialize, ToSchema, FromRow)]
pub struct Adoption {
    pub feature: String,
    pub users: i64,
}

/// A compile problem and how often it happens.
#[derive(Debug, Clone, Serialize, ToSchema, FromRow)]
pub struct ProblemCount {
    pub message: String,
    pub compiles: i64,
    pub projects: i64,
}

/// Compiles over a window.
#[derive(Debug, Clone, Serialize, ToSchema, FromRow)]
pub struct CompileSummary {
    pub total: i64,
    pub succeeded: i64,
    pub failed: i64,
    pub timed_out: i64,
    pub p50_ms: Option<i64>,
    pub p95_ms: Option<i64>,
}

/// Jobs of one kind.
#[derive(Debug, Clone, Serialize, ToSchema, FromRow)]
pub struct JobKind {
    pub kind: String,
    pub queued: i64,
    pub running: i64,
    pub done_24h: i64,
    pub dead: i64,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub last_finished_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub next_run_at: Option<OffsetDateTime>,
}

/// A job that gave up.
#[derive(Debug, Clone, Serialize, ToSchema, FromRow)]
pub struct DeadJob {
    pub id: Uuid,
    pub kind: String,
    pub attempts: i32,
    pub last_error: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub finished_at: Option<OffsetDateTime>,
}

// ---- Queries -----------------------------------------------------------------------

pub struct Ops<'a> {
    pub(crate) pool: &'a PgPool,
}

const FLAG_COLUMNS: &str = "f.key, f.description, f.everyone, f.percent, f.plans,
    (SELECT count(*) FROM feature_flag_users o WHERE o.key = f.key AND o.enabled) AS forced_on,
    (SELECT count(*) FROM feature_flag_users o WHERE o.key = f.key AND NOT o.enabled) AS forced_off,
    f.created_at, f.updated_at";

const PRIVACY_COLUMNS: &str = "id, user_id, email, kind, status, source, note, created_at, due_at,
    completed_at, size_bytes, expires_at, error, blob_sha256";

impl Ops<'_> {
    // ---- Feature flags -------------------------------------------------------

    pub async fn flags(&self) -> DbResult<Vec<FeatureFlag>> {
        let sql = format!("SELECT {FLAG_COLUMNS} FROM feature_flags f ORDER BY f.key");
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .fetch_all(self.pool)
            .await?)
    }

    pub async fn flag(&self, key: &str) -> DbResult<Option<FeatureFlag>> {
        let sql = format!("SELECT {FLAG_COLUMNS} FROM feature_flags f WHERE f.key = $1");
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(key)
            .fetch_optional(self.pool)
            .await?)
    }

    /// Creates a flag; false when the key is taken.
    pub async fn create_flag(&self, key: &str, rules: &FlagRules) -> DbResult<bool> {
        let done = sqlx::query(
            "INSERT INTO feature_flags (key, description, everyone, percent, plans)
             VALUES ($1, $2, $3, $4, $5) ON CONFLICT (key) DO NOTHING",
        )
        .bind(key)
        .bind(&rules.description)
        .bind(rules.everyone)
        .bind(rules.percent)
        .bind(&rules.plans)
        .execute(self.pool)
        .await?;
        Ok(done.rows_affected() == 1)
    }

    pub async fn update_flag(&self, key: &str, rules: &FlagRules) -> DbResult<bool> {
        let done = sqlx::query(
            "UPDATE feature_flags SET description = $2, everyone = $3, percent = $4, plans = $5,
                    updated_at = now() WHERE key = $1",
        )
        .bind(key)
        .bind(&rules.description)
        .bind(rules.everyone)
        .bind(rules.percent)
        .bind(&rules.plans)
        .execute(self.pool)
        .await?;
        Ok(done.rows_affected() == 1)
    }

    pub async fn delete_flag(&self, key: &str) -> DbResult<bool> {
        let done = sqlx::query("DELETE FROM feature_flags WHERE key = $1")
            .bind(key)
            .execute(self.pool)
            .await?;
        Ok(done.rows_affected() == 1)
    }

    pub async fn flag_overrides(&self, key: &str) -> DbResult<Vec<FlagOverride>> {
        Ok(sqlx::query_as(
            "SELECT o.user_id, u.email, u.display_name, o.enabled, o.created_at
               FROM feature_flag_users o JOIN users u ON u.id = o.user_id
              WHERE o.key = $1 ORDER BY o.created_at DESC",
        )
        .bind(key)
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn set_flag_override(&self, key: &str, user: Uuid, enabled: bool) -> DbResult<()> {
        sqlx::query(
            "INSERT INTO feature_flag_users (key, user_id, enabled) VALUES ($1, $2, $3)
             ON CONFLICT (key, user_id) DO UPDATE SET enabled = EXCLUDED.enabled, created_at = now()",
        )
        .bind(key)
        .bind(user)
        .bind(enabled)
        .execute(self.pool)
        .await?;
        sqlx::query("UPDATE feature_flags SET updated_at = now() WHERE key = $1")
            .bind(key)
            .execute(self.pool)
            .await?;
        Ok(())
    }

    pub async fn remove_flag_override(&self, key: &str, user: Uuid) -> DbResult<bool> {
        let done = sqlx::query("DELETE FROM feature_flag_users WHERE key = $1 AND user_id = $2")
            .bind(key)
            .bind(user)
            .execute(self.pool)
            .await?;
        Ok(done.rows_affected() == 1)
    }

    /// The flags on for a user on `plan`: a per-account exception wins,
    /// then everyone, the plan, and the rollout share.
    pub async fn flags_for(&self, user: Uuid, plan: &str) -> DbResult<Vec<String>> {
        let rows: Vec<(String,)> = sqlx::query_as(
            "SELECT f.key FROM feature_flags f
               LEFT JOIN feature_flag_users o ON o.key = f.key AND o.user_id = $1
              WHERE COALESCE(o.enabled,
                    f.everyone OR $2 = ANY(f.plans)
                    OR (f.percent > 0 AND mod(abs(hashtext(f.key || ':' || $1::text)), 100) < f.percent))
              ORDER BY f.key",
        )
        .bind(user)
        .bind(plan)
        .fetch_all(self.pool)
        .await?;
        Ok(rows.into_iter().map(|(k,)| k).collect())
    }

    // ---- Settings ------------------------------------------------------------

    pub async fn setting(&self, key: &str) -> DbResult<Option<serde_json::Value>> {
        let row: Option<(serde_json::Value,)> =
            sqlx::query_as("SELECT value FROM app_settings WHERE key = $1")
                .bind(key)
                .fetch_optional(self.pool)
                .await?;
        Ok(row.map(|(v,)| v))
    }

    pub async fn set_setting(
        &self,
        key: &str,
        value: &serde_json::Value,
        by: Option<Uuid>,
    ) -> DbResult<()> {
        sqlx::query(
            "INSERT INTO app_settings (key, value, updated_by) VALUES ($1, $2, $3)
             ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value,
                 updated_by = EXCLUDED.updated_by, updated_at = now()",
        )
        .bind(key)
        .bind(value)
        .bind(by)
        .execute(self.pool)
        .await?;
        Ok(())
    }

    // ---- Abuse ---------------------------------------------------------------

    /// Sign-ups of the last `days` days from throwaway or blocked domains.
    pub async fn suspect_signups(&self, days: i32) -> DbResult<Vec<SuspectSignup>> {
        Ok(sqlx::query_as(
            "SELECT u.id AS user_id, u.email, u.display_name,
                    CASE WHEN b.domain IS NOT NULL THEN 'blocked' ELSE 'disposable' END AS reason,
                    u.banned_at IS NOT NULL AS banned, u.created_at
               FROM users u
               LEFT JOIN blocked_email_domains b ON b.domain = lower(split_part(u.email, '@', 2))
              WHERE u.deleted_at IS NULL AND u.created_at > now() - make_interval(days => $1)
                AND (b.domain IS NOT NULL OR lower(split_part(u.email, '@', 2)) = ANY($2))
              ORDER BY u.created_at DESC LIMIT 100",
        )
        .bind(days)
        .bind(strings(DISPOSABLE_DOMAINS))
        .fetch_all(self.pool)
        .await?)
    }

    /// Domains with at least `min` sign-ups in the last `hours` hours,
    /// leaving out the big email providers.
    pub async fn signup_bursts(&self, hours: i32, min: i64) -> DbResult<Vec<DomainBurst>> {
        Ok(sqlx::query_as(
            "SELECT d.domain, d.signups, EXISTS (SELECT 1 FROM blocked_email_domains b
                                                  WHERE b.domain = d.domain) AS blocked
               FROM (SELECT lower(split_part(email, '@', 2)) AS domain, count(*) AS signups
                       FROM users
                      WHERE deleted_at IS NULL AND created_at > now() - make_interval(hours => $1)
                      GROUP BY 1) d
              WHERE d.signups >= $2 AND d.domain <> '' AND NOT d.domain = ANY($3)
              ORDER BY d.signups DESC LIMIT 20",
        )
        .bind(hours)
        .bind(min)
        .bind(strings(COMMON_DOMAINS))
        .fetch_all(self.pool)
        .await?)
    }

    /// Accounts that compiled the most in the last `hours` hours.
    pub async fn heavy_compilers(&self, hours: i32) -> DbResult<Vec<HeavyUser>> {
        Ok(sqlx::query_as(
            "SELECT u.id AS user_id, u.email, u.display_name, u.banned_at IS NOT NULL AS banned,
                    count(*) AS count, (COALESCE(sum(c.duration_ms), 0) / 1000)::bigint AS amount
               FROM compiles c JOIN users u ON u.id = c.requested_by
              WHERE c.queued_at > now() - make_interval(hours => $1) AND NOT c.trial
              GROUP BY u.id ORDER BY amount DESC, count DESC LIMIT 10",
        )
        .bind(hours)
        .fetch_all(self.pool)
        .await?)
    }

    /// Accounts that spent the most on AI in the last `hours` hours.
    pub async fn heavy_ai(&self, hours: i32) -> DbResult<Vec<HeavyUser>> {
        Ok(sqlx::query_as(
            "SELECT u.id AS user_id, u.email, u.display_name, u.banned_at IS NOT NULL AS banned,
                    count(*) AS count, COALESCE(sum(a.cost_micro_usd), 0)::bigint AS amount
               FROM ai_usage a JOIN users u ON u.id = a.user_id
              WHERE a.created_at > now() - make_interval(hours => $1)
              GROUP BY u.id ORDER BY amount DESC LIMIT 10",
        )
        .bind(hours)
        .fetch_all(self.pool)
        .await?)
    }

    /// Accounts that created at least `min` projects in the last `hours` hours.
    pub async fn project_bursts(&self, hours: i32, min: i64) -> DbResult<Vec<HeavyUser>> {
        Ok(sqlx::query_as(
            "SELECT u.id AS user_id, u.email, u.display_name, u.banned_at IS NOT NULL AS banned,
                    count(*) AS count, 0::bigint AS amount
               FROM projects p JOIN users u ON u.id = p.owner_id
              WHERE p.created_at > now() - make_interval(hours => $1)
              GROUP BY u.id HAVING count(*) >= $2 ORDER BY count DESC LIMIT 10",
        )
        .bind(hours)
        .bind(min)
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn fraud_warnings(&self, limit: i64) -> DbResult<Vec<FraudWarning>> {
        Ok(sqlx::query_as(
            "SELECT f.id, f.charge_id, f.fraud_type, f.actionable,
                    COALESCE(f.amount, ch.amount) AS amount,
                    COALESCE(f.currency, ch.currency) AS currency,
                    w.owner_id AS user_id, u.email, f.created_at
               FROM stripe_fraud_warnings f
               LEFT JOIN stripe_charges ch ON ch.id = f.charge_id
               LEFT JOIN stripe_customers c ON c.id = COALESCE(f.customer_id, ch.customer_id)
               LEFT JOIN workspaces w ON w.id = c.workspace_id
               LEFT JOIN users u ON u.id = w.owner_id
              ORDER BY f.created_at DESC LIMIT $1",
        )
        .bind(limit)
        .fetch_all(self.pool)
        .await?)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn save_fraud_warning(
        &self,
        id: &str,
        charge_id: Option<&str>,
        fraud_type: &str,
        actionable: bool,
        customer_id: Option<&str>,
        amount: Option<i64>,
        currency: Option<&str>,
        created_at: OffsetDateTime,
    ) -> DbResult<()> {
        sqlx::query(
            "INSERT INTO stripe_fraud_warnings
                 (id, charge_id, fraud_type, actionable, customer_id, amount, currency, created_at)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
             ON CONFLICT (id) DO UPDATE SET actionable = EXCLUDED.actionable,
                 customer_id = COALESCE(EXCLUDED.customer_id, stripe_fraud_warnings.customer_id),
                 amount = COALESCE(EXCLUDED.amount, stripe_fraud_warnings.amount),
                 currency = COALESCE(EXCLUDED.currency, stripe_fraud_warnings.currency)",
        )
        .bind(id)
        .bind(charge_id)
        .bind(fraud_type)
        .bind(actionable)
        .bind(customer_id)
        .bind(amount)
        .bind(currency)
        .bind(created_at)
        .execute(self.pool)
        .await?;
        Ok(())
    }

    pub async fn blocked_domains(&self) -> DbResult<Vec<BlockedDomain>> {
        Ok(sqlx::query_as(
            "SELECT domain, reason, created_at FROM blocked_email_domains ORDER BY domain",
        )
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn block_domain(&self, domain: &str, reason: &str, by: Uuid) -> DbResult<()> {
        sqlx::query(
            "INSERT INTO blocked_email_domains (domain, reason, created_by) VALUES ($1, $2, $3)
             ON CONFLICT (domain) DO UPDATE SET reason = EXCLUDED.reason",
        )
        .bind(domain)
        .bind(reason)
        .bind(by)
        .execute(self.pool)
        .await?;
        Ok(())
    }

    pub async fn unblock_domain(&self, domain: &str) -> DbResult<bool> {
        let done = sqlx::query("DELETE FROM blocked_email_domains WHERE domain = $1")
            .bind(domain)
            .execute(self.pool)
            .await?;
        Ok(done.rows_affected() == 1)
    }

    pub async fn is_blocked_domain(&self, domain: &str) -> DbResult<bool> {
        let row: Option<(i32,)> =
            sqlx::query_as("SELECT 1 FROM blocked_email_domains WHERE domain = $1")
                .bind(domain)
                .fetch_optional(self.pool)
                .await?;
        Ok(row.is_some())
    }

    // ---- Privacy requests ----------------------------------------------------

    pub async fn create_privacy_request(
        &self,
        user: Option<Uuid>,
        email: &str,
        kind: &str,
        source: &str,
        note: &str,
        by: Option<Uuid>,
    ) -> DbResult<PrivacyRequest> {
        let sql = format!(
            "INSERT INTO privacy_requests (id, user_id, email, kind, source, note, created_by)
             VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING {PRIVACY_COLUMNS}"
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(new_id())
            .bind(user)
            .bind(email)
            .bind(kind)
            .bind(source)
            .bind(note)
            .bind(by)
            .fetch_one(self.pool)
            .await?)
    }

    /// Records an account deleted by its owner, as a finished request.
    pub async fn record_self_deletion(&self, email: &str) -> DbResult<()> {
        sqlx::query(
            "INSERT INTO privacy_requests (id, email, kind, status, source, completed_at)
             VALUES ($1, $2, 'deletion', 'done', 'user', now())",
        )
        .bind(new_id())
        .bind(email)
        .execute(self.pool)
        .await?;
        Ok(())
    }

    pub async fn privacy_requests(
        &self,
        open_only: bool,
        offset: i64,
        limit: i64,
    ) -> DbResult<Page<PrivacyRequest>> {
        let filter = if open_only {
            "WHERE status IN ('open', 'processing', 'failed')"
        } else {
            ""
        };
        let total: (i64,) = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT count(*) FROM privacy_requests {filter}"
        )))
        .fetch_one(self.pool)
        .await?;
        let items = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "SELECT {PRIVACY_COLUMNS} FROM privacy_requests {filter}
              ORDER BY (status IN ('open', 'processing', 'failed')) DESC, due_at, created_at DESC
              OFFSET $1 LIMIT $2"
        )))
        .bind(offset)
        .bind(limit)
        .fetch_all(self.pool)
        .await?;
        Ok(Page {
            total: total.0,
            items,
        })
    }

    pub async fn privacy_request(&self, id: Uuid) -> DbResult<Option<PrivacyRequest>> {
        let sql = format!("SELECT {PRIVACY_COLUMNS} FROM privacy_requests WHERE id = $1");
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(id)
            .fetch_optional(self.pool)
            .await?)
    }

    pub async fn user_privacy_requests(&self, user: Uuid) -> DbResult<Vec<PrivacyRequest>> {
        let sql = format!(
            "SELECT {PRIVACY_COLUMNS} FROM privacy_requests WHERE user_id = $1
              ORDER BY created_at DESC LIMIT 20"
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .bind(user)
            .fetch_all(self.pool)
            .await?)
    }

    /// Counts of requests still to answer, and of those past their deadline.
    pub async fn privacy_counts(&self) -> DbResult<(i64, i64)> {
        Ok(sqlx::query_as(
            "SELECT count(*), count(*) FILTER (WHERE due_at < now())
               FROM privacy_requests WHERE status IN ('open', 'processing', 'failed')",
        )
        .fetch_one(self.pool)
        .await?)
    }

    /// Takes the next export to build, marking it processing.
    pub async fn claim_export(&self) -> DbResult<Option<PrivacyRequest>> {
        let sql = format!(
            "UPDATE privacy_requests SET status = 'processing', error = NULL
              WHERE id = (SELECT id FROM privacy_requests
                           WHERE kind = 'export' AND status = 'open' AND user_id IS NOT NULL
                           ORDER BY created_at LIMIT 1 FOR UPDATE SKIP LOCKED)
              RETURNING {PRIVACY_COLUMNS}"
        );
        Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
            .fetch_optional(self.pool)
            .await?)
    }

    pub async fn finish_export(&self, id: Uuid, sha: &str, size: i64, days: i32) -> DbResult<()> {
        sqlx::query(
            "UPDATE privacy_requests SET status = 'done', completed_at = now(), blob_sha256 = $2,
                    size_bytes = $3, expires_at = now() + make_interval(days => $4)
              WHERE id = $1",
        )
        .bind(id)
        .bind(sha)
        .bind(size)
        .bind(days)
        .execute(self.pool)
        .await?;
        Ok(())
    }

    pub async fn set_privacy_status(
        &self,
        id: Uuid,
        status: &str,
        error: Option<&str>,
    ) -> DbResult<bool> {
        let done = sqlx::query(
            "UPDATE privacy_requests SET status = $2, error = $3,
                    completed_at = CASE WHEN $2 IN ('done', 'canceled') THEN now() ELSE completed_at END
              WHERE id = $1",
        )
        .bind(id)
        .bind(status)
        .bind(error)
        .execute(self.pool)
        .await?;
        Ok(done.rows_affected() == 1)
    }

    /// Export archives past their date, to delete from storage.
    pub async fn expired_exports(&self) -> DbResult<Vec<(Uuid, String)>> {
        Ok(sqlx::query_as(
            "SELECT id, blob_sha256 FROM privacy_requests
              WHERE blob_sha256 IS NOT NULL AND expires_at < now()",
        )
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn forget_export(&self, id: Uuid) -> DbResult<()> {
        sqlx::query("UPDATE privacy_requests SET blob_sha256 = NULL WHERE id = $1")
            .bind(id)
            .execute(self.pool)
            .await?;
        Ok(())
    }

    /// Everything stored about a person that is theirs to receive, as JSON
    /// documents by name (projects' files are added separately).
    pub async fn personal_data(&self, user: Uuid) -> DbResult<Vec<(String, serde_json::Value)>> {
        let queries: [(&str, &str); 14] = [
            (
                "account",
                "SELECT to_jsonb(x) FROM (SELECT id, email, email_verified, display_name, avatar_url,
                        created_at, last_seen_at FROM users WHERE id = $1) x",
            ),
            (
                "preferences",
                "SELECT to_jsonb(p) - 'user_id' FROM user_preferences p WHERE user_id = $1",
            ),
            (
                "email_preferences",
                "SELECT to_jsonb(p) - 'user_id' - 'unsubscribe_token' FROM email_preferences p
                  WHERE user_id = $1",
            ),
            (
                "projects",
                "SELECT COALESCE(jsonb_agg(jsonb_build_object('id', p.id, 'name', p.name,
                        'role', m.role, 'created_at', p.created_at)), '[]')
                   FROM project_members m JOIN projects p ON p.id = m.project_id WHERE m.user_id = $1",
            ),
            (
                "subscriptions",
                "SELECT COALESCE(jsonb_agg(jsonb_build_object('plan', s.plan, 'status', s.status,
                        'period', s.period, 'seats', s.seats, 'created_at', s.created_at,
                        'current_period_end', s.current_period_end)), '[]')
                   FROM subscriptions s JOIN workspaces w ON w.id = s.workspace_id
                  WHERE w.owner_id = $1",
            ),
            (
                "invoices",
                "SELECT COALESCE(jsonb_agg(jsonb_build_object('number', i.number, 'status', i.status,
                        'amount_due', i.amount_due, 'amount_paid', i.amount_paid,
                        'currency', i.currency, 'created_at', i.created_at)), '[]')
                   FROM stripe_invoices i JOIN stripe_customers c ON c.id = i.customer_id
                   JOIN workspaces w ON w.id = c.workspace_id WHERE w.owner_id = $1",
            ),
            (
                "comments",
                "SELECT COALESCE(jsonb_agg(jsonb_build_object('body', body, 'created_at', created_at)
                        ORDER BY created_at), '[]') FROM comments WHERE author_id = $1",
            ),
            (
                "chat_messages",
                "SELECT COALESCE(jsonb_agg(jsonb_build_object('project_id', project_id, 'body', body,
                        'created_at', created_at) ORDER BY created_at), '[]')
                   FROM chat_messages WHERE author_id = $1",
            ),
            (
                "assistant_conversations",
                "SELECT COALESCE(jsonb_agg(jsonb_build_object('title', c.title,
                        'created_at', c.created_at,
                        'messages', (SELECT COALESCE(jsonb_agg(to_jsonb(m) - 'conversation_id'
                                     ORDER BY m.created_at), '[]')
                                       FROM ai_messages m WHERE m.conversation_id = c.id))), '[]')
                   FROM ai_conversations c WHERE c.user_id = $1",
            ),
            (
                "support",
                "SELECT COALESCE(jsonb_agg(jsonb_build_object('number', t.number,
                        'subject', t.subject, 'created_at', t.created_at,
                        'messages', (SELECT COALESCE(jsonb_agg(jsonb_build_object('from', m.kind,
                                      'body', m.body, 'created_at', m.created_at)
                                      ORDER BY m.created_at), '[]')
                                       FROM support_messages m
                                      WHERE m.ticket_id = t.id AND m.kind <> 'internal'))), '[]')
                   FROM support_tickets t WHERE t.user_id = $1",
            ),
            (
                "nps_answers",
                "SELECT COALESCE(jsonb_agg(jsonb_build_object('score', score, 'comment', comment,
                        'created_at', created_at)), '[]') FROM nps_responses WHERE user_id = $1",
            ),
            (
                "cancellations",
                "SELECT COALESCE(jsonb_agg(jsonb_build_object('reason', reason, 'detail', detail,
                        'outcome', outcome, 'created_at', created_at)), '[]')
                   FROM cancel_feedback WHERE user_id = $1",
            ),
            (
                "print_orders",
                "SELECT COALESCE(jsonb_agg(to_jsonb(o) - 'user_id'), '[]') FROM print_orders o
                  WHERE user_id = $1",
            ),
            (
                "active_days",
                "SELECT COALESCE(jsonb_agg(day ORDER BY day), '[]') FROM user_activity_days
                  WHERE user_id = $1",
            ),
        ];
        let mut out = Vec::with_capacity(queries.len());
        for (name, sql) in queries {
            let row: Option<(Option<serde_json::Value>,)> = sqlx::query_as(sql)
                .bind(user)
                .fetch_optional(self.pool)
                .await?;
            let value = row.and_then(|(v,)| v).unwrap_or(serde_json::Value::Null);
            out.push((name.to_owned(), value));
        }
        Ok(out)
    }

    // ---- Status page -----------------------------------------------------------

    pub async fn record_check(&self, component: &str, ok: bool) -> DbResult<()> {
        sqlx::query(
            "INSERT INTO status_checks (component, day, total, ok, last_ok, last_at, failures_in_row)
             VALUES ($1, (now() AT TIME ZONE 'UTC')::date, 1, $2::int, $3, now(),
                     CASE WHEN $3 THEN 0 ELSE COALESCE((SELECT failures_in_row FROM status_checks
                          WHERE component = $1 ORDER BY day DESC LIMIT 1), 0) + 1 END)
             ON CONFLICT (component, day) DO UPDATE
               SET total = status_checks.total + 1, ok = status_checks.ok + EXCLUDED.ok,
                   last_ok = EXCLUDED.last_ok, last_at = now(),
                   failures_in_row = CASE WHEN EXCLUDED.last_ok THEN 0
                                          ELSE status_checks.failures_in_row + 1 END",
        )
        .bind(component)
        .bind(i32::from(ok))
        .bind(ok)
        .execute(self.pool)
        .await?;
        Ok(())
    }

    pub async fn check_days(&self, days: i32) -> DbResult<Vec<CheckDay>> {
        Ok(sqlx::query_as(
            "SELECT component, day, total, ok FROM status_checks
              WHERE day > (now() AT TIME ZONE 'UTC')::date - $1 ORDER BY component, day",
        )
        .bind(days)
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn last_checks(&self) -> DbResult<Vec<LastCheck>> {
        Ok(sqlx::query_as(
            "SELECT DISTINCT ON (component) component, last_ok, last_at, failures_in_row
               FROM status_checks
              ORDER BY component, day DESC",
        )
        .fetch_all(self.pool)
        .await?)
    }

    /// Incidents still open, and those resolved in the last `days` days,
    /// newest first, with their updates.
    pub async fn incidents(&self, days: i32) -> DbResult<Vec<Incident>> {
        let mut incidents: Vec<Incident> = sqlx::query_as(
            "SELECT id, title, impact, status, components, created_at, resolved_at
               FROM status_incidents
              WHERE resolved_at IS NULL OR resolved_at > now() - make_interval(days => $1)
              ORDER BY (resolved_at IS NULL) DESC, created_at DESC LIMIT 50",
        )
        .bind(days)
        .fetch_all(self.pool)
        .await?;
        let ids: Vec<Uuid> = incidents.iter().map(|i| i.id).collect();
        let updates: Vec<IncidentUpdate> = sqlx::query_as(
            "SELECT incident_id, status, message, created_at FROM status_updates
              WHERE incident_id = ANY($1) ORDER BY created_at DESC",
        )
        .bind(&ids)
        .fetch_all(self.pool)
        .await?;
        for incident in &mut incidents {
            incident.updates = updates
                .iter()
                .filter(|u| u.incident_id == incident.id)
                .cloned()
                .collect();
        }
        Ok(incidents)
    }

    pub async fn create_incident(&self, input: &NewIncident, by: Uuid) -> DbResult<Uuid> {
        let id = new_id();
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "INSERT INTO status_incidents (id, title, impact, status, components, created_by,
                                           resolved_at)
             VALUES ($1, $2, $3, $4, $5, $6, CASE WHEN $4 = 'resolved' THEN now() END)",
        )
        .bind(id)
        .bind(&input.title)
        .bind(&input.impact)
        .bind(&input.status)
        .bind(&input.components)
        .bind(by)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO status_updates (id, incident_id, status, message) VALUES ($1, $2, $3, $4)",
        )
        .bind(new_id())
        .bind(id)
        .bind(&input.status)
        .bind(&input.message)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(id)
    }

    /// Posts an update; `resolved` closes the incident.
    pub async fn update_incident(&self, id: Uuid, status: &str, message: &str) -> DbResult<bool> {
        let mut tx = self.pool.begin().await?;
        let done = sqlx::query(
            "UPDATE status_incidents SET status = $2,
                    resolved_at = CASE WHEN $2 = 'resolved' THEN COALESCE(resolved_at, now()) END
              WHERE id = $1",
        )
        .bind(id)
        .bind(status)
        .execute(&mut *tx)
        .await?;
        if done.rows_affected() == 0 {
            return Ok(false);
        }
        sqlx::query(
            "INSERT INTO status_updates (id, incident_id, status, message) VALUES ($1, $2, $3, $4)",
        )
        .bind(new_id())
        .bind(id)
        .bind(status)
        .bind(message)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(true)
    }

    pub async fn delete_incident(&self, id: Uuid) -> DbResult<bool> {
        let done = sqlx::query("DELETE FROM status_incidents WHERE id = $1")
            .bind(id)
            .execute(self.pool)
            .await?;
        Ok(done.rows_affected() == 1)
    }

    /// Compile queue health for the status check: connected workers, and
    /// the oldest compile waiting, in seconds.
    pub async fn compile_health(&self) -> DbResult<(i64, Option<i64>)> {
        Ok(sqlx::query_as(
            "SELECT (SELECT count(*) FROM compile_workers
                      WHERE last_seen_at > now() - interval '2 minutes'),
                    (SELECT extract(epoch FROM now() - min(queued_at))::bigint
                       FROM compiles WHERE state = 'queued')",
        )
        .fetch_one(self.pool)
        .await?)
    }

    // ---- Product analytics ----------------------------------------------------

    /// How far the people who signed up in the last `days` days got.
    pub async fn funnel(&self, days: i32) -> DbResult<Funnel> {
        Ok(sqlx::query_as(
            "WITH cohort AS (
                 SELECT id FROM users
                  WHERE deleted_at IS NULL AND created_at > now() - make_interval(days => $1))
             SELECT count(*) AS signed_up,
                    count(*) FILTER (WHERE EXISTS (SELECT 1 FROM projects p WHERE p.owner_id = c.id))
                        AS created_project,
                    count(*) FILTER (WHERE EXISTS (SELECT 1 FROM compiles x
                        WHERE x.requested_by = c.id AND x.state = 'succeeded')) AS compiled,
                    count(*) FILTER (WHERE EXISTS (SELECT 1 FROM project_invitations i
                                                    WHERE i.invited_by = c.id)
                        OR EXISTS (SELECT 1 FROM project_share_links l WHERE l.created_by = c.id)
                        OR EXISTS (SELECT 1 FROM project_members m JOIN projects p ON p.id = m.project_id
                                    WHERE p.owner_id = c.id AND m.user_id <> c.id)) AS shared,
                    count(*) FILTER (WHERE EXISTS (SELECT 1 FROM subscriptions s
                        JOIN workspaces w ON w.id = s.workspace_id WHERE w.owner_id = c.id)
                        OR EXISTS (SELECT 1 FROM lifetime_licenses l
                        JOIN workspaces w ON w.id = l.workspace_id WHERE w.owner_id = c.id)) AS subscribed
               FROM cohort c",
        )
        .bind(days)
        .fetch_one(self.pool)
        .await?)
    }

    /// Daily, weekly and monthly active users for each of the last `days` days.
    pub async fn active_days(&self, days: i32) -> DbResult<Vec<ActiveDay>> {
        Ok(sqlx::query_as(
            "SELECT d::date AS day,
                    (SELECT count(*) FROM (SELECT x.user_id, x.day FROM user_activity_days x JOIN users ux ON ux.id = x.user_id AND ux.deleted_at IS NULL) a WHERE a.day = d::date) AS dau,
                    (SELECT count(DISTINCT user_id) FROM (SELECT x.user_id, x.day FROM user_activity_days x JOIN users ux ON ux.id = x.user_id AND ux.deleted_at IS NULL) a
                      WHERE a.day > d::date - 7 AND a.day <= d::date) AS wau,
                    (SELECT count(DISTINCT user_id) FROM (SELECT x.user_id, x.day FROM user_activity_days x JOIN users ux ON ux.id = x.user_id AND ux.deleted_at IS NULL) a
                      WHERE a.day > d::date - 30 AND a.day <= d::date) AS mau
               FROM generate_series((now() AT TIME ZONE 'UTC')::date - ($1 - 1),
                                    (now() AT TIME ZONE 'UTC')::date, interval '1 day') d
              ORDER BY d",
        )
        .bind(days)
        .fetch_all(self.pool)
        .await?)
    }

    /// Weekly sign-up cohorts of the last `weeks` weeks, with how many were
    /// active again in each later week.
    pub async fn cohorts(&self, weeks: i32) -> DbResult<Vec<SignupCohort>> {
        #[derive(FromRow)]
        struct Row {
            week: Date,
            offset_week: i32,
            users: i64,
        }
        let sizes: Vec<(Date, i64)> = sqlx::query_as(
            "SELECT date_trunc('week', created_at)::date AS week, count(*)
               FROM users
              WHERE deleted_at IS NULL
                AND created_at >= date_trunc('week', now()) - make_interval(weeks => $1 - 1)
              GROUP BY 1 ORDER BY 1",
        )
        .bind(weeks)
        .fetch_all(self.pool)
        .await?;
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT date_trunc('week', u.created_at)::date AS week,
                    ((date_trunc('week', a.day::timestamp)::date
                      - date_trunc('week', u.created_at)::date) / 7)::int AS offset_week,
                    count(DISTINCT u.id) AS users
               FROM users u JOIN user_activity_days a ON a.user_id = u.id
              WHERE u.deleted_at IS NULL
                AND u.created_at >= date_trunc('week', now()) - make_interval(weeks => $1 - 1)
                AND date_trunc('week', a.day::timestamp) > date_trunc('week', u.created_at)
                AND date_trunc('week', a.day::timestamp) < date_trunc('week', now())
              GROUP BY 1, 2",
        )
        .bind(weeks)
        .fetch_all(self.pool)
        .await?;
        let this_week = OffsetDateTime::now_utc().date();
        Ok(sizes
            .into_iter()
            .map(|(week, size)| {
                // Weeks fully over since this cohort's week.
                let over = ((this_week - week).whole_days() / 7).max(0) as i32;
                let over = over.min(weeks);
                let returned = (1..over)
                    .map(|k| {
                        rows.iter()
                            .find(|r| r.week == week && r.offset_week == k)
                            .map_or(0, |r| r.users)
                    })
                    .collect();
                SignupCohort {
                    week,
                    size,
                    returned,
                }
            })
            .collect())
    }

    /// People active in the last `days` days, and how many of them used
    /// each feature in that time (GitHub and Zotero: have it connected).
    pub async fn adoption(&self, days: i32) -> DbResult<(i64, Vec<Adoption>)> {
        let active: (i64,) = sqlx::query_as(
            "SELECT count(DISTINCT user_id) FROM (SELECT x.user_id, x.day FROM user_activity_days x JOIN users ux ON ux.id = x.user_id AND ux.deleted_at IS NULL) a
              WHERE day > (now() AT TIME ZONE 'UTC')::date - $1",
        )
        .bind(days)
        .fetch_one(self.pool)
        .await?;
        let rows: Vec<Adoption> = sqlx::query_as(
            "WITH active AS (SELECT DISTINCT user_id FROM (SELECT x.user_id, x.day FROM user_activity_days x JOIN users ux ON ux.id = x.user_id AND ux.deleted_at IS NULL) a
                              WHERE day > (now() AT TIME ZONE 'UTC')::date - $1),
                  since AS (SELECT now() - make_interval(days => $1) AS t)
             SELECT 'assistant' AS feature, count(DISTINCT a.user_id) AS users
               FROM ai_usage a, since WHERE a.created_at > since.t
             UNION ALL
             SELECT 'comments', count(DISTINCT c.author_id) FROM comments c, since
              WHERE c.created_at > since.t
             UNION ALL
             SELECT 'chat', count(DISTINCT m.author_id) FROM chat_messages m, since
              WHERE m.created_at > since.t
             UNION ALL
             SELECT 'sharing', count(DISTINCT x.u) FROM (
                 SELECT invited_by AS u, created_at FROM project_invitations
                 UNION ALL SELECT created_by, created_at FROM project_share_links) x, since
              WHERE x.created_at > since.t
             UNION ALL
             SELECT 'github', count(DISTINCT g.linked_by) FROM github_links g
              WHERE g.linked_by IN (SELECT user_id FROM active)
             UNION ALL
             SELECT 'zotero', count(*) FROM zotero_accounts z
              WHERE z.user_id IN (SELECT user_id FROM active)
             UNION ALL
             SELECT 'print', count(DISTINCT o.user_id) FROM print_orders o, since
              WHERE o.created_at > since.t
             UNION ALL
             SELECT 'teams', count(DISTINCT wm.user_id) FROM workspace_members wm
               JOIN workspaces w ON w.id = wm.workspace_id
              WHERE w.kind = 'team' AND wm.user_id IN (SELECT user_id FROM active)",
        )
        .bind(days)
        .fetch_all(self.pool)
        .await?;
        Ok((active.0, rows))
    }

    pub async fn compile_summary(&self, days: i32) -> DbResult<CompileSummary> {
        Ok(sqlx::query_as(
            "SELECT count(*) AS total,
                    count(*) FILTER (WHERE state = 'succeeded') AS succeeded,
                    count(*) FILTER (WHERE state = 'failed') AS failed,
                    count(*) FILTER (WHERE state = 'timed_out') AS timed_out,
                    (percentile_cont(0.5) WITHIN GROUP (ORDER BY duration_ms))::bigint AS p50_ms,
                    (percentile_cont(0.95) WITHIN GROUP (ORDER BY duration_ms))::bigint AS p95_ms
               FROM compiles
              WHERE queued_at > now() - make_interval(days => $1) AND NOT trial
                AND state IN ('succeeded', 'failed', 'timed_out')",
        )
        .bind(days)
        .fetch_one(self.pool)
        .await?)
    }

    /// The most frequent LaTeX errors in failed compiles.
    pub async fn top_errors(&self, days: i32) -> DbResult<Vec<ProblemCount>> {
        Ok(sqlx::query_as(
            "SELECT left(e->>'message', 300) AS message, count(DISTINCT c.id) AS compiles,
                    count(DISTINCT c.project_id) AS projects
               FROM compiles c, jsonb_array_elements(COALESCE(c.entries, '[]'::jsonb)) e
              WHERE c.queued_at > now() - make_interval(days => $1) AND NOT c.trial
                AND c.state = 'failed' AND e->>'level' = 'error'
              GROUP BY 1 ORDER BY compiles DESC LIMIT 15",
        )
        .bind(days)
        .fetch_all(self.pool)
        .await?)
    }

    /// Files (mostly packages) TeX could not find, most frequent first.
    pub async fn missing_files(&self, days: i32) -> DbResult<Vec<ProblemCount>> {
        Ok(sqlx::query_as(
            "SELECT e->>'missing_file' AS message, count(DISTINCT c.id) AS compiles,
                    count(DISTINCT c.project_id) AS projects
               FROM compiles c, jsonb_array_elements(COALESCE(c.entries, '[]'::jsonb)) e
              WHERE c.queued_at > now() - make_interval(days => $1) AND NOT c.trial
                AND e->>'missing_file' IS NOT NULL
              GROUP BY 1 ORDER BY compiles DESC LIMIT 15",
        )
        .bind(days)
        .fetch_all(self.pool)
        .await?)
    }

    // ---- Jobs ------------------------------------------------------------------

    pub async fn job_kinds(&self) -> DbResult<Vec<JobKind>> {
        Ok(sqlx::query_as(
            "SELECT kind,
                    count(*) FILTER (WHERE state = 'queued') AS queued,
                    count(*) FILTER (WHERE state = 'running') AS running,
                    count(*) FILTER (WHERE state = 'succeeded'
                                     AND finished_at > now() - interval '24 hours') AS done_24h,
                    count(*) FILTER (WHERE state = 'dead') AS dead,
                    max(finished_at) AS last_finished_at,
                    min(run_at) FILTER (WHERE state = 'queued') AS next_run_at
               FROM jobs GROUP BY kind ORDER BY kind",
        )
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn dead_jobs(&self, limit: i64) -> DbResult<Vec<DeadJob>> {
        Ok(sqlx::query_as(
            "SELECT id, kind, attempts, last_error, finished_at FROM jobs
              WHERE state = 'dead' ORDER BY finished_at DESC NULLS LAST LIMIT $1",
        )
        .bind(limit)
        .fetch_all(self.pool)
        .await?)
    }

    /// Queues a dead job again. False when it is not dead, or the same job
    /// is already waiting.
    pub async fn retry_job(&self, id: Uuid) -> DbResult<bool> {
        let done = sqlx::query(
            "UPDATE jobs SET state = 'queued', attempts = 0, run_at = now(), last_error = NULL,
                    locked_by = NULL, locked_at = NULL, finished_at = NULL
              WHERE id = $1 AND state = 'dead'
                AND NOT EXISTS (SELECT 1 FROM jobs o WHERE o.unique_key = jobs.unique_key
                                 AND o.id <> jobs.id AND o.state IN ('queued', 'running'))",
        )
        .bind(id)
        .execute(self.pool)
        .await?;
        Ok(done.rows_affected() == 1)
    }

    /// Removes dead jobs; returns how many.
    pub async fn clear_dead_jobs(&self) -> DbResult<u64> {
        let done = sqlx::query("DELETE FROM jobs WHERE state = 'dead'")
            .execute(self.pool)
            .await?;
        Ok(done.rows_affected())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disposable_domains_match_subdomains() {
        assert!(is_disposable("mailinator.com"));
        assert!(is_disposable("eu.Mailinator.com"));
        assert!(!is_disposable("univ-lyon.fr"));
        assert_eq!(email_domain("Ada@Example.ORG"), "example.org");
        assert_eq!(email_domain("nope"), "");
    }
}
