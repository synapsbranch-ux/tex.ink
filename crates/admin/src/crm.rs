//! Customer relations in the console: segments, campaigns, the automatic
//! emails, feedback (NPS, why people cancel, feature requests) and a
//! customer's health and email history. Changes go to the audit log.

use axum::extract::{Path, Query, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::json;
use texink_api::crm::{Content, Kind, lifecycle_kind};
use texink_api::{ApiContext, CurrentUser};
use texink_contracts::ApiError;
use texink_db::admin::Page;
use texink_db::crm::{
    Campaign, CampaignDraft, CancelFeedback, EmailPreferences, Health, LIFECYCLE_KINDS, LabelCount,
    LifecycleTemplate, NpsMonth, NpsResponse, Segment, SegmentFilter, SegmentMember,
};
use texink_db::support::{SupportTicket, TicketFilter};
use time::OffsetDateTime;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::{PER_PAGE, admin, bad, csv_field, offset, record};

/// Longest subject and body of an email.
const MAX_SUBJECT: usize = 200;
const MAX_BODY: usize = 20_000;

pub fn router() -> Router<ApiContext> {
    Router::new()
        .route("/admin/segments", get(list_segments).post(create_segment))
        .route("/admin/segments/preview", post(preview_segment))
        .route("/admin/segments/export.csv", post(export_segment))
        .route(
            "/admin/segments/{id}",
            get(get_segment)
                .patch(change_segment)
                .delete(delete_segment),
        )
        .route(
            "/admin/campaigns",
            get(list_campaigns).post(create_campaign),
        )
        .route(
            "/admin/campaigns/{id}",
            get(get_campaign)
                .put(update_campaign)
                .delete(delete_campaign),
        )
        .route("/admin/campaigns/{id}/test", post(test_campaign))
        .route("/admin/campaigns/{id}/send", post(send_campaign))
        .route("/admin/campaigns/{id}/stop", post(stop_campaign))
        .route("/admin/lifecycle", get(list_lifecycle))
        .route("/admin/lifecycle/{kind}", patch(change_lifecycle))
        .route("/admin/lifecycle/{kind}/test", post(test_lifecycle))
        .route("/admin/feedback", get(feedback))
        .route("/admin/feedback/nps", get(nps_list))
        .route("/admin/feedback/cancellations", get(cancel_list))
        .route("/admin/users/{id}/crm", get(user_crm))
}

fn not_found(what: &'static str) -> ApiError {
    ApiError::not_found(what)
}

fn checked_filter(f: SegmentFilter) -> Result<SegmentFilter, ApiError> {
    for level in &f.health {
        if !["good", "watch", "risk"].contains(&level.as_str()) {
            return Err(bad("health levels are good, watch and risk"));
        }
    }
    if f.plans.len() > 50 || f.q.as_deref().is_some_and(|q| q.len() > 200) {
        return Err(bad("the filter is too long"));
    }
    Ok(f)
}

// --- segments ---------------------------------------------------------------------

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SegmentInput {
    pub name: String,
    #[serde(default)]
    pub filter: SegmentFilter,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SegmentChange {
    pub name: Option<String>,
    pub filter: Option<SegmentFilter>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SegmentPreviewInput {
    #[serde(default)]
    pub filter: SegmentFilter,
    pub page: Option<i64>,
}

/// Who a filter matches.
#[derive(Debug, Serialize, ToSchema)]
pub struct SegmentPreview {
    /// Of `members.total`, those a campaign would reach (they agreed to
    /// product news and have a verified address).
    pub reachable: i64,
    pub members: Page<SegmentMember>,
}

fn checked_name(name: &str) -> Result<String, ApiError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 120 {
        return Err(bad("give a name of 1 to 120 characters"));
    }
    Ok(name.to_owned())
}

#[utoipa::path(get, operation_id = "admin_segments", path = "/api/v1/admin/segments", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = Vec<Segment>)))]
pub async fn list_segments(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<Vec<Segment>>, ApiError> {
    admin(&principal)?;
    Ok(Json(ctx.db.crm().segments().await?))
}

#[utoipa::path(post, operation_id = "admin_create_segment", path = "/api/v1/admin/segments", tag = "admin", security(("bearer" = [])),
    request_body = SegmentInput, responses((status = 201, body = Segment), (status = 400, body = texink_contracts::ErrorBody)))]
pub async fn create_segment(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Json(input): Json<SegmentInput>,
) -> Result<(StatusCode, Json<Segment>), ApiError> {
    admin(&principal)?;
    let name = checked_name(&input.name)?;
    let filter = checked_filter(input.filter)?;
    let crm = ctx.db.crm();
    let id = crm
        .create_segment(&name, &filter, principal.user_id())
        .await?;
    record(
        &ctx,
        &principal,
        "segment.create",
        "segment",
        id,
        name,
        json!({ "filter": filter }),
    )
    .await?;
    let segment = crm.segment(id).await?.ok_or_else(|| not_found("segment"))?;
    Ok((StatusCode::CREATED, Json(segment)))
}

#[utoipa::path(get, operation_id = "admin_segment", path = "/api/v1/admin/segments/{id}", tag = "admin", security(("bearer" = [])),
    params(("id" = Uuid, Path)), responses((status = 200, body = Segment), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn get_segment(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<Segment>, ApiError> {
    admin(&principal)?;
    ctx.db
        .crm()
        .segment(id)
        .await?
        .map(Json)
        .ok_or_else(|| not_found("segment"))
}

#[utoipa::path(patch, operation_id = "admin_change_segment", path = "/api/v1/admin/segments/{id}", tag = "admin", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = SegmentChange,
    responses((status = 200, body = Segment), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn change_segment(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(input): Json<SegmentChange>,
) -> Result<Json<Segment>, ApiError> {
    admin(&principal)?;
    let name = input.name.as_deref().map(checked_name).transpose()?;
    let filter = input.filter.map(checked_filter).transpose()?;
    let crm = ctx.db.crm();
    if !crm
        .update_segment(id, name.as_deref(), filter.as_ref())
        .await?
    {
        return Err(not_found("segment"));
    }
    let segment = crm.segment(id).await?.ok_or_else(|| not_found("segment"))?;
    record(
        &ctx,
        &principal,
        "segment.edit",
        "segment",
        id,
        segment.name.clone(),
        json!({ "filter": segment.filter }),
    )
    .await?;
    Ok(Json(segment))
}

#[utoipa::path(delete, operation_id = "admin_delete_segment", path = "/api/v1/admin/segments/{id}", tag = "admin", security(("bearer" = [])),
    params(("id" = Uuid, Path)), responses((status = 204), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn delete_segment(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    admin(&principal)?;
    let crm = ctx.db.crm();
    let name = crm
        .segment(id)
        .await?
        .map(|s| s.name)
        .ok_or_else(|| not_found("segment"))?;
    crm.delete_segment(id).await?;
    record(
        &ctx,
        &principal,
        "segment.delete",
        "segment",
        id,
        name,
        json!({}),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The customers a filter matches, a page at a time.
#[utoipa::path(post, operation_id = "admin_preview_segment", path = "/api/v1/admin/segments/preview", tag = "admin", security(("bearer" = [])),
    request_body = SegmentPreviewInput, responses((status = 200, body = SegmentPreview)))]
pub async fn preview_segment(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Json(input): Json<SegmentPreviewInput>,
) -> Result<Json<SegmentPreview>, ApiError> {
    admin(&principal)?;
    let filter = checked_filter(input.filter)?;
    let crm = ctx.db.crm();
    let members = crm.members(&filter, PER_PAGE, offset(input.page)).await?;
    let (_, reachable) = crm.counts(&filter).await?;
    Ok(Json(SegmentPreview { reachable, members }))
}

/// Everyone a filter matches, as CSV.
#[utoipa::path(post, operation_id = "admin_export_segment", path = "/api/v1/admin/segments/export.csv", tag = "admin", security(("bearer" = [])),
    request_body = SegmentPreviewInput, responses((status = 200, content_type = "text/csv", body = String)))]
pub async fn export_segment(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Json(input): Json<SegmentPreviewInput>,
) -> Result<Response, ApiError> {
    admin(&principal)?;
    let filter = checked_filter(input.filter)?;
    let rows = ctx.db.crm().all_members(&filter).await?;
    record(
        &ctx,
        &principal,
        "segment.export",
        "segment",
        "",
        format!("{} customers", rows.len()),
        json!({ "filter": filter, "rows": rows.len() }),
    )
    .await?;
    let mut out = String::from(
        "email,name,plan,subscription,health,last_active,joined,product_news,country\n",
    );
    let date = |t: Option<OffsetDateTime>| t.map(|t| t.date().to_string()).unwrap_or_default();
    for m in rows {
        let cells = [
            m.email,
            m.display_name,
            m.plan,
            m.subscription_status.unwrap_or_default(),
            m.health_score.map(|s| s.to_string()).unwrap_or_default(),
            date(m.last_active_at),
            m.joined_at.date().to_string(),
            m.product_news.to_string(),
            m.country.unwrap_or_default(),
        ];
        out.push_str(
            &cells
                .iter()
                .map(|c| csv_field(c))
                .collect::<Vec<_>>()
                .join(","),
        );
        out.push('\n');
    }
    Ok((
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/csv; charset=utf-8"),
            ),
            (
                header::CONTENT_DISPOSITION,
                HeaderValue::from_static("attachment; filename=\"texink-segment.csv\""),
            ),
        ],
        out,
    )
        .into_response())
}

// --- campaigns ----------------------------------------------------------------------

fn checked_draft(d: CampaignDraft) -> Result<CampaignDraft, ApiError> {
    let name = checked_name(&d.name)?;
    let subject = d.subject.trim().to_owned();
    if subject.is_empty() || subject.chars().count() > MAX_SUBJECT {
        return Err(bad("write a subject of 1 to 200 characters"));
    }
    let body = d.body.trim().to_owned();
    if body.is_empty() || body.chars().count() > MAX_BODY {
        return Err(bad("write a message of 1 to 20,000 characters"));
    }
    let button = d.button.trim().to_owned();
    let path = d.path.trim().to_owned();
    if button.chars().count() > 60 || path.len() > 500 {
        return Err(bad("the button is too long"));
    }
    if !path.is_empty() && !path.starts_with('/') && !path.starts_with("https://") {
        return Err(bad(
            "the button leads to a path such as /projects, or an https address",
        ));
    }
    Ok(CampaignDraft {
        name,
        subject,
        body,
        button,
        path,
        segment_id: d.segment_id,
        filter: checked_filter(d.filter)?,
    })
}

#[utoipa::path(get, operation_id = "admin_campaigns", path = "/api/v1/admin/campaigns", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = Vec<Campaign>)))]
pub async fn list_campaigns(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<Vec<Campaign>>, ApiError> {
    admin(&principal)?;
    Ok(Json(ctx.db.crm().campaigns().await?))
}

#[utoipa::path(post, operation_id = "admin_create_campaign", path = "/api/v1/admin/campaigns", tag = "admin", security(("bearer" = [])),
    request_body = CampaignDraft, responses((status = 201, body = Campaign), (status = 400, body = texink_contracts::ErrorBody)))]
