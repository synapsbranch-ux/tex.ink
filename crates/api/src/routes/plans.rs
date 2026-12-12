use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use serde::Serialize;
use texink_contracts::ApiError;
use texink_db::plans::PlanLimits;
use utoipa::ToSchema;

use crate::ApiContext;

pub fn router() -> Router<ApiContext> {
    Router::new().route("/plans", get(list_plans))
}

/// A plan as shown on pricing pages. `null` limits are unlimited. Team
/// values are per seat.
#[derive(Debug, Serialize, ToSchema)]
pub struct PlanInfo {
    pub plan: String,
    pub display_name: String,
    pub per_seat: bool,
    pub price_monthly_cents: i32,
    /// Monthly price when billed annually.
    pub price_annual_monthly_cents: i32,
    pub max_projects: Option<i32>,
    pub compile_timeout_secs: i32,
    pub concurrent_compiles: i32,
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

impl From<PlanLimits> for PlanInfo {
    fn from(p: PlanLimits) -> Self {
        Self {
            plan: p.plan,
            display_name: p.display_name,
            per_seat: p.per_seat,
            price_monthly_cents: p.price_monthly_cents,
            price_annual_monthly_cents: p.price_annual_monthly_cents,
            max_projects: p.max_projects,
            compile_timeout_secs: p.compile_timeout_secs,
            concurrent_compiles: p.concurrent_compiles,
            collaborators_per_project: p.collaborators_per_project,
            history_days: p.history_days,
            storage_bytes: p.storage_bytes,
            storage_bytes_per_seat: p.storage_bytes_per_seat,
            ai_credits_monthly: p.ai_credits_monthly,
            images_monthly: p.images_monthly,
            personal_access_tokens: p.personal_access_tokens,
            mcp_write: p.mcp_write,
            github_sync: p.github_sync,
            zotero: p.zotero,
            team_features: p.team_features,
        }
    }
}

/// Public plans in price order. No sign-in needed: the pricing pages read it.
#[utoipa::path(get, path = "/api/v1/plans", tag = "plans",
    responses((status = 200, body = Vec<PlanInfo>)))]
pub async fn list_plans(State(ctx): State<ApiContext>) -> Result<Json<Vec<PlanInfo>>, ApiError> {
    let plans = ctx.db.plans().list_public().await?;
    Ok(Json(plans.into_iter().map(PlanInfo::from).collect()))
}
