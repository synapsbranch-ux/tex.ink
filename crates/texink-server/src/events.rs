//! Fans compile state changes out to the editors of the project, as
//! `compile` events on the collaboration socket.

use std::time::Duration;

use serde_json::json;
use sqlx::postgres::PgListener;
use texink_db::compiles::{CompileEvent, EVENTS_CHANNEL};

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
    listener.listen(EVENTS_CHANNEL).await?;
    loop {
        let notification = listener.recv().await?;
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