pub async fn create_campaign(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Json(input): Json<CampaignDraft>,
) -> Result<(StatusCode, Json<Campaign>), ApiError> {
    admin(&principal)?;
    let draft = checked_draft(input)?;
    let crm = ctx.db.crm();
    let id = crm.create_campaign(&draft, principal.user_id()).await?;
    let campaign = crm
        .campaign(id)
        .await?
        .ok_or_else(|| not_found("campaign"))?;
    Ok((StatusCode::CREATED, Json(campaign)))
}

/// A campaign, with how many it would reach now (drafts) or the results.
#[derive(Debug, Serialize, ToSchema)]
pub struct CampaignDetail {
    pub campaign: Campaign,
    /// For a draft: who matches and who would get it now.
    pub matching: i64,
    pub reachable: i64,
}

async fn the_filter(ctx: &ApiContext, c: &Campaign) -> Result<SegmentFilter, ApiError> {
    match c.segment_id {
        Some(id) if c.status == "draft" => Ok(ctx
            .db
            .crm()
            .segment(id)
            .await?
            .map(|s| s.filter)
            .unwrap_or_else(|| c.filter.0.clone())),
        _ => Ok(c.filter.0.clone()),
    }
}

#[utoipa::path(get, operation_id = "admin_campaign", path = "/api/v1/admin/campaigns/{id}", tag = "admin", security(("bearer" = [])),
    params(("id" = Uuid, Path)), responses((status = 200, body = CampaignDetail), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn get_campaign(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<CampaignDetail>, ApiError> {
    admin(&principal)?;
    let crm = ctx.db.crm();
    let campaign = crm
        .campaign(id)
        .await?
        .ok_or_else(|| not_found("campaign"))?;
    let filter = the_filter(&ctx, &campaign).await?;
    let (matching, reachable) = crm.counts(&filter).await?;
    Ok(Json(CampaignDetail {
        campaign,
        matching,
        reachable,
    }))
}

#[utoipa::path(put, operation_id = "admin_update_campaign", path = "/api/v1/admin/campaigns/{id}", tag = "admin", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = CampaignDraft,
    responses((status = 200, body = Campaign), (status = 400, body = texink_contracts::ErrorBody), (status = 409, body = texink_contracts::ErrorBody)))]
