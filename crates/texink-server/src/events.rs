//! Fans compile state changes (`compile` events) and other project events
//! (such as `comment`) out to the editors of the project on the
//! collaboration socket, and user events (notifications, banners) to the
//! open `/me/events` streams.

use std::time::Duration;

use serde_json::json;
use sqlx::postgres::PgListener;
use texink_api::notify::UserEvent;
use texink_db::comments::PROJECT_EVENTS_CHANNEL;
use texink_db::compiles::{CompileEvent, EVENTS_CHANNEL};
use texink_db::notifications::USER_EVENTS_CHANNEL;
use uuid::Uuid;

use crate::state::AppState;

/// Forwards `texink_compile_events` notifications to live documents on
/// this server until the process stops.
pub async fn forward_compile_events(state: AppState) {
    loop {
        if let Err(error) = forward_once(&state).await {
            tracing::warn!(%error, "compile event listener failed; retrying");
        }
        if state.is_shutting_down() {
            return;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

async fn forward_once(state: &AppState) -> Result<(), sqlx::Error> {
    let mut listener = PgListener::connect_with(state.db().pool()).await?;
    listener
        .listen_all([EVENTS_CHANNEL, PROJECT_EVENTS_CHANNEL, USER_EVENTS_CHANNEL])
        .await?;
    // Tabs may have missed events while the listener was down.
    state.user_events().send(UserEvent {
        user_id: None,
        json: r#"{"type":"ready"}"#.into(),
    });
    loop {
        let notification = listener.recv().await?;
        if notification.channel() == USER_EVENTS_CHANNEL {
            #[derive(serde::Deserialize)]
            struct Payload {
                user_id: Option<Uuid>,
                event: serde_json::Value,
            }
            if let Ok(p) = serde_json::from_str::<Payload>(notification.payload())
                && p.event.get("type").is_some_and(|t| t.is_string())
            {
                state.user_events().send(UserEvent {
                    user_id: p.user_id,
                    json: p.event.to_string().into(),
                });
            }
            continue;
        }
        if notification.channel() == PROJECT_EVENTS_CHANNEL {
            #[derive(serde::Deserialize)]
            struct ProjectEvent {
                project_id: Uuid,
                event: serde_json::Value,
            }
            if let Ok(e) = serde_json::from_str::<ProjectEvent>(notification.payload())
                && e.event.get("type").is_some_and(|t| t.is_string())
            {
                state.hub().broadcast_event(e.project_id, &e.event).await;
            }
            continue;
        }
        let Ok(event) = serde_json::from_str::<CompileEvent>(notification.payload()) else {
            continue;
        };
        let json = json!({
            "type": "compile",
            "compile_id": event.compile_id,
            "state": event.state,
        });
        state.hub().broadcast_event(event.project_id, &json).await;
    }
}
