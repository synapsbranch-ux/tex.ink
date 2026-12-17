//! The customer's side of customer relations: email choices (also from a
//! link, signed out), the NPS question, and cancelling a plan with a
//! reason and, sometimes, an offer to stay.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use texink_contracts::{ApiError, ErrorCode};
use texink_db::crm::{CANCEL_REASONS, EmailPreferences, NewCancelFeedback};
use time::OffsetDateTime;
use utoipa::ToSchema;

use crate::routes::billing::{BillingInfo, billing_info, require_session};
use crate::{ApiContext, CurrentUser};

pub fn router() -> Router<ApiContext> {
    Router::new()
        .route(
            "/me/email-preferences",
            get(my_preferences).put(set_my_preferences),
        )
        .route(
            "/email/preferences/{token}",
            get(link_preferences).put(set_link_preferences),
        )
        .route("/email/unsubscribe/{token}", post(one_click_unsubscribe))
        .route("/me/nps", get(nps_status).post(answer_nps))
        .route("/me/billing/retention", get(retention))
        .route("/me/billing/cancel", post(cancel))
        .route("/me/billing/resume", post(resume))
}

fn bad(message: &str) -> ApiError {
    ApiError::new(ErrorCode::BadRequest, message)
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct EmailPreferencesChange {
    /// Product news and offers.
    pub product_news: Option<bool>,
    /// Getting-started tips.
    pub tips: Option<bool>,
}

/// The caller's email choices.
#[utoipa::path(get, operation_id = "crm_my_preferences", path = "/api/v1/me/email-preferences", tag = "crm", security(("bearer" = [])),
    responses((status = 200, body = EmailPreferences)))]
pub async fn my_preferences(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<EmailPreferences>, ApiError> {
    Ok(Json(ctx.db.crm().preferences(principal.user_id()).await?))
}

#[utoipa::path(put, operation_id = "crm_set_my_preferences", path = "/api/v1/me/email-preferences", tag = "crm", security(("bearer" = [])),
    request_body = EmailPreferencesChange, responses((status = 200, body = EmailPreferences)))]
pub async fn set_my_preferences(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Json(input): Json<EmailPreferencesChange>,
) -> Result<Json<EmailPreferences>, ApiError> {
    principal.require_write()?;
    Ok(Json(
        ctx.db
            .crm()
            .set_preferences(principal.user_id(), input.product_news, input.tips)
            .await?,
    ))
}

/// Email choices reached from a link in an email.
#[derive(Debug, Serialize, ToSchema)]
pub struct LinkPreferences {
    /// The address, partly hidden: `a…@example.org`.
    pub email: String,
    pub product_news: bool,
    pub tips: bool,
}

/// Hides most of the local part of an address.
fn masked(email: &str) -> String {
    match email.split_once('@') {
        Some((local, domain)) => {
            let first: String = local.chars().take(1).collect();
            format!("{first}…@{domain}")
        }
        None => "…".into(),
    }
}

fn checked_token(token: &str) -> Result<&str, ApiError> {
    if token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(token)
    } else {
        Err(ApiError::not_found("email link"))
    }
}

async fn by_token(ctx: &ApiContext, token: &str) -> Result<(EmailPreferences, String), ApiError> {
    ctx.db
        .crm()
        .by_token(checked_token(token)?)
        .await?
        .ok_or_else(|| ApiError::not_found("email link"))
}