pub async fn update_campaign(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(input): Json<CampaignDraft>,
) -> Result<Json<Campaign>, ApiError> {
    admin(&principal)?;
    let draft = checked_draft(input)?;
    let crm = ctx.db.crm();
    if !crm.update_campaign(id, &draft).await? {
        return Err(ApiError::new(
            texink_contracts::ErrorCode::Conflict,
            "only drafts can be changed",
        ));
    }
    crm.campaign(id)
        .await?
        .map(Json)
        .ok_or_else(|| not_found("campaign"))
}

#[utoipa::path(delete, operation_id = "admin_delete_campaign", path = "/api/v1/admin/campaigns/{id}", tag = "admin", security(("bearer" = [])),
    params(("id" = Uuid, Path)), responses((status = 204), (status = 409, body = texink_contracts::ErrorBody)))]
pub async fn delete_campaign(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    admin(&principal)?;
    if !ctx.db.crm().delete_campaign(id).await? {
        return Err(ApiError::new(
            texink_contracts::ErrorCode::Conflict,
            "only drafts can be deleted",
        ));
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Sends the campaign to the operator only, marked as a test.
#[utoipa::path(post, operation_id = "admin_test_campaign", path = "/api/v1/admin/campaigns/{id}/test", tag = "admin", security(("bearer" = [])),
    params(("id" = Uuid, Path)), responses((status = 204), (status = 503, body = texink_contracts::ErrorBody)))]
