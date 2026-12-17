//! Lifetime deals: one payment for a plan that lasts the life of the
//! product. Solo is for a personal account, Duo and Team for a team
//! workspace. Licences stack on one workspace (at most 10 seats), upgrade by
//! paying the difference, and can be refunded in full by the buyer for
//! `billing.lifetime_refund_days` days.

use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use texink_contracts::{ApiError, ErrorCode};
use texink_db::lifetime::{LifetimeLicense, LifetimeRow, NewLicense};
use texink_db::notifications::{Kind, New};
use texink_entitlements::{LIFETIME_MAX_SEATS, LifetimeTier, PlanSource};
use time::{Duration, OffsetDateTime};
use utoipa::ToSchema;
use uuid::Uuid;

use super::billing::RedirectUrl;
use crate::billing::{BillingService, META_KIND};
use crate::{ApiContext, CurrentUser};

/// `texink_kind` of lifetime Checkout sessions.
pub const KIND_LIFETIME: &str = "lifetime";
const META_LICENSE: &str = "texink_license";

pub fn router() -> Router<ApiContext> {
    Router::new()
        .route("/lifetime/offer", get(get_offer))
        .route("/me/lifetime", get(my_licenses))
        .route("/me/lifetime/checkout", post(lifetime_checkout))
        .route("/me/lifetime/{id}/refund", post(refund_license))
}

// --- the offer ------------------------------------------------------------------

/// One lifetime tier as shown on pricing pages.
#[derive(Debug, Serialize, ToSchema)]
pub struct LifetimeTierInfo {
    pub tier: LifetimeTier,
    pub name: String,
    /// One-time price in cents.
    pub price_cents: i32,
    /// People the licence covers.
    pub seats: i32,
    /// Storage for the workspace.
    pub storage_bytes: i64,
    /// AI credits each month, per seat.
    pub ai_credits_monthly: i32,
    /// AI images each month, per seat.
    pub images_monthly: i32,
    pub compile_timeout_secs: i32,
    pub team_features: bool,
    pub priority_support: bool,
    /// Bought for a team workspace (Duo, Team) rather than a personal one.
    pub for_teams: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct LifetimeOffer {
    /// Licences can be bought now (payments set up, offer open, not sold out).
    pub available: bool,
    pub currency: String,
    /// Most licences sold; 0 when the offer is closed.
    pub cap: i64,
    pub remaining: i64,
    /// Days a licence can be refunded in full.
    pub refund_days: u32,
    /// Most seats one workspace can stack.
    pub max_seats: i32,
    pub tiers: Vec<LifetimeTierInfo>,
}

pub async fn tier_info(ctx: &ApiContext, tier: LifetimeTier) -> Result<LifetimeTierInfo, ApiError> {
    let plan = ctx.db.plans().get(tier.plan()).await?;
    Ok(LifetimeTierInfo {
        tier,
        name: tier.name().to_owned(),
        price_cents: tier.price_cents(),
        seats: tier.seats(),
        storage_bytes: plan.storage_bytes,
        ai_credits_monthly: plan.ai_credits_monthly,
        images_monthly: plan.images_monthly,
        compile_timeout_secs: plan.compile_timeout_secs,
        team_features: plan.team_features,
        priority_support: tier == LifetimeTier::Team,
        for_teams: tier.for_teams(),
    })
}

/// The lifetime offer: tiers, prices and how many licences are left. Public.
#[utoipa::path(get, path = "/api/v1/lifetime/offer", tag = "billing",
    responses((status = 200, body = LifetimeOffer)))]
pub async fn get_offer(State(ctx): State<ApiContext>) -> Result<Json<LifetimeOffer>, ApiError> {
    let (cap, refund_days, currency) = match ctx.billing.as_ref() {
        Some(b) => (b.lifetime_cap, b.lifetime_refund_days, b.currency.clone()),
        None => (0, 60, "usd".to_owned()),
    };
    let sold = ctx.db.lifetime().sold_count().await?;
    let remaining = (cap - sold).max(0);
    let mut tiers = Vec::new();
    for tier in LifetimeTier::ALL {
        tiers.push(tier_info(&ctx, tier).await?);
    }
    Ok(Json(LifetimeOffer {
        available: ctx.billing.is_some() && remaining > 0,
        currency,
        cap,
        remaining,
        refund_days,
        max_seats: LIFETIME_MAX_SEATS,
        tiers,
    }))
}

// --- the caller's licences ------------------------------------------------------------

