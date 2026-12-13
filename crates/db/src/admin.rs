//! Queries for the admin console: platform figures, statistics over time,
//! search across users, projects and teams, AI usage, connected compile
//! workers, banners and the admin audit log.

use serde::Serialize;
use sqlx::PgPool;
use texink_contracts::new_id;
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{DbError, DbResult};

/// The platform right now.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Overview {
    pub users: i64,
    pub signups_7d: i64,
    pub signups_30d: i64,
    /// Users who used the app today (UTC).
    pub active_today: i64,
    /// Users who used the app in the last 30 days.
    pub active_30d: i64,
    pub banned: i64,
    pub projects: i64,
    /// Projects with a live editing session now.
    pub open_projects: i64,
    pub compiles_24h: i64,
    pub compile_failures_24h: i64,
    pub compiles_queued: i64,
    pub compiles_running: i64,
    /// Median wait between queueing and start over the last hour.
    pub queue_wait_p50_ms: Option<f64>,
    pub queue_wait_p95_ms: Option<f64>,
    /// Bytes of project files and documents.
    pub storage_bytes: i64,
    /// Provider cost of AI calls this month, in millionths of a dollar.
    pub ai_cost_month_micro_usd: i64,
    pub ai_calls_month: i64,
    pub workers: i64,
    pub worker_slots: i64,
}

/// One day of the statistics charts.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct DayStat {
    /// `YYYY-MM-DD`, UTC.
    pub day: String,
    pub signups: i64,
    pub active_users: i64,
    pub projects_created: i64,
    pub compiles: i64,
    pub compile_failures: i64,
    pub queue_wait_avg_ms: Option<f64>,
    pub ai_calls: i64,
    pub ai_cost_micro_usd: i64,
    /// From the daily snapshot; absent for days before snapshots began.
    pub storage_bytes: Option<i64>,
    pub total_users: Option<i64>,
}

/// A user in the console's list.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct UserRow {
    pub id: Uuid,
    pub email: String,
    pub display_name: String,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub last_seen_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub banned_at: Option<OffsetDateTime>,
    pub ban_reason: Option<String>,
    /// Projects the user owns.
    pub projects: i64,
}

/// A page of results with the total that matched.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Page<T> {
    pub total: i64,
    pub items: Vec<T>,
}

/// A project in the console's lists.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ProjectRow {
    pub id: Uuid,
    pub name: String,
    pub owner_id: Uuid,
    pub owner_email: String,
    pub workspace_id: Uuid,
    pub workspace_name: String,
    /// `personal` or `team`.
    pub workspace_kind: String,
    pub members: i64,
    pub size_bytes: i64,
    /// `active`, `archived` or `trashed`, as the owner filed it.
    pub state: String,
    /// Someone has the project open now.
    pub open: bool,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub last_activity_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
}

/// A member of a project or a team, as the console shows them.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct MemberRow {
    pub user_id: Uuid,
    pub email: String,
    pub display_name: String,
    pub role: String,
    /// Project members only: the access comes from the team setting.
    pub via_team: bool,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub last_seen_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub joined_at: OffsetDateTime,
}

/// A compile in a project's history.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct CompileRow {
    pub id: Uuid,
    pub state: String,
    pub engine: String,
    pub auto: bool,
    pub requested_by_email: Option<String>,
    pub worker_name: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub queued_at: OffsetDateTime,
    pub wait_ms: Option<i64>,
    pub duration_ms: Option<i64>,
    pub pages: Option<i32>,
    pub detail: Option<String>,
}

/// A team in the console's list.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct TeamRow {
    pub id: Uuid,
    pub name: String,
    pub members: i64,
    pub projects: i64,
    /// The newest subscription's plan and status, if any.
    pub subscription_plan: Option<String>,
    pub subscription_status: Option<String>,
    pub seats: Option<i32>,
    /// Verified email domains.
    pub domains: Vec<String>,
    pub sso: bool,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
}

/// A subscription as the console shows it.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SubscriptionRow {
    pub id: Uuid,
    pub plan: String,
    pub status: String,
    pub period: String,
    pub seats: i32,
    pub cancel_at_period_end: bool,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub current_period_end: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub grace_until: Option<OffsetDateTime>,
}

/// A manual plan grant, revoked ones included.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct GrantRow {
    pub id: Uuid,
    pub plan: String,
    pub seats: i32,
    pub reason: String,
    pub granted_by_email: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub starts_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub ends_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub revoked_at: Option<OffsetDateTime>,
}

/// Bonus credits given by an admin.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct CreditGrantRow {
    pub id: Uuid,
    pub credits: f64,
    pub reason: String,
    pub granted_by_email: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
}

/// AI usage summed over a group (a user, a model, a day, an operation).
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct AiUsageRow {
    /// The user id, model id, `YYYY-MM-DD` day or operation.
    pub key: String,
    /// A readable name: the user's email for users, else the key.
    pub label: String,
    pub calls: i64,
    pub prompt_tokens: i64,
    pub completion_tokens: i64,
    pub cost_micro_usd: i64,
}

/// A connected compile worker.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct WorkerRow {
    pub id: Uuid,
    pub name: String,
    pub server_origin: String,
    /// `gvisor`, `namespaces` or `plain`.
    pub tier: String,
    pub slots: i32,
    pub running: i32,
    pub draining: bool,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub connected_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub last_seen_at: OffsetDateTime,
}

/// The compile queue now.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct QueueState {
    pub queued: i64,
    pub running: i64,
    /// How long the oldest queued compile has waited.
    pub oldest_wait_ms: Option<i64>,
    pub wait_p50_ms: Option<f64>,
    pub wait_p95_ms: Option<f64>,
    /// Compiles started in the last hour.
    pub started_1h: i64,
}

/// A system banner, past, live or scheduled.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct BannerRow {
    pub id: Uuid,
    pub message: String,
    pub level: String,
    pub link_url: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub starts_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub ends_at: Option<OffsetDateTime>,
    pub created_by: String,
    /// `scheduled`, `live` or `ended`.
    pub status: String,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
}

