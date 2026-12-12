#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]
//! A `yrs` client speaking y-sync over `/collab`, as the browser's Yjs
//! does, and helpers to run servers on real sockets.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::http::StatusCode;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use sqlx::PgPool;
use texink_collab::protocol::{self, EVENT_TAG};
use texink_collab::text::text_name;
use texink_config::Config;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};
use uuid::Uuid;
use yrs::sync::awareness::AwarenessUpdateEntry;
use yrs::sync::{AwarenessUpdate, Message, SyncMessage};
use yrs::updates::decoder::Decode;
use yrs::{ClientID, Doc, GetString, ReadTxn, Text, Transact, Update};

use super::TestApp;

pub const WAIT: Duration = Duration::from_secs(5);

/// Starts a server on a real port, advertising that port to other servers.
pub async fn start(pool: PgPool) -> (TestApp, SocketAddr) {
    start_with(pool, Config::default()).await
}

/// Like [`start`] with a base configuration; the server's URLs are filled
/// in.
pub async fn start_with(pool: PgPool, mut config: Config) -> (TestApp, SocketAddr) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    config.server.internal_url = Some(format!("http://{addr}"));
    config.server.public_url = format!("http://{addr}");
    let app = TestApp::with_config(pool, config);
    let router = app.router.clone();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    tokio::spawn(app.state.hub().clone().listen());
    // Let the listener subscribe before tests write.
    tokio::time::sleep(Duration::from_millis(100)).await;
    (app, addr)
}

pub async fn user_id(app: &TestApp, token: &str) -> Uuid {
    let (_, me) = app.get("/api/v1/me", Some(token)).await;
    me["id"].as_str().unwrap().parse().unwrap()
}