#[utoipa::path(get, operation_id = "crm_link_preferences", path = "/api/v1/email/preferences/{token}", tag = "crm",
    params(("token" = String, Path)),
    responses((status = 200, body = LinkPreferences), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn link_preferences(
    State(ctx): State<ApiContext>,
    Path(token): Path<String>,
) -> Result<Json<LinkPreferences>, ApiError> {
    let (p, email) = by_token(&ctx, &token).await?;
    Ok(Json(LinkPreferences {
        email: masked(&email),
        product_news: p.product_news,
        tips: p.tips,
    }))
}

#[utoipa::path(put, operation_id = "crm_set_link_preferences", path = "/api/v1/email/preferences/{token}", tag = "crm",
    params(("token" = String, Path)), request_body = EmailPreferencesChange,
    responses((status = 200, body = LinkPreferences), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn set_link_preferences(
    State(ctx): State<ApiContext>,
    Path(token): Path<String>,
    Json(input): Json<EmailPreferencesChange>,
) -> Result<Json<LinkPreferences>, ApiError> {
    let (p, email) = by_token(&ctx, &token).await?;
    let p = ctx
        .db
        .crm()
        .set_preferences(p.user_id, input.product_news, input.tips)
        .await?;
    Ok(Json(LinkPreferences {
        email: masked(&email),
        product_news: p.product_news,
        tips: p.tips,
    }))
}

/// One-click unsubscribe from mail clients (RFC 8058): no more product
/// news.
#[utoipa::path(post, operation_id = "crm_one_click_unsubscribe", path = "/api/v1/email/unsubscribe/{token}", tag = "crm",
    params(("token" = String, Path)),
    responses((status = 204), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn one_click_unsubscribe(
    State(ctx): State<ApiContext>,
    Path(token): Path<String>,
) -> Result<StatusCode, ApiError> {
    let (p, _) = by_token(&ctx, &token).await?;
    ctx.db
        .crm()
        .set_preferences(p.user_id, Some(false), None)
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

// --- NPS ------------------------------------------------------------------------

#[derive(Debug, Serialize, ToSchema)]
pub struct NpsStatus {
    /// Show the question now.
    pub ask: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NpsAnswer {
    /// 0 to 10. Absent when the person closed the question.
    pub score: Option<i16>,
    pub comment: Option<String>,
}

/// Whether to ask the caller how likely they are to recommend TexInk.
#[utoipa::path(get, operation_id = "crm_nps_status", path = "/api/v1/me/nps", tag = "crm", security(("bearer" = [])),
    responses((status = 200, body = NpsStatus)))]
pub async fn nps_status(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<NpsStatus>, ApiError> {
    let ask = !principal.is_view_as() && ctx.db.crm().should_ask_nps(principal.user_id()).await?;
    Ok(Json(NpsStatus { ask }))
}

/// Answers the question, or closes it (it comes back in 90 days).
#[utoipa::path(post, operation_id = "crm_answer_nps", path = "/api/v1/me/nps", tag = "crm", security(("bearer" = [])),
    request_body = NpsAnswer, responses((status = 204), (status = 400, body = texink_contracts::ErrorBody)))]
pub async fn answer_nps(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Json(input): Json<NpsAnswer>,
) -> Result<StatusCode, ApiError> {
    principal.require_write()?;
    let crm = ctx.db.crm();
    match input.score {
        Some(score) if (0..=10).contains(&score) => {
            let comment = input
                .comment
                .as_deref()
                .map(str::trim)
                .filter(|c| !c.is_empty())
                .map(|c| c.chars().take(2_000).collect::<String>());
            crm.add_nps(principal.user_id(), score, comment.as_deref())
                .await?;
        }
        Some(_) => return Err(bad("score is 0 to 10")),
        None => crm.mark_nps_asked(principal.user_id()).await?,
    }
    Ok(StatusCode::NO_CONTENT)
}

// --- cancelling ---------------------------------------------------------------------

#[derive(Debug, Serialize, ToSchema)]
pub struct RetentionOptions {
    /// The caller has a live subscription they can cancel here.
    pub can_cancel: bool,
    /// Months a pause lasts; 0 when pausing is not offered.
    pub pause_months: u32,
    /// The discount offered to people for whom the price is the reason,
    /// as it reads (such as "30% off your next 3 months"); absent when
    /// none.
    pub discount: Option<String>,
    /// The reasons to choose from.
    pub reasons: Vec<String>,
}

/// What the cancel dialog can offer.
#[utoipa::path(get, operation_id = "crm_retention", path = "/api/v1/me/billing/retention", tag = "crm", security(("bearer" = [])),
    responses((status = 200, body = RetentionOptions)))]
