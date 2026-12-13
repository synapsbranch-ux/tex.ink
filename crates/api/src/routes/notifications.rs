//! Notifications (N1): the member's list with its unread count, marking
//! read, per-kind preferences, system banners, and `/me/events`, a stream
//! that tells open tabs when something changed.

use std::convert::Infallible;
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use texink_contracts::{ApiError, ErrorCode, ProjectRole};
use texink_db::notifications::{Banner, Kind, Notification, Pref};
use tokio::sync::broadcast::error::RecvError;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::ratelimit::Bucket;
use crate::routes::projects::member_project;
use crate::{ApiContext, CurrentUser, notify};

const PAGE: i64 = 30;

pub fn router() -> Router<ApiContext> {
    Router::new()
        .route("/me/notifications", get(list_notifications))
        .route("/me/notifications/read", post(read_notifications))
        .route(
            "/me/notifications/preferences",
            get(notification_preferences).put(set_notification_preferences),
        )
        .route("/me/events", get(user_events))
        .route("/banners", get(list_banners))
        .route(
            "/projects/{id}/suggestions/decided",
            post(suggestions_decided),
        )
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SuggestionDecisions {
    /// The author of each accepted suggestion (once per suggestion).
    #[serde(default)]
    pub accepted: Vec<Uuid>,
    /// The author of each rejected suggestion.
    #[serde(default)]
    pub rejected: Vec<Uuid>,
}

/// Tells the authors that an editor accepted or rejected their
/// suggestions (the editor applies them in the live document).
#[utoipa::path(post, path = "/api/v1/projects/{id}/suggestions/decided", tag = "notifications",
    security(("bearer" = [])), params(("id" = Uuid, Path)), request_body = SuggestionDecisions,
    responses((status = 204), (status = 400, body = texink_contracts::ErrorBody),
        (status = 403, body = texink_contracts::ErrorBody), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn suggestions_decided(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(input): Json<SuggestionDecisions>,
) -> Result<StatusCode, ApiError> {
    principal.require_write()?;
    let me = principal.user_id();
    ctx.limits.check(Bucket::Chat, &me.to_string())?;
    let project = member_project(&ctx, id, me).await?;
    if !ProjectRole::from(project.role).can_edit() {
        return Err(ApiError::new(
            ErrorCode::Forbidden,
            "only editors decide on suggestions",
        ));
    }
    if input.accepted.len() + input.rejected.len() > 1000 {
        return Err(ApiError::new(ErrorCode::BadRequest, "too many suggestions"));
    }
    let members = ctx.db.projects().members(id).await?;
    let mut authors: Vec<(Uuid, usize, usize)> = Vec::new();
    for (list, accepted) in [(&input.accepted, true), (&input.rejected, false)] {
        for author in list {
            if !members.iter().any(|m| m.user_id == *author) {
                continue;
            }
            let at = match authors.iter().position(|a| a.0 == *author) {
                Some(at) => at,
                None => {
                    authors.push((*author, 0, 0));
                    authors.len() - 1
                }
            };
            let entry = &mut authors[at];
            if accepted {
                entry.1 += 1;
            } else {
                entry.2 += 1;
            }
        }
    }
    let name = &principal.user.display_name;
    for (author, yes, no) in authors {
        let what = match (yes, no) {
            (1, 0) => "accepted your suggestion".to_owned(),
            (y, 0) => format!("accepted {y} of your suggestions"),
            (0, 1) => "rejected your suggestion".to_owned(),
            (0, n) => format!("rejected {n} of your suggestions"),
            (y, n) => format!("accepted {y} and rejected {n} of your suggestions"),
        };
        notify::send(
            &ctx,
            notify::Notice {
                to: author,
                kind: Kind::Suggestion,
                project_id: Some(id),
                actor_id: me,
                title: format!("{name} {what} in “{}”", project.name),
                body: "",
                url: format!("/project/{id}?panel=review"),
            },
        )
        .await;
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct NotificationQuery {
    /// The last id of the previous page.
    pub before: Option<Uuid>,
    /// At most 100; 30 by default.
    pub limit: Option<i64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct NotificationPage {
    /// Newest first.
    pub items: Vec<Notification>,
    /// Unread notifications, at most 100.
    pub unread: i64,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct MarkRead {
    /// These notifications; leave out to mark all of them.
    #[serde(default)]
    pub ids: Option<Vec<Uuid>>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Unread {
    pub unread: i64,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PrefInput {
    /// invitation, mention, assigned, suggestion, transfer, role or billing.
    pub kind: String,
    pub in_app: bool,
    pub email: bool,
}

/// Your notifications, newest first, with the unread count.
#[utoipa::path(get, path = "/api/v1/me/notifications", tag = "notifications",
    security(("bearer" = [])), params(NotificationQuery),
    responses((status = 200, body = NotificationPage), (status = 401, body = texink_contracts::ErrorBody)))]
pub async fn list_notifications(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Query(query): Query<NotificationQuery>,
) -> Result<Json<NotificationPage>, ApiError> {
    let user = principal.user_id();
    let repo = ctx.db.notifications();
    Ok(Json(NotificationPage {
        items: repo
            .list(user, query.before, query.limit.unwrap_or(PAGE))
            .await?,
        unread: repo.unread(user).await?,
    }))
}

/// Marks notifications read (all of them without `ids`).
#[utoipa::path(post, path = "/api/v1/me/notifications/read", tag = "notifications",
    security(("bearer" = [])), request_body = MarkRead,
    responses((status = 200, body = Unread), (status = 400, body = texink_contracts::ErrorBody)))]
pub async fn read_notifications(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Json(input): Json<MarkRead>,
) -> Result<Json<Unread>, ApiError> {
    principal.require_write()?;
    let user = principal.user_id();
    if input.ids.as_ref().is_some_and(|ids| ids.len() > 200) {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            "mark at most 200 at a time",
        ));
    }
    let repo = ctx.db.notifications();
    repo.mark_read(user, input.ids.as_deref()).await?;
    Ok(Json(Unread {
        unread: repo.unread(user).await?,
    }))
}

/// For each kind: shown in the app, and sent by email.
#[utoipa::path(get, path = "/api/v1/me/notifications/preferences", tag = "notifications",
    security(("bearer" = [])),
    responses((status = 200, body = Vec<Pref>)))]