pub async fn new_project(app: &TestApp, token: &str) -> Uuid {
    let (status, p) = app
        .post(
            "/api/v1/projects",
            Some(token),
            json!({"name": "Live", "starter": false}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    p["id"].as_str().unwrap().parse().unwrap()
}

pub async fn new_doc(app: &TestApp, token: &str, project: Uuid, name: &str, text: &str) -> Uuid {
    let (status, doc) = app
        .post(
            &format!("/api/v1/projects/{project}/files"),
            Some(token),
            json!({"kind": "doc", "name": name, "content": text}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{doc}");
    doc["id"].as_str().unwrap().parse().unwrap()
}

pub async fn stored_text(app: &TestApp, token: &str, project: Uuid, doc: Uuid) -> String {
    let (status, content) = app
        .get(
            &format!("/api/v1/projects/{project}/files/{doc}/content"),
            Some(token),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    content["text"].as_str().unwrap().to_owned()
}

pub async fn collab_token(app: &TestApp, bearer: &str, project: Uuid) -> (StatusCode, Value) {
    app.post(
        &format!("/api/v1/projects/{project}/collab-token"),
        Some(bearer),
        json!({}),
    )
    .await
}

/// What a client saw.
#[derive(Debug)]
pub enum Seen {
    Messages(Vec<Message>),
    Closed(Option<u16>),
}

pub struct Client {
    pub ws: WebSocketStream<MaybeTlsStream<TcpStream>>,
    pub doc: Doc,
    pub events: Vec<Value>,
    pub presence: HashMap<u64, Arc<str>>,
}

impl Client {
    /// Opens a socket and completes the y-sync handshake.
    pub async fn connect(addr: SocketAddr, token: &str) -> Client {
        let (ws, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/collab?token={token}"))
            .await
            .unwrap();
        let mut client = Client {
            ws,
            doc: Doc::new(),
            events: Vec::new(),
            presence: HashMap::new(),
        };
        let step1 = protocol::sync_step1(client.doc.transact().state_vector());
        client.send(step1).await;
        // Hello, the server's step 1 and the answer to ours.
        client
            .until(|c| c.events.iter().any(|e| e["type"] == "hello") && c.synced_once())
            .await;
        client
    }

    pub fn synced_once(&self) -> bool {
        self.events.iter().any(|e| e["type"] == "_synced")
    }

    pub async fn send(&mut self, frame: Vec<u8>) {
        self.ws.send(WsMessage::Binary(frame.into())).await.unwrap();
    }

    pub async fn next(&mut self) -> Seen {
        loop {
            let frame = tokio::time::timeout(WAIT, self.ws.next())
                .await
                .expect("timed out waiting for the server");
            match frame {
                Some(Ok(WsMessage::Binary(data))) => {
                    return Seen::Messages(protocol::decode_frame(&data).unwrap());
                }
                Some(Ok(WsMessage::Close(frame))) => {
                    return Seen::Closed(frame.map(|f| u16::from(f.code)));
                }
                Some(Ok(_)) => continue,
                Some(Err(_)) | None => return Seen::Closed(None),
            }
        }
    }

    /// Applies what arrives until `done` holds. Panics if the socket closes.
    pub async fn until(&mut self, done: impl Fn(&Client) -> bool) {
        while !done(self) {
            match self.next().await {
                Seen::Messages(messages) => self.apply(messages).await,
                Seen::Closed(code) => panic!("socket closed with {code:?}"),
            }
        }
    }

    /// Waits for the socket to close and returns the close code.
    pub async fn closed(&mut self) -> Option<u16> {
        loop {
            match self.next().await {
                Seen::Messages(messages) => self.apply(messages).await,
                Seen::Closed(code) => return code,
            }
        }
    }

    pub async fn apply(&mut self, messages: Vec<Message>) {
        for message in messages {
            match message {
                Message::Sync(SyncMessage::SyncStep1(sv)) => {
                    let update = self.doc.transact().encode_state_as_update_v1(&sv);
                    self.send(protocol::sync_step2(update)).await;
                }
                Message::Sync(SyncMessage::SyncStep2(update)) => {
                    self.apply_update(&update);
                    self.events.push(json!({"type": "_synced"}));
                }
                Message::Sync(SyncMessage::Update(update)) => self.apply_update(&update),
                Message::Awareness(update) => {
                    for (client, entry) in update.clients {
                        if &*entry.json == "null" {
                            self.presence.remove(&client.get());
                        } else {
                            self.presence.insert(client.get(), entry.json);
                        }
                    }
                }
                Message::Custom(EVENT_TAG, json) => {
                    self.events.push(serde_json::from_slice(&json).unwrap());
                }
                _ => {}
            }
        }
    }

    pub fn apply_update(&self, update: &[u8]) {
        self.doc
            .transact_mut()
            .apply_update(Update::decode_v1(update).unwrap())
            .unwrap();
    }

    pub fn text(&self, doc: Uuid) -> String {
        let text = self.doc.get_or_insert_text(text_name(doc).as_str());
        text.get_string(&self.doc.transact())
    }

    /// Edits locally and sends the change.
    pub async fn insert(&mut self, doc: Uuid, index: u32, chunk: &str) {
        let text = self.doc.get_or_insert_text(text_name(doc).as_str());
        let before = self.doc.transact().state_vector();
        text.insert(&mut self.doc.transact_mut(), index, chunk);
        let update = self.doc.transact().encode_state_as_update_v1(&before);
        self.send(protocol::sync_update(update)).await;
    }

    pub async fn set_presence(&mut self, client: u64, clock: u32, json: &str) {
        let update = AwarenessUpdate {
            clients: HashMap::from([(
                ClientID::new(client),
                AwarenessUpdateEntry {
                    clock,
                    json: json.into(),
                },
            )]),
        };
        self.send(protocol::awareness(update)).await;
    }

    pub fn last_event(&self, kind: &str) -> Option<&Value> {
        self.events.iter().rev().find(|e| e["type"] == kind)
    }
}

pub async fn wait_unloaded(app: &TestApp) {
    for _ in 0..100 {
        if app.state.hub().documents() == 0 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the live document was not unloaded");
}