pub async fn test_campaign(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    admin(&principal)?;
    let c = ctx
        .db
        .crm()
        .campaign(id)
        .await?
        .ok_or_else(|| not_found("campaign"))?;
    send_test(
        &ctx,
        &principal,
        &Content {
            subject: &c.subject,
            body: &c.body,
            button: &c.button,
            path: &c.path,
        },
        Kind::Marketing,
    )
    .await
}

async fn send_test(
    ctx: &ApiContext,
    principal: &texink_auth::Principal,
    content: &Content<'_>,
    kind: Kind,
) -> Result<StatusCode, ApiError> {
    texink_api::crm::send_test(
        ctx,
        &principal.user.email,
        &principal.user.display_name,
        principal.user_id(),
        content,
        kind,
    )
    .await
    .map_err(|e| {
        ApiError::new(
            texink_contracts::ErrorCode::Unavailable,
            format!("the test email was not sent: {e}"),
        )
    })?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SendCampaign {
    /// The number of recipients the operator saw; the send is refused if
    /// it changed in between.
    pub expected_recipients: i64,
}

/// Sends the campaign to everyone in it who agreed to product news. Can
/// not be undone; the queue drains a batch a minute.
#[utoipa::path(post, operation_id = "admin_send_campaign", path = "/api/v1/admin/campaigns/{id}/send", tag = "admin", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = SendCampaign,
    responses((status = 200, body = Campaign), (status = 409, body = texink_contracts::ErrorBody)))]