pub async fn notification_preferences(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<Vec<Pref>>, ApiError> {
    Ok(Json(
        ctx.db.notifications().prefs(principal.user_id()).await?,
    ))
}

/// Changes the preferences of the kinds given.
#[utoipa::path(put, path = "/api/v1/me/notifications/preferences", tag = "notifications",
    security(("bearer" = [])), request_body = Vec<PrefInput>,
    responses((status = 200, body = Vec<Pref>), (status = 400, body = texink_contracts::ErrorBody)))]
pub async fn set_notification_preferences(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Json(input): Json<Vec<PrefInput>>,
) -> Result<Json<Vec<Pref>>, ApiError> {
    principal.require_write()?;
    let mut prefs = Vec::new();
    for p in input.iter().take(Kind::ALL.len() * 2) {
        let kind = Kind::parse(&p.kind).ok_or_else(|| {
            ApiError::new(
                ErrorCode::BadRequest,
                format!("unknown notification kind “{}”", p.kind),
            )
        })?;
        // Billing notices about one's own account always show in the app.
        let in_app = p.in_app || kind == Kind::Billing;
        prefs.push(Pref {
            kind,
            in_app,
            email: p.email,
        });
    }
    let repo = ctx.db.notifications();
    repo.set_prefs(principal.user_id(), &prefs).await?;
    Ok(Json(repo.prefs(principal.user_id()).await?))
}

/// Banners from the operators showing now.
#[utoipa::path(get, path = "/api/v1/banners", tag = "notifications",
    security(("bearer" = [])),
    responses((status = 200, body = Vec<Banner>)))]
pub async fn list_banners(
    State(ctx): State<ApiContext>,
    CurrentUser(_principal): CurrentUser,
) -> Result<Json<Vec<Banner>>, ApiError> {
    Ok(Json(ctx.db.notifications().banners().await?))
}

/// A stream of small events for your open tabs: `notification` (a new
/// one), `notification_read`, `banner` (banners changed) and `ready`.
/// Fetch what changed with the other routes.
#[utoipa::path(get, path = "/api/v1/me/events", tag = "notifications",
    security(("bearer" = [])),
    responses((status = 200, description = "Server-sent events", content_type = "text/event-stream")))]
pub async fn user_events(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Response, ApiError> {
    let user = principal.user_id();
    let rx = ctx.user_events.subscribe();
    let ready = futures_util::stream::once(async {
        Ok::<_, Infallible>(Event::default().data(r#"{"type":"ready"}"#))
    });
    let updates = futures_util::stream::unfold(rx, move |mut rx| async move {
        loop {
            match rx.recv().await {
                Ok(event) if event.user_id.is_none_or(|u| u == user) => {
                    return Some((Ok::<_, Infallible>(Event::default().data(&*event.json)), rx));
                }
                Ok(_) => {}
                // Missed some: tell the tab to refetch everything.
                Err(RecvError::Lagged(_)) => {
                    return Some((Ok(Event::default().data(r#"{"type":"ready"}"#)), rx));
                }
                Err(RecvError::Closed) => return None,
            }
        }
    });
    use futures_util::StreamExt;
    Ok(Sse::new(ready.chain(updates))
        .keep_alive(KeepAlive::new().interval(Duration::from_secs(20)))
        .into_response())
}
