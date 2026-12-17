//! The customer's side of support: asking from the app's Help button,
//! reading answers and replying; the inbound email webhook; and ending an
//! operator's "view as" session.

use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use texink_contracts::{ApiError, ErrorCode};
use texink_db::support::{MyTicket, NewTicket, SupportMessage};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::support::{self, MAX_BODY, MAX_SUBJECT, clip};
use crate::{ApiContext, CurrentUser};

/// Conversations one person may open in a day.
const MAX_PER_DAY: i64 = 20;
/// Largest context object kept, in bytes of JSON.
const MAX_CONTEXT: usize = 4_000;

pub fn router() -> Router<ApiContext> {
    Router::new()
        .route("/support/tickets", post(create_ticket))
        .route("/me/support/tickets", get(my_tickets))
        .route("/me/support/tickets/{id}", get(my_ticket))
        .route("/me/support/tickets/{id}/messages", post(reply))
        .route("/integrations/support/inbound", post(inbound))
        .route("/view-as", delete(end_view))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewSupportTicket {
    pub subject: String,
    pub body: String,
    /// Where the person was: page, project, browser. Kept as is, small.
    #[serde(default)]
    pub context: Option<serde_json::Value>,
    /// `question` (default), `bug`, `feature` (an idea or request) or
    /// `billing`.
    #[serde(default)]
    pub category: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SupportReply {
    pub body: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct MySupportTickets {
    pub tickets: Vec<MyTicket>,
    /// Answers not read yet.
    pub unread: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct MySupportTicket {
    pub ticket: MyTicket,
    /// Oldest first; answers are signed "TexInk support".
    pub messages: Vec<SupportMessage>,
}

fn bad(message: &str) -> ApiError {
    ApiError::new(ErrorCode::BadRequest, message)
}

fn checked_body(body: &str) -> Result<String, ApiError> {
    let body = body.trim();
    if body.is_empty() || body.chars().count() > MAX_BODY {
        return Err(bad("write a message of 1 to 20,000 characters"));
    }
    Ok(body.to_owned())
}

/// What a customer sees of a message: answers come from "TexInk support".
fn for_customer(mut m: SupportMessage) -> SupportMessage {
    if m.kind == "admin" {
        m.author_id = None;
        m.author_name = Some("TexInk support".into());
    }
    m
}

/// Asks support a question. The answer arrives by email and in the app.
#[utoipa::path(post, operation_id = "support_create_ticket", path = "/api/v1/support/tickets", tag = "support", security(("bearer" = [])),
    request_body = NewSupportTicket,
    responses((status = 201, body = MyTicket), (status = 400, body = texink_contracts::ErrorBody),
        (status = 429, body = texink_contracts::ErrorBody)))]
pub async fn create_ticket(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Json(input): Json<NewSupportTicket>,
) -> Result<(StatusCode, Json<MyTicket>), ApiError> {
    principal.require_write()?;
    let subject = input.subject.trim();
    if subject.is_empty() || subject.chars().count() > MAX_SUBJECT {
        return Err(bad("write a subject of 1 to 200 characters"));
    }
    let body = checked_body(&input.body)?;
    let category = input.category.as_deref().unwrap_or("question");
    if !["question", "bug", "feature", "billing"].contains(&category) {
        return Err(bad("category is question, bug, feature or billing"));
    }
    let context = match input.context {
        Some(v @ serde_json::Value::Object(_)) if v.to_string().len() <= MAX_CONTEXT => v,
        Some(serde_json::Value::Null) | None => serde_json::json!({}),
        Some(_) => return Err(bad("context must be a small object")),
    };
    let support = ctx.db.support();
    let user = &principal.user;
    if support.opened_today(user.id).await? >= MAX_PER_DAY {
        return Err(ApiError::new(
            ErrorCode::RateLimited,
            "you have opened many conversations today; reply in an open one instead",
        ));
    }
    let name = (!user.display_name.is_empty()).then_some(user.display_name.as_str());
    let (id, number) = support
        .create_ticket(NewTicket {
            user_id: Some(user.id),
            email: &user.email,
            name,
            subject,
            channel: "app",
            category,
            context,
            body: &body,
            email_id: None,
        })
        .await?
        .ok_or_else(|| ApiError::internal("the conversation was not created"))?;
    support::notify_team(&ctx, number, subject, &user.email, &body).await;
    let ticket = support
        .my_ticket(user.id, id)
        .await?
        .ok_or_else(|| ApiError::not_found("conversation"))?;
    Ok((StatusCode::CREATED, Json(ticket)))
}

/// The person's conversations with support, newest activity first.
#[utoipa::path(get, operation_id = "support_my_tickets", path = "/api/v1/me/support/tickets", tag = "support", security(("bearer" = [])),
    responses((status = 200, body = MySupportTickets)))]