pub async fn retention(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<RetentionOptions>, ApiError> {
    let workspace = ctx
        .db
        .users()
        .personal_workspace(principal.user_id())
        .await?;
    let can_cancel = ctx.billing.is_some()
        && ctx
            .db
            .crm()
            .live_stripe_subscription(workspace)
            .await?
            .is_some();
    let discount = (!ctx.crm.retention_coupon.trim().is_empty()).then(|| {
        let label = ctx.crm.retention_offer.trim();
        if label.is_empty() {
            "a discount on your next payments".to_owned()
        } else {
            label.to_owned()
        }
    });
    Ok(Json(RetentionOptions {
        can_cancel,
        pause_months: ctx.crm.pause_months,
        discount,
        reasons: CANCEL_REASONS.iter().map(|r| (*r).to_owned()).collect(),
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CancelRequest {
    /// One of the reasons from `/me/billing/retention`.
    pub reason: String,
    /// In the person's own words.
    pub detail: Option<String>,
    /// `cancel` (at the end of the period), `pause`, `discount` (take
    /// the offer) or `keep` (changed their mind).
    pub choice: String,
}

fn form(pairs: &[(&str, String)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), v.clone()))
        .collect()
}

/// Cancels the caller's plan at the end of the period, or takes the offer
/// to stay, and records why.
#[utoipa::path(post, operation_id = "crm_cancel", path = "/api/v1/me/billing/cancel", tag = "crm", security(("bearer" = [])),
    request_body = CancelRequest,
    responses((status = 200, body = BillingInfo), (status = 400, body = texink_contracts::ErrorBody),
        (status = 404, body = texink_contracts::ErrorBody), (status = 503, body = texink_contracts::ErrorBody)))]
pub async fn cancel(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Json(input): Json<CancelRequest>,
) -> Result<Json<BillingInfo>, ApiError> {
    require_session(&principal)?;
    principal.require_write()?;
    let reason = input.reason.as_str();
    if !CANCEL_REASONS.contains(&reason) {
        return Err(bad("choose one of the reasons"));
    }
    let detail = input
        .detail
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .map(|d| d.chars().take(2_000).collect::<String>());
    let offer = crate::crm::offer_for(&ctx.crm, reason);
    let choice = input.choice.as_str();
    match choice {
        "cancel" | "keep" => {}
        "pause" | "discount" if choice == offer => {}
        "pause" | "discount" => return Err(bad("that offer is not available")),
        _ => return Err(bad("choice is cancel, pause, discount or keep")),
    }
    let b = ctx.billing.as_ref().ok_or_else(|| {
        ApiError::new(
            ErrorCode::Unavailable,
            "paid plans are not set up on this installation",
        )
    })?;
    let workspace = ctx
        .db
        .users()
        .personal_workspace(principal.user_id())
        .await?;
    let subscription = ctx
        .db
        .crm()
        .live_stripe_subscription(workspace)
        .await?
        .ok_or_else(|| ApiError::not_found("subscription"))?;
    let stripe = &b.stripe;
    let update = match choice {
        "cancel" => {
            let mut f = form(&[
                ("cancel_at_period_end", "true".into()),
                (
                    "cancellation_details[feedback]",
                    crate::crm::stripe_feedback(reason).into(),
                ),
            ]);
            if let Some(d) = &detail {
                f.push(("cancellation_details[comment]".into(), d.clone()));
            }
            Some(f)
        }
        "pause" => {
            let months = i64::from(ctx.crm.pause_months.clamp(1, 12));
            let resumes = OffsetDateTime::now_utc().unix_timestamp() + months * 30 * 86_400;
            Some(form(&[
                ("pause_collection[behavior]", "void".into()),
                ("pause_collection[resumes_at]", resumes.to_string()),
            ]))
        }
        "discount" => Some(form(&[(
            "discounts[0][coupon]",
            ctx.crm.retention_coupon.trim().to_owned(),
        )])),
        _ => None,
    };
    if let Some(f) = update {
        let updated = stripe
            .update_subscription(&subscription, &f, None)
            .await
            .map_err(|error| {
                tracing::warn!(%error, "Stripe call failed");
                ApiError::new(
                    ErrorCode::Unavailable,
                    "the payment service could not be reached; try again in a moment",
                )
            })?;
        crate::finance::refresh_subscription(&ctx, b, &updated).await?;
    }
    let outcome = match choice {
        "cancel" => "canceled",
        "pause" => "paused",
        "discount" => "discounted",
        _ => "kept",
    };
    ctx.db
        .crm()
        .add_cancel_feedback(&NewCancelFeedback {
            user_id: principal.user_id(),
            workspace_id: workspace,
            subscription_id: Some(&subscription),
            reason,
            detail: detail.as_deref(),
            offer,
            outcome,
        })
        .await?;
    Ok(Json(billing_info(&ctx, workspace).await?))
}

/// Takes back a cancellation before the period ends.
#[utoipa::path(post, operation_id = "crm_resume", path = "/api/v1/me/billing/resume", tag = "crm", security(("bearer" = [])),
    responses((status = 200, body = BillingInfo), (status = 404, body = texink_contracts::ErrorBody),
        (status = 503, body = texink_contracts::ErrorBody)))]
pub async fn resume(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<BillingInfo>, ApiError> {
    require_session(&principal)?;
    principal.require_write()?;
    let b = ctx.billing.as_ref().ok_or_else(|| {
        ApiError::new(
            ErrorCode::Unavailable,
            "paid plans are not set up on this installation",
        )
    })?;
    let workspace = ctx
        .db
        .users()
        .personal_workspace(principal.user_id())
        .await?;
    let subscription = ctx
        .db
        .crm()
        .live_stripe_subscription(workspace)
        .await?
        .ok_or_else(|| ApiError::not_found("subscription"))?;
    let updated = b
        .stripe
        .update_subscription(
            &subscription,
            &form(&[("cancel_at_period_end", "false".into())]),
            None,
        )
        .await
        .map_err(|error| {
            tracing::warn!(%error, "Stripe call failed");
            ApiError::new(
                ErrorCode::Unavailable,
                "the payment service could not be reached; try again in a moment",
            )
        })?;
    crate::finance::refresh_subscription(&ctx, b, &updated).await?;
    Ok(Json(billing_info(&ctx, workspace).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_masked() {
        assert_eq!(masked("ada@example.org"), "a…@example.org");
        assert_eq!(masked("nope"), "…");
    }

    #[test]
    fn tokens_are_checked_before_any_lookup() {
        assert!(checked_token(&"a".repeat(64)).is_ok());
        assert!(checked_token("short").is_err());
        assert!(checked_token(&"z".repeat(64)).is_err());
    }
}