pub async fn send_campaign(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(input): Json<SendCampaign>,
) -> Result<Json<Campaign>, ApiError> {
    admin(&principal)?;
    let crm = ctx.db.crm();
    let campaign = crm
        .campaign(id)
        .await?
        .ok_or_else(|| not_found("campaign"))?;
    if campaign.status != "draft" {
        return Err(ApiError::new(
            texink_contracts::ErrorCode::Conflict,
            "this campaign was already sent",
        ));
    }
    let filter = the_filter(&ctx, &campaign).await?;
    let (_, reachable) = crm.counts(&filter).await?;
    if reachable != input.expected_recipients {
        return Err(ApiError::new(
            texink_contracts::ErrorCode::Conflict,
            format!("the campaign now reaches {reachable} people; check it again"),
        ));
    }
    if reachable == 0 {
        return Err(bad("nobody in this segment agreed to product news"));
    }
    let queued = crm
        .start_campaign(id, &filter)
        .await?
        .ok_or_else(|| ApiError::new(texink_contracts::ErrorCode::Conflict, "already sent"))?;
    record(
        &ctx,
        &principal,
        "campaign.send",
        "campaign",
        id,
        campaign.name.clone(),
        json!({ "recipients": queued, "subject": campaign.subject, "filter": filter }),
    )
    .await?;
    // The first batch goes now; the job sends the rest.
    let _ = texink_api::crm::send_campaigns(&ctx, texink_api::crm::CAMPAIGN_BATCH).await;
    crm.campaign(id)
        .await?
        .map(Json)
        .ok_or_else(|| not_found("campaign"))
}

/// Stops a campaign being sent: the emails not yet sent are skipped.
#[utoipa::path(post, operation_id = "admin_stop_campaign", path = "/api/v1/admin/campaigns/{id}/stop", tag = "admin", security(("bearer" = [])),
    params(("id" = Uuid, Path)), responses((status = 200, body = Campaign), (status = 409, body = texink_contracts::ErrorBody)))]
pub async fn stop_campaign(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<Campaign>, ApiError> {
    admin(&principal)?;
    let crm = ctx.db.crm();
    if !crm.cancel_campaign(id).await? {
        return Err(ApiError::new(
            texink_contracts::ErrorCode::Conflict,
            "this campaign is not being sent",
        ));
    }
    let campaign = crm
        .campaign(id)
        .await?
        .ok_or_else(|| not_found("campaign"))?;
    record(
        &ctx,
        &principal,
        "campaign.stop",
        "campaign",
        id,
        campaign.name.clone(),
        json!({ "sent": campaign.sent }),
    )
    .await?;
    Ok(Json(campaign))
}

// --- automatic emails ---------------------------------------------------------------

#[derive(Debug, Serialize, ToSchema)]
pub struct LifecycleList {
    /// Automatic emails are switched on for this installation.
    pub running: bool,
    pub templates: Vec<LifecycleTemplate>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct LifecycleChange {
    pub enabled: Option<bool>,
    pub subject: Option<String>,
    pub body: Option<String>,
    pub button: Option<String>,
    pub path: Option<String>,
}

fn checked_kind(kind: &str) -> Result<(), ApiError> {
    if LIFECYCLE_KINDS.contains(&kind) {
        Ok(())
    } else {
        Err(not_found("automatic email"))
    }
}

#[utoipa::path(get, operation_id = "admin_lifecycle", path = "/api/v1/admin/lifecycle", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = LifecycleList)))]
pub async fn list_lifecycle(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<LifecycleList>, ApiError> {
    admin(&principal)?;
    Ok(Json(LifecycleList {
        running: ctx.crm.lifecycle_emails,
        templates: ctx.db.crm().templates().await?,
    }))
}

#[utoipa::path(patch, operation_id = "admin_change_lifecycle", path = "/api/v1/admin/lifecycle/{kind}", tag = "admin", security(("bearer" = [])),
    params(("kind" = String, Path)), request_body = LifecycleChange,
    responses((status = 200, body = LifecycleTemplate), (status = 400, body = texink_contracts::ErrorBody)))]
pub async fn change_lifecycle(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(kind): Path<String>,
    Json(input): Json<LifecycleChange>,
) -> Result<Json<LifecycleTemplate>, ApiError> {
    admin(&principal)?;
    checked_kind(&kind)?;
    let trimmed = |v: &Option<String>| v.as_deref().map(str::trim).map(str::to_owned);
    let (subject, body, button, path) = (
        trimmed(&input.subject),
        trimmed(&input.body),
        trimmed(&input.button),
        trimmed(&input.path),
    );
    if subject
        .as_deref()
        .is_some_and(|s| s.is_empty() || s.chars().count() > MAX_SUBJECT)
    {
        return Err(bad("write a subject of 1 to 200 characters"));
    }
    if body
        .as_deref()
        .is_some_and(|b| b.is_empty() || b.chars().count() > MAX_BODY)
    {
        return Err(bad("write a message of 1 to 20,000 characters"));
    }
    if path
        .as_deref()
        .is_some_and(|p| !p.starts_with('/') && !p.starts_with("https://"))
    {
        return Err(bad(
            "the button leads to a path such as /projects, or an https address",
        ));
    }
    let crm = ctx.db.crm();
    crm.update_template(
        &kind,
        input.enabled,
        subject.as_deref(),
        body.as_deref(),
        button.as_deref(),
        path.as_deref(),
        principal.user_id(),
    )
    .await?;
    record(
        &ctx,
        &principal,
        "lifecycle.edit",
        "lifecycle",
        &kind,
        kind.clone(),
        json!({ "enabled": input.enabled, "subject": subject, "edited_body": body.is_some() }),
    )
    .await?;
    crm.template(&kind)
        .await?
        .map(Json)
        .ok_or_else(|| not_found("automatic email"))
}

#[utoipa::path(post, operation_id = "admin_test_lifecycle", path = "/api/v1/admin/lifecycle/{kind}/test", tag = "admin", security(("bearer" = [])),
    params(("kind" = String, Path)), responses((status = 204), (status = 503, body = texink_contracts::ErrorBody)))]