#[derive(Debug, Serialize, ToSchema)]
pub struct LifetimeLicenseView {
    pub id: Uuid,
    pub tier: LifetimeTier,
    pub tier_name: String,
    /// `active`, `upgraded`, `refunded` or `revoked`.
    pub status: String,
    /// `stripe` (bought) or `admin` (given by TexInk).
    pub source: String,
    pub seats: i32,
    pub workspace_id: Uuid,
    pub workspace_name: String,
    pub personal: bool,
    /// Paid for this licence, in cents (after an upgrade's credit).
    pub amount_cents: i32,
    /// Paid in total for this licence and the ones it replaced.
    pub total_paid_cents: i32,
    pub refunded_cents: i32,
    pub currency: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    /// Last day of the full refund.
    #[serde(with = "time::serde::rfc3339::option")]
    pub refundable_until: Option<OffsetDateTime>,
    /// The caller bought it and the refund window is open.
    pub can_refund: bool,
    /// Higher tiers the caller can upgrade it to.
    pub upgrades: Vec<LifetimeTier>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct MyLifetime {
    pub licenses: Vec<LifetimeLicenseView>,
}

fn tier_of(license: &LifetimeLicense) -> LifetimeTier {
    LifetimeTier::parse(&license.tier).unwrap_or(LifetimeTier::Solo)
}

pub fn refundable_until(license: &LifetimeLicense, refund_days: u32) -> Option<OffsetDateTime> {
    if license.source != "stripe" || license.stripe_payment_intent.is_none() {
        return None;
    }
    license
        .activated_at
        .map(|at| at + Duration::days(i64::from(refund_days)))
}

async fn view(
    ctx: &ApiContext,
    me: Uuid,
    row: LifetimeRow,
    admin_of: &[Uuid],
) -> LifetimeLicenseView {
    let l = row.license;
    let tier = tier_of(&l);
    let refund_days = ctx.billing.as_ref().map_or(60, |b| b.lifetime_refund_days);
    let until = refundable_until(&l, refund_days);
    let now = OffsetDateTime::now_utc();
    let can_manage = l.buyer_id == Some(me) || admin_of.contains(&l.workspace_id);
    let upgrades = if l.status == "active" && can_manage {
        LifetimeTier::ALL
            .into_iter()
            .filter(|t| *t > tier)
            .collect()
    } else {
        Vec::new()
    };
    LifetimeLicenseView {
        id: l.id,
        tier,
        tier_name: tier.name().to_owned(),
        seats: tier.seats(),
        workspace_id: l.workspace_id,
        workspace_name: row.workspace_name,
        personal: row.workspace_kind == "personal",
        amount_cents: l.amount_cents,
        total_paid_cents: l.amount_cents + l.credit_cents,
        refunded_cents: l.refunded_cents,
        currency: l.currency.clone(),
        created_at: l.activated_at.unwrap_or(l.created_at),
        refundable_until: until,
        can_refund: l.status == "active"
            && l.buyer_id == Some(me)
            && until.is_some_and(|u| u > now),
        upgrades,
        status: l.status,
        source: l.source,
    }
}

async fn my_views(ctx: &ApiContext, me: Uuid) -> Result<MyLifetime, ApiError> {
    let admin_of: Vec<Uuid> = ctx
        .db
        .workspaces()
        .for_user(me)
        .await?
        .into_iter()
        .filter(|w| w.admin)
        .map(|w| w.id)
        .collect();
    let mut licenses = Vec::new();
    for row in ctx.db.lifetime().for_user(me).await? {
        licenses.push(view(ctx, me, row, &admin_of).await);
    }
    Ok(MyLifetime { licenses })
}

/// The lifetime licences the caller bought or that cover their workspaces.
#[utoipa::path(get, path = "/api/v1/me/lifetime", tag = "billing", security(("bearer" = [])),
    responses((status = 200, body = MyLifetime)))]
