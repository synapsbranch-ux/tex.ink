use sqlx::PgPool;

use crate::{DbError, DbResult};

/// One row of `plan_limits`. `None` means unlimited.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanLimits {
    pub plan: String,
    pub display_name: String,
    pub custom: bool,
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

pub struct Plans<'a> {
    pub(crate) pool: &'a PgPool,
}

impl Plans<'_> {
    pub async fn get(&self, plan: &str) -> DbResult<PlanLimits> {
        sqlx::query_as!(PlanLimits, "SELECT plan, display_name, custom, per_seat, price_monthly_cents, price_annual_monthly_cents, max_projects, compile_timeout_secs, concurrent_compiles, compile_weight, collaborators_per_project, history_days, storage_bytes, storage_bytes_per_seat, ai_credits_monthly, images_monthly, personal_access_tokens, mcp_write, github_sync, zotero, team_features FROM plan_limits WHERE plan = $1", plan)
            .fetch_optional(self.pool)
            .await?
            .ok_or(DbError::NotFound("plan"))
    }

    /// Standard (non-custom) plans in price order, for pricing pages.
    pub async fn list_public(&self) -> DbResult<Vec<PlanLimits>> {
        Ok(sqlx::query_as!(PlanLimits, "SELECT plan, display_name, custom, per_seat, price_monthly_cents, price_annual_monthly_cents, max_projects, compile_timeout_secs, concurrent_compiles, compile_weight, collaborators_per_project, history_days, storage_bytes, storage_bytes_per_seat, ai_credits_monthly, images_monthly, personal_access_tokens, mcp_write, github_sync, zotero, team_features FROM plan_limits WHERE NOT custom ORDER BY price_monthly_cents")
            .fetch_all(self.pool)
            .await?)
    }

    /// Every plan, custom contract plans included.
    pub async fn list_all(&self) -> DbResult<Vec<PlanLimits>> {
        Ok(sqlx::query_as!(PlanLimits, "SELECT plan, display_name, custom, per_seat, price_monthly_cents, price_annual_monthly_cents, max_projects, compile_timeout_secs, concurrent_compiles, compile_weight, collaborators_per_project, history_days, storage_bytes, storage_bytes_per_seat, ai_credits_monthly, images_monthly, personal_access_tokens, mcp_write, github_sync, zotero, team_features FROM plan_limits ORDER BY price_monthly_cents")
            .fetch_all(self.pool)
            .await?)
    }
}