pub async fn test_lifecycle(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(kind): Path<String>,
) -> Result<StatusCode, ApiError> {
    admin(&principal)?;
    checked_kind(&kind)?;
    let t = ctx
        .db
        .crm()
        .template(&kind)
        .await?
        .ok_or_else(|| not_found("automatic email"))?;
    send_test(
        &ctx,
        &principal,
        &Content {
            subject: &t.subject,
            body: &t.body,
            button: &t.button,
            path: &t.path,
        },
        lifecycle_kind(&kind),
    )
    .await
}

// --- feedback -----------------------------------------------------------------------

/// NPS, why people cancel, and feature requests.
#[derive(Debug, Serialize, ToSchema)]
pub struct FeedbackOverview {
    /// NPS over the last 90 days (−100 to 100); absent without answers.
    pub nps: Option<i32>,
    pub nps_responses_90d: i64,
    pub promoters_90d: i64,
    pub passives_90d: i64,
    pub detractors_90d: i64,
    /// The last 12 months, oldest first.
    pub nps_months: Vec<NpsMonth>,
    pub recent_nps: Vec<NpsResponse>,
    /// Over the last 90 days.
    pub cancel_reasons: Vec<LabelCount>,
    pub cancel_outcomes: Vec<LabelCount>,
    pub recent_cancellations: Vec<CancelFeedback>,
    /// Support conversations filed as feature requests.
    pub feature_requests: Page<SupportTicket>,
}

/// NPS from promoters and detractors.
fn nps(promoters: i64, detractors: i64, total: i64) -> Option<i32> {
    if total == 0 {
        return None;
    }
    let value = ((promoters - detractors) * 100) as f64 / total as f64;
    Some(value.round() as i32)
}

