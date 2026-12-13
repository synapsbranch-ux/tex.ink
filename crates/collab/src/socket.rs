//! `GET /collab?token=…`: the collaboration WebSocket.

use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::ws::{CloseFrame, Message as WsMessage, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State};
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use texink_contracts::{ApiError, ErrorCode, ProjectRole};
use tokio::sync::mpsc;
use uuid::Uuid;

use crate::hub::{Hub, JoinError, Route};
use crate::protocol::{self, close};
use crate::room::{Command, Outgoing};
use crate::token::CollabTokens;

/// Header a server sets when it relays a socket to the lease owner. A
/// server that receives a relayed socket for a document it does not own
/// refuses it, so relays never chain.
pub const RELAY_HEADER: &str = "x-texink-relay";

/// A socket that sends nothing (not even a pong) for this long is closed.
const IDLE_TIMEOUT: Duration = Duration::from_secs(75);
const PING_EVERY: Duration = Duration::from_secs(25);

#[derive(Clone)]
pub struct CollabState {
    pub hub: Hub,
    pub tokens: CollabTokens,
    /// Origin a browser must present, such as `https://texink.example`.
    /// Sockets from other pages are refused. `None` skips the check.
    pub allowed_origin: Option<String>,
}

/// Routes of the collaboration service.
pub fn router<S: Clone + Send + Sync + 'static>(state: CollabState) -> Router<S> {
    Router::new().route("/collab", get(open)).with_state(state)
}

#[derive(Debug, Deserialize)]
struct Params {
    token: String,
}

async fn open(
    State(state): State<CollabState>,
    params: Result<Query<Params>, axum::extract::rejection::QueryRejection>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    let Ok(Query(params)) = params else {
        return ApiError::new(
            ErrorCode::Unauthenticated,
            "a collaboration token is required",
        )
        .into_response();
    };
    let claims = match state.tokens.verify(&params.token) {
        Ok(claims) => claims,
        Err(error) => {
            return ApiError::new(ErrorCode::Unauthenticated, error.to_string()).into_response();
        }
    };
    if let Some(allowed) = &state.allowed_origin
        && let Some(origin) = headers.get(header::ORIGIN)
        && origin.as_bytes() != allowed.as_bytes()
    {
        return ApiError::new(ErrorCode::Forbidden, "this page may not open the socket")
            .into_response();
    }
    if state.hub.is_closing() {
        return ApiError::new(ErrorCode::Unavailable, "the server is restarting").into_response();
    }
    // The token proves who asked and when; access is decided by what the
    // database says now.
    let role =
        match crate::room::current_role(state.hub.db(), claims.project_id, claims.user_id).await {
            Ok(Some(role)) => role.min(claims.role),
            Ok(None) => {
                return ApiError::new(ErrorCode::Forbidden, "no access to this project")
                    .into_response();
            }
            Err(error) => return ApiError::from(error).into_response(),
        };
    let relayed = headers.contains_key(RELAY_HEADER);
    let session = Session {
        hub: state.hub.clone(),
        tokens: state.tokens.clone(),
        project_id: claims.project_id,
        user_id: claims.user_id,
        role,
        relayed,
    };
    ws.max_message_size(protocol::MAX_FRAME_BYTES)
        .max_frame_size(protocol::MAX_FRAME_BYTES)
        .on_upgrade(move |socket| serve(socket, session))
}

struct Session {
    hub: Hub,
    tokens: CollabTokens,
    project_id: Uuid,
    user_id: Uuid,
    role: ProjectRole,
    relayed: bool,
}

async fn serve(socket: WebSocket, session: Session) {
    let Session {
        hub,
        tokens,
        project_id,
        user_id,
        role,
        relayed,
    } = session;
    let (mut sink, mut stream) = socket.split();
    let (outbox_tx, mut outbox) = mpsc::channel(hub.options().outbox_capacity);
    let (conn, room) = match hub.join(project_id, user_id, role, outbox_tx).await {
        Ok(Route::Local(conn, room)) => (conn, room),
        Ok(Route::Remote(address)) => {
            if relayed {
                let _ = sink
                    .send(close_frame(close::TRY_AGAIN, "document moved"))
                    .await;
                return;
            }
            metrics::gauge!(texink_telemetry::names::OPEN_SOCKETS).increment(1.0);
            let (token, _) = tokens.issue(user_id, project_id, role);
            relay(sink, stream, &address, &token).await;
            metrics::gauge!(texink_telemetry::names::OPEN_SOCKETS).decrement(1.0);
            return;
        }
        Err(error) => {
            let code = match error {
                JoinError::ShuttingDown => close::RESTART,
                JoinError::Unavailable => close::TRY_AGAIN,
            };
            let _ = sink.send(close_frame(code, "document unavailable")).await;
            return;
        }
    };
    metrics::gauge!(texink_telemetry::names::OPEN_SOCKETS).increment(1.0);
    let mut ping = tokio::time::interval(PING_EVERY);
    ping.reset();
    let mut last_seen = Instant::now();
    loop {
        tokio::select! {
            out = outbox.recv() => match out {
                Some(Outgoing::Frame(frame)) => {
                    if sink.send(WsMessage::Binary(frame.into())).await.is_err() {
                        break;
                    }
                }
                Some(Outgoing::Close(code, reason)) => {
                    let _ = sink.send(close_frame(code, reason)).await;
                    break;
                }
                None => {
                    let _ = sink.send(close_frame(close::TOO_SLOW, "too slow")).await;
                    break;
                }
            },
            frame = stream.next() => match frame {
                Some(Ok(WsMessage::Binary(data))) => {
                    last_seen = Instant::now();
                    let command = Command::Frame { conn, data: data.to_vec() };
                    if room.send(command).await.is_err() {
                        let _ = sink.send(close_frame(close::TRY_AGAIN, "document unloaded")).await;
                        break;
                    }
                }
                Some(Ok(WsMessage::Ping(_) | WsMessage::Pong(_))) => last_seen = Instant::now(),
                Some(Ok(WsMessage::Text(_))) => {
                    let _ = sink.send(close_frame(close::BAD_MESSAGE, "binary frames only")).await;
                    break;
                }
                Some(Ok(WsMessage::Close(_)) | Err(_)) | None => break,
            },
            _ = ping.tick() => {
                if last_seen.elapsed() > IDLE_TIMEOUT
                    || sink.send(WsMessage::Ping(Default::default())).await.is_err()
                {
                    break;
                }
            }
        }
    }
    let _ = room.send(Command::Leave { conn }).await;
    metrics::gauge!(texink_telemetry::names::OPEN_SOCKETS).decrement(1.0);
}

