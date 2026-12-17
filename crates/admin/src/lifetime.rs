//! Lifetime licences in the admin console: sales figures, every licence,
//! a user's licences, and granting or revoking one by hand.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::json;
use texink_api::routes::lifetime::{check_placement, refundable_until};
use texink_api::{ApiContext, CurrentUser};
use texink_contracts::{ApiError, ErrorCode};
use texink_db::lifetime::{LifetimeRow, NewLicense};
use texink_entitlements::{Entitlements, LifetimeTier};
use time::OffsetDateTime;
use utoipa::{OpenApi, ToSchema};
use uuid::Uuid;

use super::{admin, bad, reason, record, workspace_label};

pub fn router() -> Router<ApiContext> {
    Router::new()
        .route("/admin/lifetime", get(lifetime_report))
        .route("/admin/users/{id}/lifetime", get(user_lifetime))
        .route("/admin/workspaces/{id}/lifetime", post(grant_lifetime))
        .route("/admin/lifetime/{id}/revoke", post(revoke_lifetime))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AdminLifetimeRow {
    pub id: Uuid,
    pub tier: LifetimeTier,
    /// `active`, `upgraded`, `refunded` or `revoked`.
    pub status: String,
    /// `stripe` (bought) or `admin` (granted).
    pub source: String,
    pub seats: i32,
    pub workspace_id: Uuid,
    pub workspace_name: String,
    pub personal: bool,
    pub buyer_id: Option<Uuid>,
    pub buyer_email: Option<String>,
    pub amount_cents: i32,
    pub credit_cents: i32,
    pub refunded_cents: i32,
    pub currency: String,
    pub note: Option<String>,
    pub end_reason: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    pub ended_at: Option<OffsetDateTime>,
    /// End of the buyer's full-refund window.
    #[serde(with = "time::serde::rfc3339::option")]
    pub refundable_until: Option<OffsetDateTime>,
}

fn refund_days(ctx: &ApiContext) -> u32 {
    ctx.billing.as_ref().map_or(60, |b| b.lifetime_refund_days)
}

fn row(ctx: &ApiContext, r: LifetimeRow) -> AdminLifetimeRow {
    let l = r.license;
    let tier = LifetimeTier::parse(&l.tier).unwrap_or(LifetimeTier::Solo);
    AdminLifetimeRow {
        refundable_until: refundable_until(&l, refund_days(ctx)),
        id: l.id,
        tier,
        seats: tier.seats(),
        workspace_id: l.workspace_id,
        workspace_name: r.workspace_name,
        personal: r.workspace_kind == "personal",
        buyer_id: l.buyer_id,
        buyer_email: r.buyer_email,
        amount_cents: l.amount_cents,
        credit_cents: l.credit_cents,
        refunded_cents: l.refunded_cents,
        currency: l.currency,
        note: l.note,
        end_reason: l.end_reason,
        created_at: l.activated_at.unwrap_or(l.created_at),
        ended_at: l.ended_at,
        status: l.status,
        source: l.source,
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AdminLifetimeReport {
    /// Licences bought and not refunded (counted against the cap).
    pub sold: i64,
    pub cap: i64,
    pub remaining: i64,
    /// Licences given by hand and still active.
    pub granted: i64,
    pub active: i64,
    pub refunded: i64,
    /// Money taken, before refunds, in cents.
    pub revenue_cents: i64,
    pub refunded_cents: i64,
    pub currency: String,
    /// The 500 most recent licences.
    pub licenses: Vec<AdminLifetimeRow>,
}

/// Lifetime deal sales and every licence.
#[utoipa::path(get, operation_id = "admin_lifetime_report", path = "/api/v1/admin/lifetime", tag = "admin",
    security(("bearer" = [])), responses((status = 200, body = AdminLifetimeReport)))]
pub async fn lifetime_report(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<AdminLifetimeReport>, ApiError> {
    admin(&principal)?;
    let totals = ctx.db.lifetime().totals().await?;
    let cap = ctx.billing.as_ref().map_or(0, |b| b.lifetime_cap);
    let sold = ctx.db.lifetime().sold_count().await?;
    let licenses = ctx
        .db
        .lifetime()
        .list(500)
        .await?
        .into_iter()
        .map(|r| row(&ctx, r))
        .collect();
    Ok(Json(AdminLifetimeReport {
        sold: totals.sold,
        cap,
        remaining: (cap - sold).max(0),
        granted: totals.granted,
        active: totals.active,
        refunded: totals.refunded,
        revenue_cents: totals.revenue_cents,
        refunded_cents: totals.refunded_cents,
        currency: ctx
            .billing
            .as_ref()
            .map_or_else(|| "usd".to_owned(), |b| b.currency.clone()),
        licenses,
    }))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct LifetimeTarget {
    pub id: Uuid,
    pub name: String,
    pub personal: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AdminUserLifetime {
    /// Where a licence can go: the personal account, then the teams the
    /// user runs.
    pub targets: Vec<LifetimeTarget>,
    pub licenses: Vec<AdminLifetimeRow>,
}

/// A user's lifetime licences and the workspaces one can be granted to.
#[utoipa::path(get, operation_id = "admin_user_lifetime", path = "/api/v1/admin/users/{id}/lifetime", tag = "admin",
    security(("bearer" = [])), params(("id" = Uuid, Path)),
    responses((status = 200, body = AdminUserLifetime), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn user_lifetime(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<AdminUserLifetime>, ApiError> {
    admin(&principal)?;
    ctx.db.admin().user(id).await?;
    let targets = ctx
        .db
        .workspaces()
        .for_user(id)
        .await?
        .into_iter()
        .filter(|w| w.admin)
        .map(|w| LifetimeTarget {
            id: w.id,
            name: if w.personal {
                "Personal account".to_owned()
            } else {
                w.name
            },
            personal: w.personal,
        })
        .collect();
    let licenses = ctx
        .db
        .lifetime()
        .for_user(id)
        .await?
        .into_iter()
        .map(|r| row(&ctx, r))
        .collect();
    Ok(Json(AdminUserLifetime { targets, licenses }))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct GrantLifetimeBody {
    pub tier: LifetimeTier,
    /// The person the licence is for (shown as its holder).
    pub user_id: Option<Uuid>,
    /// Why, for the audit log (partner deal, giveaway, support...).
    pub reason: String,
}

/// Gives a workspace a lifetime licence for free. Solo goes to a personal
/// account, Duo and Team to a team; seats stack up to 10.
#[utoipa::path(post, operation_id = "admin_grant_lifetime", path = "/api/v1/admin/workspaces/{id}/lifetime", tag = "admin",
    security(("bearer" = [])), params(("id" = Uuid, Path)), request_body = GrantLifetimeBody,
    responses((status = 201, body = Entitlements), (status = 400, body = texink_contracts::ErrorBody),
        (status = 409, body = texink_contracts::ErrorBody)))]
pub async fn grant_lifetime(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<GrantLifetimeBody>,
) -> Result<(StatusCode, Json<Entitlements>), ApiError> {
    admin(&principal)?;
    let why = reason(&body.reason)?;
    let label = workspace_label(&ctx, id).await?;
    check_placement(&ctx, id, body.tier, None).await?;
    let license = ctx
        .db
        .lifetime()
        .create(NewLicense {
            workspace_id: id,
            buyer_id: body.user_id,
            tier: body.tier.code(),
            source: "admin",
            status: "active",
            amount_cents: 0,
            credit_cents: 0,
            currency: "usd",
            upgraded_from: None,
            stripe_session_id: None,
            note: Some(&why),
            granted_by: Some(principal.user_id()),
        })
        .await?;
    record(
        &ctx,
        &principal,
        "lifetime.grant",
        "workspace",
        id,
        label,
        json!({ "license": license.id, "tier": body.tier.code(), "reason": why }),
    )
    .await?;
    Ok((
        StatusCode::CREATED,
        Json(texink_entitlements::resolve_for_workspace(&ctx.db, id).await?),
    ))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct RevokeLifetimeBody {
    pub reason: String,
    /// Cents to pay back on Stripe (e.g. prorated); nothing when absent.
    pub refund_cents: Option<i32>,
}

/// Ends a licence now (fraud, abuse, support), optionally paying part or
/// all of it back on Stripe.
#[utoipa::path(post, operation_id = "admin_revoke_lifetime", path = "/api/v1/admin/lifetime/{id}/revoke", tag = "admin",
    security(("bearer" = [])), params(("id" = Uuid, Path)), request_body = RevokeLifetimeBody,
    responses((status = 200, body = Entitlements), (status = 404, body = texink_contracts::ErrorBody),
        (status = 409, body = texink_contracts::ErrorBody)))]
pub async fn revoke_lifetime(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<RevokeLifetimeBody>,
) -> Result<Json<Entitlements>, ApiError> {
    admin(&principal)?;
    let why = reason(&body.reason)?;
    let license = ctx.db.lifetime().get(id).await?;
    if license.status != "active" {
        return Err(ApiError::new(
            ErrorCode::Conflict,
            "this licence is not active",
        ));
    }
    let refundable = license.amount_cents - license.refunded_cents;
    let refund = body.refund_cents.unwrap_or(0);
    if refund < 0 || refund > refundable {
        return Err(bad(format!(
            "the refund is 0 to {refundable} cents for this licence"
        )));
    }
    if refund > 0 {
        let (Some(b), Some(intent)) = (
            ctx.billing.as_ref(),
            license.stripe_payment_intent.as_deref(),
        ) else {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                "this licence has no Stripe payment to refund",
            ));
        };
        b.stripe
            .refund_amount(
                intent,
                Some(i64::from(refund)),
                &format!("{id}-revoke-{refund}"),
            )
            .await
            .map_err(|error| {
                tracing::warn!(%error, "Stripe refund failed");
                ApiError::new(
                    ErrorCode::Unavailable,
                    "Stripe could not be reached; nothing was changed",
                )
            })?;
    }
    let label = workspace_label(&ctx, license.workspace_id).await?;
    ctx.db.lifetime().end(id, "revoked", &why, refund).await?;
    record(
        &ctx,
        &principal,
        "lifetime.revoke",
        "workspace",
        license.workspace_id,
        label,
        json!({ "license": id, "tier": license.tier, "reason": why, "refund_cents": refund }),
    )
    .await?;
    Ok(Json(
        texink_entitlements::resolve_for_workspace(&ctx.db, license.workspace_id).await?,
    ))
}

#[derive(OpenApi)]
#[openapi(
    paths(lifetime_report, user_lifetime, grant_lifetime, revoke_lifetime),
    components(schemas(
        AdminLifetimeRow,
        AdminLifetimeReport,
        AdminUserLifetime,
        LifetimeTarget,
        GrantLifetimeBody,
        RevokeLifetimeBody,
    ))
)]
pub struct LifetimeDoc;