/// One admin action.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct AuditEntry {
    pub id: Uuid,
    pub actor_id: Option<Uuid>,
    pub actor_email: String,
    pub action: String,
    pub target_kind: String,
    pub target_id: String,
    pub target_label: String,
    #[schema(value_type = Object)]
    pub detail: serde_json::Value,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
}

/// A new audit row.
pub struct NewAudit<'a> {
    pub actor_id: Uuid,
    pub actor_email: &'a str,
    pub action: &'a str,
    pub target_kind: &'a str,
    pub target_id: String,
    pub target_label: String,
    pub detail: serde_json::Value,
}

/// What the audit list is narrowed to.
#[derive(Debug, Default, Clone)]
pub struct AuditFilter {
    /// Matches the actor, the target or the action.
    pub q: Option<String>,
    pub action: Option<String>,
    pub target_kind: Option<String>,
    pub target_id: Option<String>,
    pub since: Option<OffsetDateTime>,
    pub until: Option<OffsetDateTime>,
}

/// Fields of a plan an admin may change.
#[derive(Debug, Clone)]
pub struct PlanEdit {
    pub display_name: String,
    pub per_seat: bool,
    pub price_monthly_cents: i32,
    pub price_annual_monthly_cents: i32,
    pub max_projects: Option<i32>,
    pub compile_timeout_secs: i32,
    pub concurrent_compiles: i32,
    pub compile_weight: i32,
    pub collaborators_per_project: Option<i32>,
    pub history_days: Option<i32>,
    pub storage_bytes: i64,
    pub storage_bytes_per_seat: i64,
    pub ai_credits_monthly: i32,
    pub images_monthly: i32,
    pub personal_access_tokens: i32,
    pub mcp_write: bool,
    pub github_sync: bool,
    pub zotero: bool,
    pub team_features: bool,
}

/// What a compile worker reports for the console.
pub struct WorkerPresence<'a> {
    pub id: Uuid,
    pub name: &'a str,
    pub server_origin: &'a str,
    pub tier: &'a str,
    pub slots: i32,
    pub running: i32,
    pub draining: bool,
}

/// Workers not heard from for this long are left out of the console.
pub const WORKER_STALE_SECS: f64 = 90.0;

fn like(q: &str) -> String {
    let escaped = q
        .trim()
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

pub struct Admin<'a> {
    pub(crate) pool: &'a PgPool,
}

