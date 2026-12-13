//! The WebSocket compile workers dial into, at [`crate::WORKER_PATH`].
//!
//! The worker authenticates with `Authorization: Bearer <compile.worker_key>`
//! and opens with `hello`. The route answers 404 when no key is configured.

use std::time::Duration;

use axum::Router;
use axum::extract::State;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use futures_util::{SinkExt, StreamExt};
use subtle::ConstantTimeEq;
use texink_contracts::worker::{PROTOCOL_VERSION, ServerMessage, WorkerMessage};

use crate::scheduler::Scheduler;

/// Largest frame a worker may send.
const MAX_FRAME: usize = 1024 * 1024;
const HELLO_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_SLOTS: u32 = 256;

pub fn router<S>(scheduler: Scheduler) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    Router::new()
        .route(crate::WORKER_PATH, get(upgrade))
        .with_state(scheduler)
}

fn authorized(expected: &str, headers: &HeaderMap) -> bool {
    let Some(given) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
    else {
        return false;
    };
    bool::from(given.trim().as_bytes().ct_eq(expected.as_bytes()))
}

async fn upgrade(
    State(scheduler): State<Scheduler>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    let key = scheduler.options().worker_key.clone();
    if key.is_empty() {
        return StatusCode::NOT_FOUND.into_response();
    }
    if !authorized(&key, &headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    if scheduler.is_shutting_down() {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    ws.max_message_size(MAX_FRAME)
        .on_upgrade(move |socket| serve(scheduler, socket))
}

fn tier_name(tier: texink_contracts::worker::SandboxTier) -> &'static str {
    use texink_contracts::worker::SandboxTier;
    match tier {
        SandboxTier::Gvisor => "gvisor",
        SandboxTier::Namespaces => "namespaces",
        SandboxTier::Plain => "plain",
    }
}

async fn close(mut socket: WebSocket, code: u16, reason: &str) {
    let _ = socket
        .send(Message::Close(Some(CloseFrame {
            code,
            reason: reason.into(),
        })))
        .await;
}

async fn serve(scheduler: Scheduler, mut socket: WebSocket) {
    let hello = tokio::time::timeout(HELLO_TIMEOUT, socket.next()).await;
    let Ok(Some(Ok(Message::Text(text)))) = hello else {
        return close(socket, 4408, "hello expected").await;
    };
    let Ok(WorkerMessage::Hello {
        protocol,
        name,
        slots,
        tier,
        cached_projects,
    }) = serde_json::from_str::<WorkerMessage>(&text)
    else {
        return close(socket, 4400, "hello expected").await;
    };
    if protocol != PROTOCOL_VERSION {
        return close(socket, 4400, "unsupported protocol version").await;
    }
    let name = name.trim().to_owned();
    if name.is_empty() || name.len() > 128 || slots == 0 || slots > MAX_SLOTS {
        return close(socket, 4400, "invalid hello").await;
    }

    let (worker_id, mut outbox) = scheduler.connect(
        name.clone(),
        tier_name(tier).to_owned(),
        slots,
        cached_projects,
    );
    tracing::info!(%worker_id, %name, slots, ?tier, "compile worker connected");
    let (mut sink, mut stream) = socket.split();
    let welcome = serde_json::to_string(&ServerMessage::Welcome { worker_id }).unwrap_or_default();
    let mut writer = tokio::spawn(async move {
        if sink.send(Message::Text(welcome.into())).await.is_err() {
            return;
        }
        // Ends when the scheduler drops the worker's sender.
        while let Some(message) = outbox.recv().await {
            let Ok(text) = serde_json::to_string(&message) else {
                continue;
            };
            if sink.send(Message::Text(text.into())).await.is_err() {
                return;
            }
        }
        let _ = sink.send(Message::Close(None)).await;
    });

    loop {
        tokio::select! {
            message = stream.next() => {
                let text = match message {
                    Some(Ok(Message::Text(text))) => text,
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    Some(Ok(_)) => continue,
                };
                match serde_json::from_str::<WorkerMessage>(&text) {
                    Ok(WorkerMessage::Finished(result)) => scheduler.finished(worker_id, *result).await,
                    Ok(WorkerMessage::Returned { job_id }) => scheduler.returned(worker_id, job_id).await,
                    Ok(WorkerMessage::Started { .. }) => {}
                    Ok(WorkerMessage::Hello { .. }) => tracing::warn!(%worker_id, "second hello ignored"),
                    Err(error) => tracing::warn!(%error, %worker_id, "unreadable worker message"),
                }
            }
            // The scheduler dropped the worker (shutdown).
            _ = &mut writer => break,
        }
    }
    writer.abort();
    scheduler.disconnect(worker_id).await;
    tracing::info!(%worker_id, %name, "compile worker disconnected");
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn worker_key_check() {
        let mut headers = HeaderMap::new();
        assert!(!authorized("k", &headers));
        headers.insert(header::AUTHORIZATION, "Bearer nope".parse().unwrap());
        assert!(!authorized("k", &headers));
        headers.insert(header::AUTHORIZATION, "Bearer k".parse().unwrap());
        assert!(authorized("k", &headers));
    }
}