#[utoipa::path(get, operation_id = "admin_feedback", path = "/api/v1/admin/feedback", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = FeedbackOverview)))]
pub async fn feedback(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<FeedbackOverview>, ApiError> {
    admin(&principal)?;
    let crm = ctx.db.crm();
    let months = crm.nps_months(12).await?;
    // The last three months of the series make the 90-day figure.
    let last3: Vec<&NpsMonth> = months.iter().rev().take(3).collect();
    let total: i64 = last3.iter().map(|m| m.responses).sum();
    let promoters: i64 = last3.iter().map(|m| m.promoters).sum();
    let detractors: i64 = last3.iter().map(|m| m.detractors).sum();
    let (cancel_reasons, cancel_outcomes) = crm.cancel_breakdown(90).await?;
    let feature_requests = ctx
        .db
        .support()
        .list(
            &TicketFilter {
                category: Some("feature".into()),
                ..TicketFilter::default()
            },
            20,
            0,
        )
        .await?;
    Ok(Json(FeedbackOverview {
        nps: nps(promoters, detractors, total),
        nps_responses_90d: total,
        promoters_90d: promoters,
        passives_90d: total - promoters - detractors,
        detractors_90d: detractors,
        recent_nps: crm.nps_responses(None, 10, 0).await?.items,
        nps_months: months,
        cancel_reasons,
        cancel_outcomes,
        recent_cancellations: crm.cancel_feedback(None, 10, 0).await?.items,
        feature_requests,
    }))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct FeedbackPage {
    pub page: Option<i64>,
}

#[utoipa::path(get, operation_id = "admin_nps_list", path = "/api/v1/admin/feedback/nps", tag = "admin", security(("bearer" = [])),
    params(FeedbackPage), responses((status = 200, body = Page<NpsResponse>)))]
pub async fn nps_list(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Query(q): Query<FeedbackPage>,
) -> Result<Json<Page<NpsResponse>>, ApiError> {
    admin(&principal)?;
    Ok(Json(
        ctx.db
            .crm()
            .nps_responses(None, PER_PAGE, offset(q.page))
            .await?,
    ))
}

#[utoipa::path(get, operation_id = "admin_cancel_list", path = "/api/v1/admin/feedback/cancellations", tag = "admin", security(("bearer" = [])),
    params(FeedbackPage), responses((status = 200, body = Page<CancelFeedback>)))]
pub async fn cancel_list(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Query(q): Query<FeedbackPage>,
) -> Result<Json<Page<CancelFeedback>>, ApiError> {
    admin(&principal)?;
    Ok(Json(
        ctx.db
            .crm()
            .cancel_feedback(None, PER_PAGE, offset(q.page))
            .await?,
    ))
}

// --- one customer -------------------------------------------------------------------

/// An email someone got.
#[derive(Debug, Serialize, ToSchema)]
pub struct SentEmail {
    /// An automatic email's kind, or `campaign:<name>`.
    pub kind: String,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub sent_at: OffsetDateTime,
}

/// A customer's relationship at a glance.
#[derive(Debug, Serialize, ToSchema)]
pub struct CustomerCrm {
    pub health: Option<Health>,
    pub email_preferences: EmailPreferences,
    pub emails: Vec<SentEmail>,
    pub nps: Vec<NpsResponse>,
    pub cancellations: Vec<CancelFeedback>,
}

#[utoipa::path(get, operation_id = "admin_user_crm", path = "/api/v1/admin/users/{id}/crm", tag = "admin", security(("bearer" = [])),
    params(("id" = Uuid, Path)), responses((status = 200, body = CustomerCrm)))]
pub async fn user_crm(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<CustomerCrm>, ApiError> {
    admin(&principal)?;
    ctx.db.users().by_id(id).await?;
    let crm = ctx.db.crm();
    Ok(Json(CustomerCrm {
        health: crm.health(id).await?,
        email_preferences: crm.preferences(id).await?,
        emails: crm
            .sends_of(id)
            .await?
            .into_iter()
            .map(|(kind, sent_at)| SentEmail { kind, sent_at })
            .collect(),
        nps: crm.nps_responses(Some(id), 20, 0).await?.items,
        cancellations: crm.cancel_feedback(Some(id), 20, 0).await?.items,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nps_is_promoters_minus_detractors() {
        assert_eq!(nps(0, 0, 0), None);
        assert_eq!(nps(5, 2, 10), Some(30));
        assert_eq!(nps(0, 3, 3), Some(-100));
    }

    #[test]
    fn bad_health_levels_are_refused() {
        let f = SegmentFilter {
            health: vec!["sick".into()],
            ..SegmentFilter::default()
        };
        assert!(checked_filter(f).is_err());
    }
}