pub async fn my_licenses(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<MyLifetime>, ApiError> {
    Ok(Json(my_views(&ctx, principal.user_id()).await?))
}

// --- buying -------------------------------------------------------------------------------

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct LifetimeCheckoutRequest {
    pub tier: LifetimeTier,
    /// The team the licence is for (Duo and Team). Solo always goes to the
    /// caller's personal account.
    pub team_id: Option<Uuid>,
    /// An active licence to upgrade: only the difference is paid, and the
    /// old licence ends when the new one starts.
    pub upgrade_from: Option<Uuid>,
}

fn service(ctx: &ApiContext) -> Result<&BillingService, ApiError> {
    ctx.billing.as_ref().ok_or_else(|| {
        ApiError::new(
            ErrorCode::Unavailable,
            "payments are not set up on this installation",
        )
    })
}

fn bad(message: &str) -> ApiError {
    ApiError::new(ErrorCode::BadRequest, message)
}

/// Seats the active licences of `workspace` give, leaving out `except`.
async fn seats_held(
    ctx: &ApiContext,
    workspace: Uuid,
    except: Option<Uuid>,
) -> Result<(i32, Vec<LifetimeLicense>), ApiError> {
    let active: Vec<LifetimeLicense> = ctx
        .db
        .lifetime()
        .active_for(workspace)
        .await?
        .into_iter()
        .filter(|l| Some(l.id) != except)
        .collect();
    Ok((active.iter().map(|l| tier_of(l).seats()).sum(), active))
}

/// Checks that `tier` may go on `workspace` (personal or team), on top of
/// what it holds. Shared with the admin console.
pub async fn check_placement(
    ctx: &ApiContext,
    workspace: Uuid,
    tier: LifetimeTier,
    except: Option<Uuid>,
) -> Result<(), ApiError> {
    let personal = ctx.db.teams().get(workspace).await.is_err();
    if personal && tier.for_teams() {
        return Err(bad(
            "Duo and Team licences are for a team: choose or create a team first",
        ));
    }
    if !personal && !tier.for_teams() {
        return Err(bad("Solo is for a personal account, not a team"));
    }
    let (seats, active) = seats_held(ctx, workspace, except).await?;
    if personal && !active.is_empty() {
        return Err(ApiError::new(
            ErrorCode::Conflict,
            "this account already has a lifetime licence",
        ));
    }
    if seats + tier.seats() > LIFETIME_MAX_SEATS {
        return Err(ApiError::new(
            ErrorCode::Conflict,
            format!("a workspace holds at most {LIFETIME_MAX_SEATS} lifetime seats"),
        ));
    }
    Ok(())
}

/// Starts Stripe Checkout for a lifetime licence (one payment).
#[utoipa::path(post, path = "/api/v1/me/lifetime/checkout", tag = "billing", security(("bearer" = [])),
    request_body = LifetimeCheckoutRequest,
    responses((status = 200, body = RedirectUrl), (status = 400, body = texink_contracts::ErrorBody),
        (status = 409, body = texink_contracts::ErrorBody), (status = 503, body = texink_contracts::ErrorBody)))]
