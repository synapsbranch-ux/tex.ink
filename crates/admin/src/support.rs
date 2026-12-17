//! Support desk for the console: the inbox of conversations, answers and
//! internal notes, status and assignment; notes operators keep on a
//! customer; and read-only "view as" sessions. Notes and view sessions go
//! to the admin audit log.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::json;
use texink_api::support::{self, MAX_BODY};
use texink_api::{ApiContext, CurrentUser};
use texink_contracts::ApiError;
use texink_db::admin::Page;
use texink_db::support::{
    CustomerNote, SupportCounts, SupportMessage, SupportTicket, TicketChange, TicketFilter,
    ViewSession,
};
use time::{Duration, OffsetDateTime};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::{PER_PAGE, admin, bad, offset, reason, record, workspace_label};

/// Longest a view session lasts, in minutes.
const MAX_VIEW_MINUTES: i64 = 60;

pub fn router() -> Router<ApiContext> {
    Router::new()
        .route("/admin/support/tickets", get(list_tickets))
        .route("/admin/support/counts", get(counts))
        .route(
            "/admin/support/tickets/{id}",
            get(get_ticket).patch(change_ticket),
        )
        .route("/admin/support/tickets/{id}/messages", post(answer))
        .route(
            "/admin/users/{id}/notes",
            get(user_notes).post(add_user_note),
        )
        .route(
            "/admin/workspaces/{id}/notes",
            get(workspace_notes).post(add_workspace_note),
        )
        .route("/admin/notes/{id}", patch(change_note).delete(delete_note))
        .route(
            "/admin/users/{id}/view-as",
            get(view_sessions).post(start_view),
        )
}

fn not_found() -> ApiError {
    ApiError::not_found("conversation")
}

/// What a conversation can be about.
pub(crate) const CATEGORIES: [&str; 4] = ["question", "bug", "feature", "billing"];

// --- inbox ------------------------------------------------------------------------

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SupportListQuery {
    /// `open`, `pending` or `closed`; all when absent.
    pub status: Option<String>,
    /// Subject, email, message text or `#number`.
    pub q: Option<String>,
    /// `me` for mine, `none` for nobody's.
    pub assignee: Option<String>,
    /// One customer's conversations.
    pub user: Option<Uuid>,
    /// `question`, `bug`, `feature` or `billing`.
    pub category: Option<String>,
    pub page: Option<i64>,
}

#[utoipa::path(get, operation_id = "admin_support_tickets", path = "/api/v1/admin/support/tickets", tag = "admin", security(("bearer" = [])),
    params(SupportListQuery),
    responses((status = 200, body = Page<SupportTicket>), (status = 403, body = texink_contracts::ErrorBody)))]
pub async fn list_tickets(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Query(q): Query<SupportListQuery>,
) -> Result<Json<Page<SupportTicket>>, ApiError> {
    admin(&principal)?;
    let status = q
        .status
        .filter(|s| ["open", "pending", "closed"].contains(&s.as_str()));
    let filter = TicketFilter {
        status,
        q: q.q,
        assignee: (q.assignee.as_deref() == Some("me")).then(|| principal.user_id()),
        unassigned: q.assignee.as_deref() == Some("none"),
        user_id: q.user,
        category: q.category.filter(|c| CATEGORIES.contains(&c.as_str())),
    };
    Ok(Json(
        ctx.db
            .support()
            .list(&filter, PER_PAGE, offset(q.page))
            .await?,
    ))
}

#[utoipa::path(get, operation_id = "admin_support_counts", path = "/api/v1/admin/support/counts", tag = "admin", security(("bearer" = [])),
    responses((status = 200, body = SupportCounts), (status = 403, body = texink_contracts::ErrorBody)))]