type BrowserSink = futures_util::stream::SplitSink<WebSocket, WsMessage>;
type BrowserStream = futures_util::stream::SplitStream<WebSocket>;

/// Pipes a browser socket to the server that owns the document. Access is
/// checked again there, and its close codes are passed through.
async fn relay(mut sink: BrowserSink, mut stream: BrowserStream, address: &str, token: &str) {
    use tokio_tungstenite::tungstenite::Message as Upstream;
    use tokio_tungstenite::tungstenite::client::IntoClientRequest;

    let base = address
        .replacen("https://", "wss://", 1)
        .replacen("http://", "ws://", 1);
    let request = format!("{base}/collab?token={token}")
        .into_client_request()
        .map(|mut request| {
            request
                .headers_mut()
                .insert(RELAY_HEADER, axum::http::HeaderValue::from_static("1"));
            request
        });
    let connected = match request {
        Ok(request) => {
            tokio::time::timeout(
                Duration::from_secs(5),
                // Relayed edits go out at once (no Nagle delay).
                tokio_tungstenite::connect_async_with_config(request, None, true),
            )
            .await
        }
        Err(error) => {
            tracing::error!(%error, %address, "bad relay address");
            let _ = sink
                .send(close_frame(close::TRY_AGAIN, "document unavailable"))
                .await;
            return;
        }
    };
    let Ok(Ok((upstream, _))) = connected else {
        tracing::warn!(%address, "could not reach the server holding the document");
        let _ = sink
            .send(close_frame(close::TRY_AGAIN, "document unavailable"))
            .await;
        return;
    };
    let (mut up_sink, mut up_stream) = upstream.split();
    let mut ping = tokio::time::interval(PING_EVERY);
    ping.reset();
    let mut last_seen = Instant::now();
    loop {
        tokio::select! {
            frame = stream.next() => match frame {
                Some(Ok(WsMessage::Binary(data))) => {
                    last_seen = Instant::now();
                    if up_sink.send(Upstream::Binary(data)).await.is_err() {
                        let _ = sink.send(close_frame(close::TRY_AGAIN, "document unavailable")).await;
                        break;
                    }
                }
                Some(Ok(WsMessage::Ping(_) | WsMessage::Pong(_))) => last_seen = Instant::now(),
                Some(Ok(WsMessage::Text(_))) => {
                    let _ = sink.send(close_frame(close::BAD_MESSAGE, "binary frames only")).await;
                    break;
                }
                Some(Ok(WsMessage::Close(_)) | Err(_)) | None => break,
            },
            frame = up_stream.next() => match frame {
                Some(Ok(Upstream::Binary(data))) => {
                    if sink.send(WsMessage::Binary(data)).await.is_err() {
                        break;
                    }
                }
                Some(Ok(Upstream::Close(frame))) => {
                    let (code, reason) = frame.map_or((close::TRY_AGAIN, String::new()), |f| {
                        (u16::from(f.code), f.reason.to_string())
                    });
                    let _ = sink
                        .send(WsMessage::Close(Some(CloseFrame { code, reason: reason.into() })))
                        .await;
                    break;
                }
                Some(Ok(_)) => {}
                Some(Err(_)) | None => {
                    let _ = sink.send(close_frame(close::TRY_AGAIN, "document moved")).await;
                    break;
                }
            },
            _ = ping.tick() => {
                if last_seen.elapsed() > IDLE_TIMEOUT
                    || sink.send(WsMessage::Ping(Default::default())).await.is_err()
                {
                    break;
                }
            }
        }
    }
    let _ = up_sink.close().await;
}

fn close_frame(code: u16, reason: &'static str) -> WsMessage {
    WsMessage::Close(Some(CloseFrame {
        code,
        reason: reason.into(),
    }))
}