pub async fn lifetime_checkout(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Json(body): Json<LifetimeCheckoutRequest>,
) -> Result<Json<RedirectUrl>, ApiError> {
    super::billing::require_session(&principal)?;
    let b = service(&ctx)?;
    let me = principal.user_id();
    ctx.limits.check(
        crate::ratelimit::Bucket::TokenAdmin,
        &format!("billing:{me}"),
    )?;
    let tier = body.tier;

    // The licence being upgraded, if any.
    let old = match body.upgrade_from {
        Some(id) => {
            let old = ctx
                .db
                .lifetime()
                .get(id)
                .await
                .map_err(|_| ApiError::not_found("licence"))?;
            let manages = old.buyer_id == Some(me)
                || ctx
                    .db
                    .teams()
                    .role_of(old.workspace_id, me)
                    .await?
                    .is_some_and(|r| r == texink_db::teams::TeamRole::Admin);
            if !manages {
                return Err(ApiError::not_found("licence"));
            }
            if old.status != "active" {
                return Err(ApiError::new(
                    ErrorCode::Conflict,
                    "only an active licence can be upgraded",
                ));
            }
            if tier <= tier_of(&old) {
                return Err(bad("choose a higher tier to upgrade to"));
            }
            Some(old)
        }
        None => None,
    };

    let workspace = match (tier.for_teams(), body.team_id, &old) {
        (true, Some(team), _) => {
            let role = ctx.db.teams().role_of(team, me).await?;
            if role != Some(texink_db::teams::TeamRole::Admin) {
                return Err(ApiError::new(
                    ErrorCode::Forbidden,
                    "only team admins can buy a licence for the team",
                ));
            }
            team
        }
        // Upgrading a team licence keeps it on its team.
        (true, None, Some(old)) if ctx.db.teams().get(old.workspace_id).await.is_ok() => {
            old.workspace_id
        }
        (true, None, _) => return Err(bad("choose the team this licence is for")),
        (false, Some(_), _) => return Err(bad("Solo is for a personal account, not a team")),
        (false, None, _) => ctx.db.users().personal_workspace(me).await?,
    };
    // An upgrade that moves to another workspace frees its seats there.
    let except = old
        .as_ref()
        .filter(|o| o.workspace_id == workspace)
        .map(|o| o.id);
    check_placement(&ctx, workspace, tier, except).await?;

    if b.lifetime_cap <= 0 {
        return Err(ApiError::new(
            ErrorCode::Conflict,
            "the lifetime offer is closed",
        ));
    }
    if old.is_none() && ctx.db.lifetime().sold_count().await? >= b.lifetime_cap {
        return Err(ApiError::new(
            ErrorCode::Conflict,
            "all lifetime licences are sold",
        ));
    }

    let credit = old.as_ref().map_or(0, |o| o.amount_cents + o.credit_cents);
    let amount = tier.price_cents() - credit;
    if amount <= 0 {
        return Err(bad("nothing to pay for this upgrade"));
    }
    let license = ctx
        .db
        .lifetime()
        .create(NewLicense {
            workspace_id: workspace,
            buyer_id: Some(me),
            tier: tier.code(),
            source: "stripe",
            status: "pending",
            amount_cents: amount,
            credit_cents: credit,
            currency: &b.currency,
            upgraded_from: old.as_ref().map(|o| o.id),
            stripe_session_id: None,
            note: None,
            granted_by: None,
        })
        .await?;
    let reference = license.id.to_string();
    let name = format!("TexInk Lifetime {}", tier.name());
    let description = if old.is_some() {
        format!(
            "Upgrade to {}: {} seats, paid once. Your earlier payment counts.",
            tier.name(),
            tier.seats()
        )
    } else if tier.seats() == 1 {
        "Pro features for life, paid once. 60-day refund.".to_owned()
    } else {
        format!("{} seats for life, paid once. 60-day refund.", tier.seats())
    };
    let success = format!("{}/account/plan?lifetime=success", ctx.public_url);
    let cancel = format!("{}/account/plan", ctx.public_url);
    let session = b
        .stripe
        .create_checkout(&texink_billing::Checkout {
            amount: i64::from(amount),
            currency: &b.currency,
            name: &name,
            description: &description,
            success_url: &success,
            cancel_url: &cancel,
            customer_email: Some(principal.user.email.as_str()).filter(|e| !e.is_empty()),
            reference: &reference,
            metadata: &[(META_KIND, KIND_LIFETIME), (META_LICENSE, &reference)],
        })
        .await
        .map_err(stripe_error)?;
    ctx.db
        .lifetime()
        .set_session(license.id, &session.id)
        .await?;
    let url = session
        .url
        .ok_or_else(|| ApiError::internal("Stripe returned no Checkout URL"))?;
    Ok(Json(RedirectUrl { url }))
}

fn stripe_error(error: texink_billing::StripeError) -> ApiError {
    tracing::warn!(%error, "Stripe call failed");
    ApiError::new(
        ErrorCode::Unavailable,
        "the payment service could not be reached; try again in a moment",
    )
}

/// Refunds a licence the caller bought, in full, within the refund window.
#[utoipa::path(post, path = "/api/v1/me/lifetime/{id}/refund", tag = "billing", security(("bearer" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, body = MyLifetime), (status = 404, body = texink_contracts::ErrorBody),
        (status = 409, body = texink_contracts::ErrorBody)))]