pub async fn counts(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<SupportCounts>, ApiError> {
    admin(&principal)?;
    Ok(Json(ctx.db.support().counts(principal.user_id()).await?))
}

/// Who wrote, as the console shows beside a conversation.
#[derive(Debug, Serialize, ToSchema)]
pub struct SupportCustomer {
    pub user_id: Uuid,
    pub display_name: String,
    pub email: String,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub joined_at: OffsetDateTime,
    pub banned: bool,
    /// The personal workspace, for billing links.
    pub workspace_id: Option<Uuid>,
    /// Their other conversations, newest first.
    pub other_tickets: Vec<SupportTicket>,
    /// Pinned notes about them.
    pub pinned_notes: Vec<CustomerNote>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AdminSupportTicket {
    pub ticket: SupportTicket,
    /// Where they were when they asked: page, project, browser.
    #[schema(value_type = Object)]
    pub context: serde_json::Value,
    /// Oldest first, internal notes included.
    pub messages: Vec<SupportMessage>,
    pub customer: Option<SupportCustomer>,
}

#[utoipa::path(get, operation_id = "admin_support_ticket", path = "/api/v1/admin/support/tickets/{id}", tag = "admin", security(("bearer" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, body = AdminSupportTicket), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn get_ticket(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<AdminSupportTicket>, ApiError> {
    admin(&principal)?;
    let support = ctx.db.support();
    let (ticket, context) = support.ticket(id).await?.ok_or_else(not_found)?;
    let messages = support.messages(id, true).await?;
    let customer = match ticket.user_id {
        Some(user_id) => match ctx.db.users().by_id(user_id).await {
            Ok(user) => {
                let others = support
                    .list(
                        &TicketFilter {
                            user_id: Some(user_id),
                            ..TicketFilter::default()
                        },
                        10,
                        0,
                    )
                    .await?
                    .items
                    .into_iter()
                    .filter(|t| t.id != id)
                    .collect();
                let pinned_notes = support
                    .notes(Some(user_id), None)
                    .await?
                    .into_iter()
                    .filter(|n| n.pinned)
                    .collect();
                let workspace_id = ctx.db.users().personal_workspace(user_id).await.ok();
                Some(SupportCustomer {
                    user_id,
                    display_name: user.display_name.clone(),
                    email: user.email.clone(),
                    joined_at: user.created_at,
                    banned: user.is_banned(),
                    workspace_id,
                    other_tickets: others,
                    pinned_notes,
                })
            }
            Err(_) => None,
        },
        None => None,
    };
    Ok(Json(AdminSupportTicket {
        ticket,
        context,
        messages,
        customer,
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SupportAnswer {
    pub body: String,
    /// An internal note: only operators see it and nothing is sent.
    #[serde(default)]
    pub internal: bool,
    /// Status after an answer: `pending` (default, waiting on the
    /// customer), `open` or `closed`.
    pub status: Option<String>,
}

/// Answers the customer (by email, and in the app when they have an
/// account) or adds an internal note.
#[utoipa::path(post, operation_id = "admin_support_answer", path = "/api/v1/admin/support/tickets/{id}/messages", tag = "admin", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = SupportAnswer,
    responses((status = 201, body = SupportMessage), (status = 400, body = texink_contracts::ErrorBody),
        (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn answer(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(input): Json<SupportAnswer>,
) -> Result<(StatusCode, Json<SupportMessage>), ApiError> {
    admin(&principal)?;
    let body = input.body.trim();
    if body.is_empty() || body.chars().count() > MAX_BODY {
        return Err(bad("write a message of 1 to 20,000 characters"));
    }
    let status = match input.status.as_deref() {
        None => None,
        Some(s @ ("open" | "pending" | "closed")) => Some(s),
        Some(_) => return Err(bad("status is open, pending or closed")),
    };
    let support = ctx.db.support();
    let (ticket, _) = support.ticket(id).await?.ok_or_else(not_found)?;
    let kind = if input.internal { "internal" } else { "admin" };
    let message = support
        .add_message(id, kind, Some(principal.user_id()), body, None, status)
        .await?
        .ok_or_else(|| ApiError::internal("the message was not saved"))?;
    if input.internal {
        if let Some(status) = status {
            support
                .change_ticket(
                    id,
                    &TicketChange {
                        status: Some(status.to_owned()),
                        ..TicketChange::default()
                    },
                )
                .await?;
        }
    } else {
        support::email_answer(
            &ctx,
            &ticket.email,
            &ticket.subject,
            ticket.number,
            id,
            ticket.user_id.is_some(),
            body,
        )
        .await;
        if let Some(user) = ticket.user_id {
            support::notify_answer(&ctx, user, principal.user_id(), id, &ticket.subject, body)
                .await;
        }
    }
    let saved = support
        .messages(id, true)
        .await?
        .into_iter()
        .find(|m| m.id == message)
        .ok_or_else(not_found)?;
    Ok((StatusCode::CREATED, Json(saved)))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SupportTicketChange {
    /// `open`, `pending` or `closed`.
    pub status: Option<String>,
    /// `low`, `normal`, `high` or `urgent`.
    pub priority: Option<String>,
    /// Gives the conversation to this operator.
    pub assignee_id: Option<Uuid>,
    /// Takes it off whoever had it.
    #[serde(default)]
    pub unassign: bool,
    /// `question`, `bug`, `feature` or `billing`.
    pub category: Option<String>,
}

#[utoipa::path(patch, operation_id = "admin_support_change", path = "/api/v1/admin/support/tickets/{id}", tag = "admin", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = SupportTicketChange,
    responses((status = 204), (status = 400, body = texink_contracts::ErrorBody),
        (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn change_ticket(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(input): Json<SupportTicketChange>,
) -> Result<StatusCode, ApiError> {
    admin(&principal)?;
    if let Some(s) = &input.status
        && !["open", "pending", "closed"].contains(&s.as_str())
    {
        return Err(bad("status is open, pending or closed"));
    }
    if let Some(p) = &input.priority
        && !["low", "normal", "high", "urgent"].contains(&p.as_str())
    {
        return Err(bad("priority is low, normal, high or urgent"));
    }
    if let Some(c) = &input.category
        && !CATEGORIES.contains(&c.as_str())
    {
        return Err(bad("category is question, bug, feature or billing"));
    }
    let assignee = if input.unassign {
        Some(None)
    } else {
        input.assignee_id.map(Some)
    };
    let changed = ctx
        .db
        .support()
        .change_ticket(
            id,
            &TicketChange {
                status: input.status,
                priority: input.priority,
                assignee,
                category: input.category,
            },
        )
        .await?;
    if !changed {
        return Err(not_found());
    }
    Ok(StatusCode::NO_CONTENT)
}

// --- notes on customers -------------------------------------------------------------

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NoteInput {
    pub body: String,
    #[serde(default)]
    pub pinned: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NoteChange {
    pub body: Option<String>,
    pub pinned: Option<bool>,
}

fn note_body(body: &str) -> Result<String, ApiError> {
    let body = body.trim();
    if body.is_empty() || body.chars().count() > 5_000 {
        return Err(bad("write a note of 1 to 5,000 characters"));
    }
    Ok(body.to_owned())
}

#[utoipa::path(get, operation_id = "admin_user_notes", path = "/api/v1/admin/users/{id}/notes", tag = "admin", security(("bearer" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, body = Vec<CustomerNote>)))]
pub async fn user_notes(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<CustomerNote>>, ApiError> {
    admin(&principal)?;
    Ok(Json(ctx.db.support().notes(Some(id), None).await?))
}

#[utoipa::path(post, operation_id = "admin_add_user_note", path = "/api/v1/admin/users/{id}/notes", tag = "admin", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = NoteInput,
    responses((status = 201, body = CustomerNote), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn add_user_note(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(input): Json<NoteInput>,
) -> Result<(StatusCode, Json<CustomerNote>), ApiError> {
    admin(&principal)?;
    let body = note_body(&input.body)?;
    let user = ctx.db.users().by_id(id).await?;
    let support = ctx.db.support();
    let note = support
        .add_note(Some(id), None, principal.user_id(), &body, input.pinned)
        .await?;
    record(
        &ctx,
        &principal,
        "note.add",
        "user",
        id,
        user.email,
        json!({ "note": note, "pinned": input.pinned }),
    )
    .await?;
    let saved = support
        .notes(Some(id), None)
        .await?
        .into_iter()
        .find(|n| n.id == note)
        .ok_or_else(|| ApiError::not_found("note"))?;
    Ok((StatusCode::CREATED, Json(saved)))
}

#[utoipa::path(get, operation_id = "admin_workspace_notes", path = "/api/v1/admin/workspaces/{id}/notes", tag = "admin", security(("bearer" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, body = Vec<CustomerNote>)))]
pub async fn workspace_notes(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<CustomerNote>>, ApiError> {
    admin(&principal)?;
    Ok(Json(ctx.db.support().notes(None, Some(id)).await?))
}

#[utoipa::path(post, operation_id = "admin_add_workspace_note", path = "/api/v1/admin/workspaces/{id}/notes", tag = "admin", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = NoteInput,
    responses((status = 201, body = CustomerNote), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn add_workspace_note(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(input): Json<NoteInput>,
) -> Result<(StatusCode, Json<CustomerNote>), ApiError> {
    admin(&principal)?;
    let body = note_body(&input.body)?;
    let label = workspace_label(&ctx, id).await?;
    let support = ctx.db.support();
    let note = support
        .add_note(None, Some(id), principal.user_id(), &body, input.pinned)
        .await?;
    record(
        &ctx,
        &principal,
        "note.add",
        "workspace",
        id,
        label,
        json!({ "note": note, "pinned": input.pinned }),
    )
    .await?;
    let saved = support
        .notes(None, Some(id))
        .await?
        .into_iter()
        .find(|n| n.id == note)
        .ok_or_else(|| ApiError::not_found("note"))?;
    Ok((StatusCode::CREATED, Json(saved)))
}

/// The audit target of a note: its person or its workspace.
async fn note_target(ctx: &ApiContext, id: Uuid) -> Result<(&'static str, Uuid, String), ApiError> {
    match ctx.db.support().note_subject(id).await? {
        Some((Some(user), _)) => {
            let email = ctx.db.users().by_id(user).await?.email;
            Ok(("user", user, email))
        }
        Some((None, Some(workspace))) => Ok((
            "workspace",
            workspace,
            workspace_label(ctx, workspace).await?,
        )),
        _ => Err(ApiError::not_found("note")),
    }
}

#[utoipa::path(patch, operation_id = "admin_change_note", path = "/api/v1/admin/notes/{id}", tag = "admin", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = NoteChange,
    responses((status = 204), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn change_note(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(input): Json<NoteChange>,
) -> Result<StatusCode, ApiError> {
    admin(&principal)?;
    let body = input.body.as_deref().map(note_body).transpose()?;
    let (kind, target, label) = note_target(&ctx, id).await?;
    ctx.db
        .support()
        .change_note(id, body.as_deref(), input.pinned)
        .await?;
    record(
        &ctx,
        &principal,
        "note.edit",
        kind,
        target,
        label,
        json!({ "note": id, "pinned": input.pinned, "edited": body.is_some() }),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(delete, operation_id = "admin_delete_note", path = "/api/v1/admin/notes/{id}", tag = "admin", security(("bearer" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 204), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn delete_note(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    admin(&principal)?;
    let (kind, target, label) = note_target(&ctx, id).await?;
    ctx.db.support().delete_note(id).await?;
    record(
        &ctx,
        &principal,
        "note.delete",
        kind,
        target,
        label,
        json!({ "note": id }),
    )
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

// --- view as ------------------------------------------------------------------------------

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ViewAsInput {
    /// Why, for the audit log.
    pub reason: String,
    /// How long, 5 to 60 minutes; 30 by default.
    pub minutes: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ViewAsStarted {
    /// Opens the app as the customer, read-only. Use it once, in a new tab.
    pub url: String,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub expires_at: OffsetDateTime,
}

/// Opens the app as this customer sees it, read-only, for a limited time.
/// Written to the audit log with the reason.
#[utoipa::path(post, operation_id = "admin_start_view_as", path = "/api/v1/admin/users/{id}/view-as", tag = "admin", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = ViewAsInput,
    responses((status = 201, body = ViewAsStarted), (status = 400, body = texink_contracts::ErrorBody),
        (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn start_view(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(input): Json<ViewAsInput>,
) -> Result<(StatusCode, Json<ViewAsStarted>), ApiError> {
    admin(&principal)?;
    let why = reason(&input.reason)?;
    let minutes = input.minutes.unwrap_or(30);
    if !(5..=MAX_VIEW_MINUTES).contains(&minutes) {
        return Err(bad("a view lasts 5 to 60 minutes"));
    }
    if id == principal.user_id() {
        return Err(bad("open the app yourself to see your own account"));
    }
    let user = ctx.db.users().by_id(id).await?;
    let (token, hash) = texink_auth::pat::generate_view().map_err(ApiError::internal)?;
    let expires_at = OffsetDateTime::now_utc() + Duration::minutes(minutes);
    let session = ctx
        .db
        .support()
        .start_view(principal.user_id(), id, &hash, &why, expires_at)
        .await?;
    record(
        &ctx,
        &principal,
        "user.view_as",
        "user",
        id,
        user.email.clone(),
        json!({ "reason": why, "minutes": minutes, "session": session }),
    )
    .await?;
    let name = if user.display_name.is_empty() {
        user.email.clone()
    } else {
        user.display_name.clone()
    };
    let until = expires_at
        .format(&time::format_description::well_known::Rfc3339)
        .map_err(ApiError::internal)?;
    // The token rides in the fragment, which browsers never send to a
    // server or put in logs.
    let url = format!(
        "{}/auth/view-as#token={token}&name={}&until={}",
        ctx.public_url,
        encode(&name),
        encode(&until)
    );
    Ok((StatusCode::CREATED, Json(ViewAsStarted { url, expires_at })))
}

/// Percent-encodes a fragment value.
fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[utoipa::path(get, operation_id = "admin_view_sessions", path = "/api/v1/admin/users/{id}/view-as", tag = "admin", security(("bearer" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, body = Vec<ViewSession>)))]
pub async fn view_sessions(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<ViewSession>>, ApiError> {
    admin(&principal)?;
    Ok(Json(ctx.db.support().views_of(id).await?))
}

#[cfg(test)]
mod tests {
    use super::encode;

    #[test]
    fn fragments_are_encoded() {
        assert_eq!(encode("Ada L&co"), "Ada%20L%26co");
        assert_eq!(encode("2026-12-17T10:00:00Z"), "2026-12-17T10%3A00%3A00Z");
    }
}