impl Admin<'_> {
    // --- figures ---------------------------------------------------------------

    pub async fn overview(&self) -> DbResult<Overview> {
        let r = sqlx::query!(
            r#"SELECT
                 (SELECT count(*) FROM users WHERE deleted_at IS NULL) AS "users!",
                 (SELECT count(*) FROM users WHERE created_at > now() - interval '7 days') AS "signups_7d!",
                 (SELECT count(*) FROM users WHERE created_at > now() - interval '30 days') AS "signups_30d!",
                 (SELECT count(*) FROM user_activity_days WHERE day = (now() AT TIME ZONE 'UTC')::date) AS "active_today!",
                 (SELECT count(DISTINCT user_id) FROM user_activity_days
                   WHERE day > (now() AT TIME ZONE 'UTC')::date - 30) AS "active_30d!",
                 (SELECT count(*) FROM users WHERE banned_at IS NOT NULL) AS "banned!",
                 (SELECT count(*) FROM projects) AS "projects!",
                 (SELECT count(*) FROM collab_leases WHERE expires_at > now()) AS "open_projects!",
                 (SELECT count(*) FROM compiles WHERE queued_at > now() - interval '24 hours') AS "compiles_24h!",
                 (SELECT count(*) FROM compiles WHERE queued_at > now() - interval '24 hours'
                    AND state IN ('failed', 'timed_out', 'errored')) AS "failures_24h!",
                 (SELECT count(*) FROM compiles WHERE state = 'queued') AS "queued!",
                 (SELECT count(*) FROM compiles WHERE state = 'running') AS "running!",
                 (SELECT percentile_cont(0.5) WITHIN GROUP (ORDER BY extract(epoch FROM started_at - queued_at) * 1000)
                    FROM compiles WHERE started_at > now() - interval '1 hour') AS "wait_p50",
                 (SELECT percentile_cont(0.95) WITHIN GROUP (ORDER BY extract(epoch FROM started_at - queued_at) * 1000)
                    FROM compiles WHERE started_at > now() - interval '1 hour') AS "wait_p95",
                 (SELECT COALESCE(sum(size), 0)::bigint FROM project_entries) AS "storage!",
                 (SELECT COALESCE(sum(cost_micro_usd), 0)::bigint FROM ai_usage
                   WHERE created_at >= date_trunc('month', now() AT TIME ZONE 'UTC') AT TIME ZONE 'UTC') AS "ai_cost!",
                 (SELECT count(*) FROM ai_usage
                   WHERE created_at >= date_trunc('month', now() AT TIME ZONE 'UTC') AT TIME ZONE 'UTC') AS "ai_calls!",
                 (SELECT count(*) FROM compile_workers
                   WHERE last_seen_at > now() - make_interval(secs => $1)) AS "workers!",
                 (SELECT COALESCE(sum(slots), 0)::bigint FROM compile_workers
                   WHERE last_seen_at > now() - make_interval(secs => $1)) AS "slots!""#,
            WORKER_STALE_SECS,
        )
        .fetch_one(self.pool)
        .await?;
        Ok(Overview {
            users: r.users,
            signups_7d: r.signups_7d,
            signups_30d: r.signups_30d,
            active_today: r.active_today,
            active_30d: r.active_30d,
            banned: r.banned,
            projects: r.projects,
            open_projects: r.open_projects,
            compiles_24h: r.compiles_24h,
            compile_failures_24h: r.failures_24h,
            compiles_queued: r.queued,
            compiles_running: r.running,
            queue_wait_p50_ms: r.wait_p50,
            queue_wait_p95_ms: r.wait_p95,
            storage_bytes: r.storage,
            ai_cost_month_micro_usd: r.ai_cost,
            ai_calls_month: r.ai_calls,
            workers: r.workers,
            worker_slots: r.slots,
        })
    }

    /// One row per day for the last `days` days, oldest first.
    pub async fn daily(&self, days: i32) -> DbResult<Vec<DayStat>> {
        let rows = sqlx::query!(
            r#"WITH d AS (
                 SELECT generate_series((now() AT TIME ZONE 'UTC')::date - ($1::int - 1),
                                        (now() AT TIME ZONE 'UTC')::date, interval '1 day')::date AS day
               )
               SELECT to_char(d.day, 'YYYY-MM-DD') AS "day!",
                 (SELECT count(*) FROM users u
                   WHERE (u.created_at AT TIME ZONE 'UTC')::date = d.day) AS "signups!",
                 (SELECT count(*) FROM user_activity_days a WHERE a.day = d.day) AS "active!",
                 (SELECT count(*) FROM projects p
                   WHERE (p.created_at AT TIME ZONE 'UTC')::date = d.day) AS "projects!",
                 (SELECT count(*) FROM compiles c
                   WHERE c.queued_at >= d.day::timestamp AT TIME ZONE 'UTC'
                     AND c.queued_at < (d.day + 1)::timestamp AT TIME ZONE 'UTC') AS "compiles!",
                 (SELECT count(*) FROM compiles c
                   WHERE c.queued_at >= d.day::timestamp AT TIME ZONE 'UTC'
                     AND c.queued_at < (d.day + 1)::timestamp AT TIME ZONE 'UTC'
                     AND c.state IN ('failed', 'timed_out', 'errored')) AS "failures!",
                 (SELECT avg(extract(epoch FROM c.started_at - c.queued_at) * 1000)::float8 FROM compiles c
                   WHERE c.started_at IS NOT NULL
                     AND c.queued_at >= d.day::timestamp AT TIME ZONE 'UTC'
                     AND c.queued_at < (d.day + 1)::timestamp AT TIME ZONE 'UTC') AS "wait",
                 (SELECT count(*) FROM ai_usage x
                   WHERE x.created_at >= d.day::timestamp AT TIME ZONE 'UTC'
                     AND x.created_at < (d.day + 1)::timestamp AT TIME ZONE 'UTC') AS "ai_calls!",
                 (SELECT COALESCE(sum(x.cost_micro_usd), 0)::bigint FROM ai_usage x
                   WHERE x.created_at >= d.day::timestamp AT TIME ZONE 'UTC'
                     AND x.created_at < (d.day + 1)::timestamp AT TIME ZONE 'UTC') AS "ai_cost!",
                 s.storage_bytes AS "storage?",
                 s.users AS "total_users?"
               FROM d LEFT JOIN platform_snapshots s ON s.day = d.day
               ORDER BY d.day"#,
            days.clamp(1, 366),
        )
        .fetch_all(self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| DayStat {
                day: r.day,
                signups: r.signups,
                active_users: r.active,
                projects_created: r.projects,
                compiles: r.compiles,
                compile_failures: r.failures,
                queue_wait_avg_ms: r.wait,
                ai_calls: r.ai_calls,
                ai_cost_micro_usd: r.ai_cost,
                storage_bytes: r.storage,
                total_users: r.total_users,
            })
            .collect())
    }

    /// Records today's totals for the statistics (stored bytes cannot be
    /// rebuilt for past days). Run by a scheduled job.
    pub async fn snapshot(&self) -> DbResult<()> {
        sqlx::query!(
            "INSERT INTO platform_snapshots (day, users, projects, storage_bytes)
             SELECT (now() AT TIME ZONE 'UTC')::date,
                    (SELECT count(*) FROM users WHERE deleted_at IS NULL),
                    (SELECT count(*) FROM projects),
                    (SELECT COALESCE(sum(size), 0)::bigint FROM project_entries)
             ON CONFLICT (day) DO UPDATE
               SET users = EXCLUDED.users, projects = EXCLUDED.projects,
                   storage_bytes = EXCLUDED.storage_bytes, taken_at = now()"
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    // --- users -----------------------------------------------------------------

    pub async fn users(
        &self,
        q: Option<&str>,
        banned_only: bool,
        limit: i64,
        offset: i64,
    ) -> DbResult<Page<UserRow>> {
        let q = q.map(str::trim).filter(|q| !q.is_empty());
        let pattern = q.map(like);
        let rows = sqlx::query!(
            r#"SELECT u.id, u.email, u.display_name, u.created_at, u.last_seen_at, u.banned_at,
                      u.ban_reason,
                      (SELECT count(*) FROM projects p WHERE p.owner_id = u.id) AS "projects!",
                      count(*) OVER () AS "total!"
               FROM users u
               WHERE u.deleted_at IS NULL
                 AND ($1::text IS NULL OR u.email ILIKE $1 OR u.display_name ILIKE $1
                      OR u.id::text = $2)
                 AND (NOT $3 OR u.banned_at IS NOT NULL)
               ORDER BY u.created_at DESC
               LIMIT $4 OFFSET $5"#,
            pattern,
            q,
            banned_only,
            limit,
            offset,
        )
        .fetch_all(self.pool)
        .await?;
        let total = rows.first().map_or(0, |r| r.total);
        Ok(Page {
            total,
            items: rows
                .into_iter()
                .map(|r| UserRow {
                    id: r.id,
                    email: r.email,
                    display_name: r.display_name,
                    created_at: r.created_at,
                    last_seen_at: r.last_seen_at,
                    banned_at: r.banned_at,
                    ban_reason: r.ban_reason,
                    projects: r.projects,
                })
                .collect(),
        })
    }

    pub async fn user(&self, id: Uuid) -> DbResult<UserRow> {
        let r = sqlx::query!(
            r#"SELECT u.id, u.email, u.display_name, u.created_at, u.last_seen_at, u.banned_at,
                      u.ban_reason,
                      (SELECT count(*) FROM projects p WHERE p.owner_id = u.id) AS "projects!"
               FROM users u WHERE u.id = $1 AND u.deleted_at IS NULL"#,
            id
        )
        .fetch_optional(self.pool)
        .await?
        .ok_or(DbError::NotFound("user"))?;
        Ok(UserRow {
            id: r.id,
            email: r.email,
            display_name: r.display_name,
            created_at: r.created_at,
            last_seen_at: r.last_seen_at,
            banned_at: r.banned_at,
            ban_reason: r.ban_reason,
            projects: r.projects,
        })
    }

    /// Days on which the user was active in the last 30 days.
    pub async fn active_days(&self, user: Uuid) -> DbResult<i64> {
        Ok(sqlx::query_scalar!(
            r#"SELECT count(*) AS "n!" FROM user_activity_days
               WHERE user_id = $1 AND day > (now() AT TIME ZONE 'UTC')::date - 30"#,
            user
        )
        .fetch_one(self.pool)
        .await?)
    }

    /// Teams the user belongs to, with their role.
    pub async fn teams_of(&self, user: Uuid) -> DbResult<Vec<(Uuid, String, String)>> {
        let rows = sqlx::query!(
            r#"SELECT w.id, w.name, m.role::text AS "role!"
               FROM workspace_members m JOIN workspaces w ON w.id = m.workspace_id
               WHERE m.user_id = $1 AND w.kind = 'team' ORDER BY w.name"#,
            user
        )
        .fetch_all(self.pool)
        .await?;
        Ok(rows.into_iter().map(|r| (r.id, r.name, r.role)).collect())
    }

    // --- projects --------------------------------------------------------------

    pub async fn projects(
        &self,
        q: Option<&str>,
        user: Option<Uuid>,
        workspace: Option<Uuid>,
        limit: i64,
        offset: i64,
    ) -> DbResult<Page<ProjectRow>> {
        let q = q.map(str::trim).filter(|q| !q.is_empty());
        let pattern = q.map(like);
        let rows = sqlx::query!(
            r#"SELECT p.id, p.name, p.owner_id, o.email AS owner_email, p.workspace_id,
                      w.name AS workspace_name, w.kind::text AS "workspace_kind!",
                      (SELECT count(*) FROM project_members m WHERE m.project_id = p.id) AS "members!",
                      (SELECT COALESCE(sum(e.size), 0)::bigint FROM project_entries e
                        WHERE e.project_id = p.id) AS "size!",
                      CASE WHEN om.trashed_at IS NOT NULL THEN 'trashed'
                           WHEN om.archived_at IS NOT NULL THEN 'archived'
                           ELSE 'active' END AS "state!",
                      EXISTS (SELECT 1 FROM collab_leases l
                               WHERE l.project_id = p.id AND l.expires_at > now()) AS "open!",
                      p.last_activity_at, p.created_at,
                      count(*) OVER () AS "total!"
               FROM projects p
               JOIN users o ON o.id = p.owner_id
               JOIN workspaces w ON w.id = p.workspace_id
               LEFT JOIN project_members om ON om.project_id = p.id AND om.user_id = p.owner_id
               WHERE ($1::text IS NULL OR p.name ILIKE $1 OR o.email ILIKE $1 OR p.id::text = $2)
                 AND ($3::uuid IS NULL OR EXISTS (SELECT 1 FROM project_members m
                                                   WHERE m.project_id = p.id AND m.user_id = $3))
                 AND ($4::uuid IS NULL OR p.workspace_id = $4)
               ORDER BY p.last_activity_at DESC
               LIMIT $5 OFFSET $6"#,
            pattern,
            q,
            user,
            workspace,
            limit,
            offset,
        )
        .fetch_all(self.pool)
        .await?;
        let total = rows.first().map_or(0, |r| r.total);
        Ok(Page {
            total,
            items: rows
                .into_iter()
                .map(|r| ProjectRow {
                    id: r.id,
                    name: r.name,
                    owner_id: r.owner_id,
                    owner_email: r.owner_email,
                    workspace_id: r.workspace_id,
                    workspace_name: r.workspace_name,
                    workspace_kind: r.workspace_kind,
                    members: r.members,
                    size_bytes: r.size,
                    state: r.state,
                    open: r.open,
                    last_activity_at: r.last_activity_at,
                    created_at: r.created_at,
                })
                .collect(),
        })
    }

    pub async fn project(&self, id: Uuid) -> DbResult<ProjectRow> {
        let page = sqlx::query_scalar!("SELECT id FROM projects WHERE id = $1", id)
            .fetch_optional(self.pool)
            .await?
            .ok_or(DbError::NotFound("project"))?;
        self.projects(Some(&page.to_string()), None, None, 1, 0)
            .await?
            .items
            .into_iter()
            .find(|p| p.id == id)
            .ok_or(DbError::NotFound("project"))
    }

    pub async fn project_members(&self, id: Uuid) -> DbResult<Vec<MemberRow>> {
        Ok(sqlx::query_as!(
            MemberRow,
            r#"SELECT m.user_id, u.email, u.display_name, m.role::text AS "role!", m.via_team,
                      u.last_seen_at, m.created_at AS joined_at
               FROM project_members m JOIN users u ON u.id = m.user_id
               WHERE m.project_id = $1
               ORDER BY m.role DESC, u.email"#,
            id
        )
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn project_files(&self, id: Uuid) -> DbResult<(i64, i64)> {
        let r = sqlx::query!(
            r#"SELECT count(*) FILTER (WHERE kind = 'doc') AS "docs!",
                      count(*) FILTER (WHERE kind = 'file') AS "files!"
               FROM project_entries WHERE project_id = $1"#,
            id
        )
        .fetch_one(self.pool)
        .await?;
        Ok((r.docs, r.files))
    }

    pub async fn project_compiles(&self, id: Uuid, limit: i64) -> DbResult<Vec<CompileRow>> {
        Ok(sqlx::query_as!(
            CompileRow,
            r#"SELECT c.id, c.state::text AS "state!", c.engine, c.auto,
                      u.email AS "requested_by_email?", c.worker_name, c.queued_at,
                      (extract(epoch FROM c.started_at - c.queued_at) * 1000)::bigint AS wait_ms,
                      c.duration_ms, c.pages, c.detail
               FROM compiles c LEFT JOIN users u ON u.id = c.requested_by
               WHERE c.project_id = $1 AND NOT c.trial
               ORDER BY c.queued_at DESC LIMIT $2"#,
            id,
            limit
        )
        .fetch_all(self.pool)
        .await?)
    }

    // --- teams -----------------------------------------------------------------

    pub async fn teams(&self, q: Option<&str>, limit: i64, offset: i64) -> DbResult<Page<TeamRow>> {
        let q = q.map(str::trim).filter(|q| !q.is_empty());
        let pattern = q.map(like);
        let rows = sqlx::query!(
            r#"SELECT w.id, w.name, w.created_at,
                      (SELECT count(*) FROM workspace_members m WHERE m.workspace_id = w.id) AS "members!",
                      (SELECT count(*) FROM projects p WHERE p.workspace_id = w.id) AS "projects!",
                      s.plan AS "plan?", s.status::text AS "status?", s.seats AS "seats?",
                      ARRAY(SELECT d.domain FROM team_domains d
                             WHERE d.workspace_id = w.id AND d.verified_at IS NOT NULL
                             ORDER BY d.domain) AS "domains!",
                      EXISTS (SELECT 1 FROM team_identity_providers i
                               WHERE i.workspace_id = w.id) AS "sso!",
                      count(*) OVER () AS "total!"
               FROM workspaces w
               LEFT JOIN LATERAL (SELECT plan, status, seats FROM subscriptions
                                   WHERE workspace_id = w.id ORDER BY created_at DESC LIMIT 1) s ON true
               WHERE w.kind = 'team'
                 AND ($1::text IS NULL OR w.name ILIKE $1 OR w.id::text = $2
                      OR EXISTS (SELECT 1 FROM team_domains d
                                  WHERE d.workspace_id = w.id AND d.domain ILIKE $1))
               ORDER BY w.created_at DESC
               LIMIT $3 OFFSET $4"#,
            pattern,
            q,
            limit,
            offset,
        )
        .fetch_all(self.pool)
        .await?;
        let total = rows.first().map_or(0, |r| r.total);
        Ok(Page {
            total,
            items: rows
                .into_iter()
                .map(|r| TeamRow {
                    id: r.id,
                    name: r.name,
                    members: r.members,
                    projects: r.projects,
                    subscription_plan: r.plan,
                    subscription_status: r.status,
                    seats: r.seats,
                    domains: r.domains,
                    sso: r.sso,
                    created_at: r.created_at,
                })
                .collect(),
        })
    }

    pub async fn team(&self, id: Uuid) -> DbResult<TeamRow> {
        let exists = sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM workspaces WHERE id = $1 AND kind = 'team') AS "e!""#,
            id
        )
        .fetch_one(self.pool)
        .await?;
        if !exists {
            return Err(DbError::NotFound("team"));
        }
        self.teams(Some(&id.to_string()), 1, 0)
            .await?
            .items
            .into_iter()
            .find(|t| t.id == id)
            .ok_or(DbError::NotFound("team"))
    }

    pub async fn team_members(&self, id: Uuid) -> DbResult<Vec<MemberRow>> {
        Ok(sqlx::query_as!(
            MemberRow,
            r#"SELECT m.user_id, u.email, u.display_name, m.role::text AS "role!",
                      false AS "via_team!", u.last_seen_at, m.created_at AS joined_at
               FROM workspace_members m JOIN users u ON u.id = m.user_id
               WHERE m.workspace_id = $1
               ORDER BY m.role, u.email"#,
            id
        )
        .fetch_all(self.pool)
        .await?)
    }

    /// The name and kind of a workspace, and its owner for personal ones.
    pub async fn workspace(&self, id: Uuid) -> DbResult<(String, String, Option<Uuid>)> {
        let r = sqlx::query!(
            r#"SELECT name, kind::text AS "kind!", owner_id FROM workspaces WHERE id = $1"#,
            id
        )
        .fetch_optional(self.pool)
        .await?
        .ok_or(DbError::NotFound("workspace"))?;
        Ok((r.name, r.kind, r.owner_id))
    }

    pub async fn subscriptions(&self, workspace: Uuid) -> DbResult<Vec<SubscriptionRow>> {
        Ok(sqlx::query_as!(
            SubscriptionRow,
            r#"SELECT id, plan, status::text AS "status!", period::text AS "period!", seats,
                      cancel_at_period_end, current_period_end, grace_until
               FROM subscriptions WHERE workspace_id = $1 ORDER BY created_at DESC"#,
            workspace
        )
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn grants(&self, workspace: Uuid) -> DbResult<Vec<GrantRow>> {
        Ok(sqlx::query_as!(
            GrantRow,
            r#"SELECT g.id, g.plan, g.seats, g.reason, u.email AS "granted_by_email?",
                      g.starts_at, g.ends_at, g.revoked_at
               FROM plan_grants g LEFT JOIN users u ON u.id = g.granted_by
               WHERE g.workspace_id = $1 ORDER BY g.created_at DESC"#,
            workspace
        )
        .fetch_all(self.pool)
        .await?)
    }

    /// Revokes a grant of this workspace; false when it was not active.
    pub async fn revoke_grant(&self, workspace: Uuid, grant: Uuid) -> DbResult<GrantRow> {
        let done = sqlx::query!(
            "UPDATE plan_grants SET revoked_at = now()
             WHERE id = $1 AND workspace_id = $2 AND revoked_at IS NULL",
            grant,
            workspace
        )
        .execute(self.pool)
        .await?;
        if done.rows_affected() == 0 {
            return Err(DbError::NotFound("grant"));
        }
        self.grants(workspace)
            .await?
            .into_iter()
            .find(|g| g.id == grant)
            .ok_or(DbError::NotFound("grant"))
    }

    pub async fn credit_grants(&self, workspace: Uuid) -> DbResult<Vec<CreditGrantRow>> {
        Ok(sqlx::query_as!(
            CreditGrantRow,
            r#"SELECT g.id, (g.millicredits::float8 / 1000.0) AS "credits!", g.reason,
                      u.email AS "granted_by_email?", g.created_at
               FROM ai_credit_grants g LEFT JOIN users u ON u.id = g.granted_by
               WHERE g.workspace_id = $1 ORDER BY g.created_at DESC LIMIT 50"#,
            workspace
        )
        .fetch_all(self.pool)
        .await?)
    }

    /// AI spending of a workspace since a moment: calls and cost.
    pub async fn ai_spent(&self, workspace: Uuid, since: OffsetDateTime) -> DbResult<(i64, i64)> {
        let r = sqlx::query!(
            r#"SELECT count(*) AS "calls!", COALESCE(sum(cost_micro_usd), 0)::bigint AS "cost!"
               FROM ai_usage WHERE workspace_id = $1 AND created_at >= $2"#,
            workspace,
            since
        )
        .fetch_one(self.pool)
        .await?;
        Ok((r.calls, r.cost))
    }

    /// AI usage by one user since a moment, by operation.
    pub async fn ai_of_user(&self, user: Uuid, since: OffsetDateTime) -> DbResult<Vec<AiUsageRow>> {
        Ok(sqlx::query_as!(
            AiUsageRow,
            r#"SELECT operation AS "key!", operation AS "label!", count(*) AS "calls!",
                      COALESCE(sum(prompt_tokens), 0)::bigint AS "prompt_tokens!",
                      COALESCE(sum(completion_tokens), 0)::bigint AS "completion_tokens!",
                      COALESCE(sum(cost_micro_usd), 0)::bigint AS "cost_micro_usd!"
               FROM ai_usage WHERE user_id = $1 AND created_at >= $2
               GROUP BY operation ORDER BY 6 DESC"#,
            user,
            since
        )
        .fetch_all(self.pool)
        .await?)
    }

    // --- AI --------------------------------------------------------------------

    pub async fn ai_by_user(&self, since: OffsetDateTime, limit: i64) -> DbResult<Vec<AiUsageRow>> {
        Ok(sqlx::query_as!(
            AiUsageRow,
            r#"SELECT COALESCE(a.user_id::text, '') AS "key!",
                      COALESCE(u.email, 'deleted account') AS "label!", count(*) AS "calls!",
                      COALESCE(sum(a.prompt_tokens), 0)::bigint AS "prompt_tokens!",
                      COALESCE(sum(a.completion_tokens), 0)::bigint AS "completion_tokens!",
                      COALESCE(sum(a.cost_micro_usd), 0)::bigint AS "cost_micro_usd!"
               FROM ai_usage a LEFT JOIN users u ON u.id = a.user_id
               WHERE a.created_at >= $1
               GROUP BY a.user_id, u.email ORDER BY 6 DESC LIMIT $2"#,
            since,
            limit
        )
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn ai_by_model(&self, since: OffsetDateTime) -> DbResult<Vec<AiUsageRow>> {
        Ok(sqlx::query_as!(
            AiUsageRow,
            r#"SELECT model AS "key!", model AS "label!", count(*) AS "calls!",
                      COALESCE(sum(prompt_tokens), 0)::bigint AS "prompt_tokens!",
                      COALESCE(sum(completion_tokens), 0)::bigint AS "completion_tokens!",
                      COALESCE(sum(cost_micro_usd), 0)::bigint AS "cost_micro_usd!"
               FROM ai_usage WHERE created_at >= $1
               GROUP BY model ORDER BY 6 DESC"#,
            since
        )
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn ai_by_operation(&self, since: OffsetDateTime) -> DbResult<Vec<AiUsageRow>> {
        Ok(sqlx::query_as!(
            AiUsageRow,
            r#"SELECT operation AS "key!", operation AS "label!", count(*) AS "calls!",
                      COALESCE(sum(prompt_tokens), 0)::bigint AS "prompt_tokens!",
                      COALESCE(sum(completion_tokens), 0)::bigint AS "completion_tokens!",
                      COALESCE(sum(cost_micro_usd), 0)::bigint AS "cost_micro_usd!"
               FROM ai_usage WHERE created_at >= $1
               GROUP BY operation ORDER BY 6 DESC"#,
            since
        )
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn ai_by_day(&self, days: i32) -> DbResult<Vec<AiUsageRow>> {
        Ok(sqlx::query_as!(
            AiUsageRow,
            r#"WITH d AS (
                 SELECT generate_series((now() AT TIME ZONE 'UTC')::date - ($1::int - 1),
                                        (now() AT TIME ZONE 'UTC')::date, interval '1 day')::date AS day
               )
               SELECT to_char(d.day, 'YYYY-MM-DD') AS "key!", to_char(d.day, 'YYYY-MM-DD') AS "label!",
                      count(a.id) AS "calls!",
                      COALESCE(sum(a.prompt_tokens), 0)::bigint AS "prompt_tokens!",
                      COALESCE(sum(a.completion_tokens), 0)::bigint AS "completion_tokens!",
                      COALESCE(sum(a.cost_micro_usd), 0)::bigint AS "cost_micro_usd!"
               FROM d LEFT JOIN ai_usage a
                 ON a.created_at >= d.day::timestamp AT TIME ZONE 'UTC'
                AND a.created_at < (d.day + 1)::timestamp AT TIME ZONE 'UTC'
               GROUP BY d.day ORDER BY d.day"#,
            days.clamp(1, 366)
        )
        .fetch_all(self.pool)
        .await?)
    }

    // --- compile workers -------------------------------------------------------

    pub async fn worker_seen(&self, w: &WorkerPresence<'_>) -> DbResult<()> {
        sqlx::query!(
            "INSERT INTO compile_workers (id, name, server_origin, tier, slots, running, draining)
             VALUES ($1, $2, $3, $4, $5, $6, $7)
             ON CONFLICT (id) DO UPDATE
               SET running = EXCLUDED.running, draining = EXCLUDED.draining,
                   slots = EXCLUDED.slots, last_seen_at = now()",
            w.id,
            w.name,
            w.server_origin,
            w.tier,
            w.slots,
            w.running,
            w.draining
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    pub async fn worker_gone(&self, id: Uuid) -> DbResult<()> {
        sqlx::query!("DELETE FROM compile_workers WHERE id = $1", id)
            .execute(self.pool)
            .await?;
        Ok(())
    }

    /// Forgets this server's workers (it is starting or stopping) and rows
    /// nobody has refreshed for a long time.
    pub async fn workers_reset(&self, server_origin: &str) -> DbResult<()> {
        sqlx::query!(
            "DELETE FROM compile_workers
             WHERE server_origin = $1 OR last_seen_at < now() - interval '1 day'",
            server_origin
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    pub async fn workers(&self) -> DbResult<Vec<WorkerRow>> {
        Ok(sqlx::query_as!(
            WorkerRow,
            "SELECT id, name, server_origin, tier, slots, running, draining, connected_at,
                    last_seen_at
             FROM compile_workers WHERE last_seen_at > now() - make_interval(secs => $1)
             ORDER BY name, connected_at",
            WORKER_STALE_SECS
        )
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn queue(&self) -> DbResult<QueueState> {
        let r = sqlx::query!(
            r#"SELECT
                 (SELECT count(*) FROM compiles WHERE state = 'queued') AS "queued!",
                 (SELECT count(*) FROM compiles WHERE state = 'running') AS "running!",
                 (SELECT (extract(epoch FROM now() - min(queued_at)) * 1000)::bigint
                    FROM compiles WHERE state = 'queued') AS "oldest",
                 (SELECT percentile_cont(0.5) WITHIN GROUP (ORDER BY extract(epoch FROM started_at - queued_at) * 1000)
                    FROM compiles WHERE started_at > now() - interval '1 hour') AS "p50",
                 (SELECT percentile_cont(0.95) WITHIN GROUP (ORDER BY extract(epoch FROM started_at - queued_at) * 1000)
                    FROM compiles WHERE started_at > now() - interval '1 hour') AS "p95",
                 (SELECT count(*) FROM compiles WHERE started_at > now() - interval '1 hour') AS "started!""#
        )
        .fetch_one(self.pool)
        .await?;
        Ok(QueueState {
            queued: r.queued,
            running: r.running,
            oldest_wait_ms: r.oldest,
            wait_p50_ms: r.p50,
            wait_p95_ms: r.p95,
            started_1h: r.started,
        })
    }

    // --- plans -----------------------------------------------------------------

    pub async fn update_plan(&self, plan: &str, e: &PlanEdit) -> DbResult<()> {
        let done = sqlx::query!(
            "UPDATE plan_limits SET display_name = $2, per_seat = $3, price_monthly_cents = $4,
                    price_annual_monthly_cents = $5, max_projects = $6, compile_timeout_secs = $7,
                    concurrent_compiles = $8, compile_weight = $9, collaborators_per_project = $10,
                    history_days = $11, storage_bytes = $12, storage_bytes_per_seat = $13,
                    ai_credits_monthly = $14, images_monthly = $15, personal_access_tokens = $16,
                    mcp_write = $17, github_sync = $18, zotero = $19, team_features = $20,
                    updated_at = now()
             WHERE plan = $1",
            plan,
            e.display_name,
            e.per_seat,
            e.price_monthly_cents,
            e.price_annual_monthly_cents,
            e.max_projects,
            e.compile_timeout_secs,
            e.concurrent_compiles,
            e.compile_weight,
            e.collaborators_per_project,
            e.history_days,
            e.storage_bytes,
            e.storage_bytes_per_seat,
            e.ai_credits_monthly,
            e.images_monthly,
            e.personal_access_tokens,
            e.mcp_write,
            e.github_sync,
            e.zotero,
            e.team_features,
        )
        .execute(self.pool)
        .await?;
        if done.rows_affected() == 0 {
            return Err(DbError::NotFound("plan"));
        }
        Ok(())
    }

    /// Adds a custom contract plan.
    pub async fn create_plan(&self, plan: &str, e: &PlanEdit) -> DbResult<()> {
        sqlx::query!(
            "INSERT INTO plan_limits (plan, display_name, custom, per_seat, price_monthly_cents,
                    price_annual_monthly_cents, max_projects, compile_timeout_secs,
                    concurrent_compiles, compile_weight, collaborators_per_project, history_days,
                    storage_bytes, storage_bytes_per_seat, ai_credits_monthly, images_monthly,
                    personal_access_tokens, mcp_write, github_sync, zotero, team_features)
             VALUES ($1, $2, true, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16,
                     $17, $18, $19, $20)
             ON CONFLICT (plan) DO NOTHING",
            plan,
            e.display_name,
            e.per_seat,
            e.price_monthly_cents,
            e.price_annual_monthly_cents,
            e.max_projects,
            e.compile_timeout_secs,
            e.concurrent_compiles,
            e.compile_weight,
            e.collaborators_per_project,
            e.history_days,
            e.storage_bytes,
            e.storage_bytes_per_seat,
            e.ai_credits_monthly,
            e.images_monthly,
            e.personal_access_tokens,
            e.mcp_write,
            e.github_sync,
            e.zotero,
            e.team_features,
        )
        .execute(self.pool)
        .await?
        .rows_affected()
        .eq(&1)
        .then_some(())
        .ok_or(DbError::Conflict("a plan with this id already exists"))
    }

    /// Workspaces whose subscriptions or active grants use a plan.
    pub async fn plan_users(&self, plan: &str) -> DbResult<i64> {
        Ok(sqlx::query_scalar!(
            r#"SELECT ((SELECT count(*) FROM subscriptions
                         WHERE plan = $1 AND status IN ('active', 'trialing', 'past_due'))
                     + (SELECT count(*) FROM plan_grants
                         WHERE plan = $1 AND revoked_at IS NULL
                           AND (ends_at IS NULL OR ends_at > now())))::bigint AS "n!""#,
            plan
        )
        .fetch_one(self.pool)
        .await?)
    }

    // --- banners ---------------------------------------------------------------

    pub async fn banners(&self, limit: i64) -> DbResult<Vec<BannerRow>> {
        Ok(sqlx::query_as!(
            BannerRow,
            r#"SELECT id, message, level, link_url, starts_at, ends_at, created_by, created_at,
                      CASE WHEN starts_at > now() THEN 'scheduled'
                           WHEN ends_at IS NOT NULL AND ends_at <= now() THEN 'ended'
                           ELSE 'live' END AS "status!"
               FROM system_banners ORDER BY created_at DESC LIMIT $1"#,
            limit
        )
        .fetch_all(self.pool)
        .await?)
    }

    pub async fn banner(&self, id: Uuid) -> DbResult<BannerRow> {
        sqlx::query_as!(
            BannerRow,
            r#"SELECT id, message, level, link_url, starts_at, ends_at, created_by, created_at,
                      CASE WHEN starts_at > now() THEN 'scheduled'
                           WHEN ends_at IS NOT NULL AND ends_at <= now() THEN 'ended'
                           ELSE 'live' END AS "status!"
               FROM system_banners WHERE id = $1"#,
            id
        )
        .fetch_optional(self.pool)
        .await?
        .ok_or(DbError::NotFound("banner"))
    }

    /// Adds a banner that starts at `starts_at` (now when absent).
    pub async fn create_banner(
        &self,
        message: &str,
        level: &str,
        link_url: Option<&str>,
        starts_at: Option<OffsetDateTime>,
        ends_at: Option<OffsetDateTime>,
        created_by: &str,
    ) -> DbResult<Uuid> {
        let id = new_id();
        sqlx::query!(
            "INSERT INTO system_banners (id, message, level, link_url, starts_at, ends_at, created_by)
             VALUES ($1, $2, $3, $4, COALESCE($5, now()), $6, $7)",
            id,
            message,
            level,
            link_url,
            starts_at,
            ends_at,
            created_by
        )
        .execute(self.pool)
        .await?;
        Ok(id)
    }

    /// Ends a banner now (or cancels a scheduled one).
    pub async fn end_banner(&self, id: Uuid) -> DbResult<()> {
        let done = sqlx::query!(
            "UPDATE system_banners
             SET ends_at = now(), starts_at = LEAST(starts_at, now())
             WHERE id = $1 AND (ends_at IS NULL OR ends_at > now())",
            id
        )
        .execute(self.pool)
        .await?;
        if done.rows_affected() == 0 {
            return Err(DbError::NotFound("banner"));
        }
        Ok(())
    }

    /// Banners that started or ended within the last `secs` seconds, so
    /// open sessions can be told to refresh.
    pub async fn banners_changed(&self, secs: f64) -> DbResult<bool> {
        Ok(sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM system_banners
                WHERE (starts_at > now() - make_interval(secs => $1) AND starts_at <= now()
                       AND starts_at > created_at + interval '5 seconds')
                   OR (ends_at > now() - make_interval(secs => $1) AND ends_at <= now()))
               AS "changed!""#,
            secs
        )
        .fetch_one(self.pool)
        .await?)
    }

    // --- audit log -------------------------------------------------------------

    pub async fn record(&self, a: NewAudit<'_>) -> DbResult<Uuid> {
        let id = new_id();
        sqlx::query!(
            "INSERT INTO admin_audit (id, actor_id, actor_email, action, target_kind, target_id,
                                      target_label, detail)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
            id,
            a.actor_id,
            a.actor_email,
            a.action,
            a.target_kind,
            a.target_id,
            a.target_label,
            a.detail
        )
        .execute(self.pool)
        .await?;
        Ok(id)
    }

    pub async fn audit(
        &self,
        f: &AuditFilter,
        limit: i64,
        offset: i64,
    ) -> DbResult<Page<AuditEntry>> {
        let q = f.q.as_deref().map(str::trim).filter(|q| !q.is_empty());
        let pattern = q.map(like);
        let rows = sqlx::query!(
            r#"SELECT id, actor_id, actor_email, action, target_kind, target_id, target_label,
                      detail, created_at, count(*) OVER () AS "total!"
               FROM admin_audit
               WHERE ($1::text IS NULL OR actor_email ILIKE $1 OR target_label ILIKE $1
                      OR action ILIKE $1 OR target_id = $2)
                 AND ($3::text IS NULL OR action = $3)
                 AND ($4::text IS NULL OR target_kind = $4)
                 AND ($5::text IS NULL OR target_id = $5)
                 AND ($6::timestamptz IS NULL OR created_at >= $6)
                 AND ($7::timestamptz IS NULL OR created_at < $7)
               ORDER BY created_at DESC
               LIMIT $8 OFFSET $9"#,
            pattern,
            q,
            f.action,
            f.target_kind,
            f.target_id,
            f.since,
            f.until,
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
                .map(|r| AuditEntry {
                    id: r.id,
                    actor_id: r.actor_id,
                    actor_email: r.actor_email,
                    action: r.action,
                    target_kind: r.target_kind,
                    target_id: r.target_id,
                    target_label: r.target_label,
                    detail: r.detail,
                    created_at: r.created_at,
                })
                .collect(),
        })
    }

    /// The distinct actions in the log, for the filter menu.
    pub async fn audit_actions(&self) -> DbResult<Vec<String>> {
        Ok(
            sqlx::query_scalar!("SELECT DISTINCT action FROM admin_audit ORDER BY action")
                .fetch_all(self.pool)
                .await?,
        )
    }
}