pub async fn refund_license(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<MyLifetime>, ApiError> {
    super::billing::require_session(&principal)?;
    let b = service(&ctx)?;
    let me = principal.user_id();
    let license = ctx
        .db
        .lifetime()
        .get(id)
        .await
        .ok()
        .filter(|l| l.buyer_id == Some(me))
        .ok_or_else(|| ApiError::not_found("licence"))?;
    if license.status != "active" {
        return Err(ApiError::new(
            ErrorCode::Conflict,
            "this licence is not active",
        ));
    }
    let open = refundable_until(&license, b.lifetime_refund_days)
        .is_some_and(|u| u > OffsetDateTime::now_utc());
    if !open {
        return Err(ApiError::new(
            ErrorCode::Conflict,
            format!(
                "the {}-day refund window has closed; write to support",
                b.lifetime_refund_days
            ),
        ));
    }
    refund(&ctx, b, &license, None, "refunded by the buyer").await?;
    Ok(Json(my_views(&ctx, me).await?))
}

/// Pays back `amount` cents (all when `None`) of a licence on Stripe and
/// ends it as refunded. Shared with the admin console.
pub async fn refund(
    ctx: &ApiContext,
    b: &BillingService,
    license: &LifetimeLicense,
    amount: Option<i32>,
    reason: &str,
) -> Result<LifetimeLicense, ApiError> {
    let paid = license.amount_cents - license.refunded_cents;
    let amount = amount.unwrap_or(paid).clamp(0, paid);
    if amount > 0 {
        let intent = license
            .stripe_payment_intent
            .as_deref()
            .ok_or_else(|| ApiError::new(ErrorCode::Conflict, "no payment to refund"))?;
        b.stripe
            .refund_amount(
                intent,
                Some(i64::from(amount)),
                &format!("{}-{amount}", license.id),
            )
            .await
            .map_err(stripe_error)?;
    }
    let ended = ctx
        .db
        .lifetime()
        .end(license.id, "refunded", reason, amount)
        .await?;
    notify(
        ctx,
        ended.workspace_id,
        "Your lifetime licence was refunded",
        "The money goes back to your card within a few days. Your projects are all still here.",
    )
    .await;
    Ok(ended)
}

// --- Stripe events ------------------------------------------------------------------------

/// Stripe events about lifetime licences: paid and expired checkouts, and
/// refunds made on Stripe's dashboard. Unknown payments are ignored.
pub async fn handle_stripe_event(
    ctx: &ApiContext,
    kind: &str,
    object: &serde_json::Value,
) -> Result<(), texink_db::DbError> {
    let session = object["id"].as_str().unwrap_or_default();
    match kind {
        "checkout.session.completed" | "checkout.session.async_payment_succeeded"
            if object["payment_status"] == "paid" =>
        {
            let intent = object["payment_intent"].as_str().unwrap_or_default();
            if let Some(license) = ctx.db.lifetime().activate(session, intent).await? {
                let tier = tier_of(&license);
                tracing::info!(license = %license.id, tier = tier.code(), "lifetime licence active");
                if ctx.db.teams().get(license.workspace_id).await.is_ok()
                    && let Err(error) = ctx
                        .db
                        .teams()
                        .record(
                            license.workspace_id,
                            license.buyer_id,
                            "subscription_changed",
                            None,
                            None,
                            Some(&format!("lifetime {}, {} seats", tier.code(), tier.seats())),
                        )
                        .await
                {
                    tracing::warn!(%error, "could not record the lifetime licence");
                }
                notify(
                    ctx,
                    license.workspace_id,
                    &format!("Welcome to Lifetime {}", tier.name()),
                    "Your licence is active for the life of TexInk. No more bills.",
                )
                .await;
            }
            Ok(())
        }
        "checkout.session.expired" => ctx.db.lifetime().expire_pending(session).await,
        "charge.refunded" => {
            let (Some(intent), Some(refunded)) = (
                object["payment_intent"].as_str(),
                object["amount_refunded"].as_i64(),
            ) else {
                return Ok(());
            };
            let refunded = i32::try_from(refunded).unwrap_or(i32::MAX);
            ctx.db.lifetime().record_refund(intent, refunded).await?;
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Whether a Stripe event belongs to lifetime licences.
pub fn is_lifetime_event(object: &serde_json::Value) -> bool {
    object["metadata"][META_KIND] == KIND_LIFETIME
}

async fn notify(ctx: &ApiContext, workspace: Uuid, title: &str, body: &str) {
    let contacts = match ctx.db.billing().billing_contacts(workspace).await {
        Ok(c) => c,
        Err(error) => {
            tracing::warn!(%error, "no billing contacts");
            return;
        }
    };
    for user in contacts {
        if let Err(error) = ctx
            .db
            .notifications()
            .create(New {
                user_id: user,
                kind: Kind::Billing,
                project_id: None,
                actor_id: None,
                title,
                body,
                url: "/account/plan",
            })
            .await
        {
            tracing::warn!(%error, "could not notify about a lifetime licence");
        }
    }
}

// --- seats ------------------------------------------------------------------------------

/// Refuses to add someone to a team whose plan comes from lifetime
/// licences once its seats are taken (members and open invitations).
pub(crate) async fn check_team_seats(
    ctx: &ApiContext,
    team: Uuid,
    counting_invitations: bool,
) -> Result<(), ApiError> {
    let e = texink_entitlements::resolve_for_workspace(&ctx.db, team).await?;
    if !matches!(e.source, PlanSource::Lifetime { .. }) {
        return Ok(());
    }
    let members = ctx.db.teams().member_count(team).await?;
    let invited = if counting_invitations {
        i64::try_from(ctx.db.teams().invitations(team).await?.len()).unwrap_or(i64::MAX)
    } else {
        0
    };
    if members + invited >= i64::from(e.seats) {
        return Err(ApiError::limit(
            ErrorCode::LimitReached,
            "seats",
            format!(
                "the team's lifetime licence covers {} people; add a licence for more seats",
                e.seats
            ),
        ));
    }
    Ok(())
}