pub async fn my_tickets(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<MySupportTickets>, ApiError> {
    let support = ctx.db.support();
    let tickets = support.mine(principal.user_id()).await?;
    let unread = tickets.iter().filter(|t| t.unread).count() as i64;
    Ok(Json(MySupportTickets { tickets, unread }))
}

/// One conversation. Reading it marks our answers read (not when an
/// operator is viewing the account).
#[utoipa::path(get, operation_id = "support_my_ticket", path = "/api/v1/me/support/tickets/{id}", tag = "support", security(("bearer" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, body = MySupportTicket), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn my_ticket(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<MySupportTicket>, ApiError> {
    let support = ctx.db.support();
    let user = principal.user_id();
    let ticket = support
        .my_ticket(user, id)
        .await?
        .ok_or_else(|| ApiError::not_found("conversation"))?;
    if !principal.is_view_as() && ticket.unread {
        support.mark_read(user, id).await?;
    }
    let messages = support
        .messages(id, false)
        .await?
        .into_iter()
        .map(for_customer)
        .collect();
    Ok(Json(MySupportTicket { ticket, messages }))
}

/// Writes in one of the person's conversations; a closed one opens again.
#[utoipa::path(post, operation_id = "support_reply", path = "/api/v1/me/support/tickets/{id}/messages", tag = "support",
    security(("bearer" = [])), params(("id" = Uuid, Path)), request_body = SupportReply,
    responses((status = 201, body = SupportMessage), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn reply(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(input): Json<SupportReply>,
) -> Result<(StatusCode, Json<SupportMessage>), ApiError> {
    principal.require_write()?;
    let body = checked_body(&input.body)?;
    let support = ctx.db.support();
    let user = &principal.user;
    let ticket = support
        .my_ticket(user.id, id)
        .await?
        .ok_or_else(|| ApiError::not_found("conversation"))?;
    let message = support
        .add_message(id, "customer", Some(user.id), &body, None, None)
        .await?
        .ok_or_else(|| ApiError::internal("the message was not saved"))?;
    support::notify_team(&ctx, ticket.number, &ticket.subject, &user.email, &body).await;
    let saved = support
        .messages(id, false)
        .await?
        .into_iter()
        .find(|m| m.id == message)
        .ok_or_else(|| ApiError::not_found("conversation"))?;
    Ok((StatusCode::CREATED, Json(saved)))
}

/// Resend's webhook for received emails (`email.received`), signed with
/// `support.inbound_secret`. Each email becomes a conversation, or a reply
/// in the one its subject names.
#[utoipa::path(post, operation_id = "support_inbound", path = "/api/v1/integrations/support/inbound", tag = "support",
    responses((status = 200), (status = 400), (status = 404)))]
pub async fn inbound(State(ctx): State<ApiContext>, headers: HeaderMap, body: Bytes) -> StatusCode {
    let s = &ctx.support;
    if !s.inbound_enabled() {
        return StatusCode::NOT_FOUND;
    }
    let header = |name: &str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
    };
    let now = OffsetDateTime::now_utc().unix_timestamp();
    if !texink_integrations::resend::verify_webhook(
        &s.inbound_secret,
        header("svix-id"),
        header("svix-timestamp"),
        header("svix-signature"),
        &body,
        now,
    ) {
        return StatusCode::BAD_REQUEST;
    }
    let Ok(event) = serde_json::from_slice::<serde_json::Value>(&body) else {
        return StatusCode::BAD_REQUEST;
    };
    if event["type"] != "email.received" {
        return StatusCode::OK;
    }
    let Some(email_id) = event["data"]["email_id"].as_str() else {
        return StatusCode::BAD_REQUEST;
    };
    match support::receive(&ctx, &clip(email_id, 100)).await {
        Ok(()) => StatusCode::OK,
        Err(error) => {
            tracing::warn!(%error, "an inbound support email was not filed");
            // Resend retries; the email id keeps a retry from filing twice.
            StatusCode::INTERNAL_SERVER_ERROR
        }
    }
}

/// Ends the operator's "view as" session this request comes from.
#[utoipa::path(delete, operation_id = "end_view_as", path = "/api/v1/view-as", tag = "support", security(("bearer" = [])),
    responses((status = 204), (status = 400, body = texink_contracts::ErrorBody)))]
pub async fn end_view(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<StatusCode, ApiError> {
    let texink_auth::AuthMethod::ViewAs { session, .. } = principal.via else {
        return Err(bad("this is not a view-as session"));
    };
    ctx.db.support().end_view(session).await?;
    Ok(StatusCode::NO_CONTENT)
}
