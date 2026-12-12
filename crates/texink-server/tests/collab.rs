#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The collaboration socket end to end: a real listener, real WebSockets
//! and a `yrs` client speaking y-sync, as the browser's Yjs does.

mod common;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::http::StatusCode;
use common::TestApp;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use sqlx::PgPool;
use texink_collab::protocol::{self, EVENT_TAG};
use texink_collab::text::text_name;
use texink_db::projects::DbRole;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message as WsMessage;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};
use uuid::Uuid;
use yrs::sync::awareness::AwarenessUpdateEntry;
use yrs::sync::{AwarenessUpdate, Message, SyncMessage};
use yrs::updates::decoder::Decode;
use yrs::{ClientID, Doc, GetString, ReadTxn, Text, Transact, Update};

const WAIT: Duration = Duration::from_secs(5);

async fn serve(app: &TestApp) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = app.router.clone();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    tokio::spawn(app.state.hub().clone().listen());
    // Let the listener subscribe before tests write.
    tokio::time::sleep(Duration::from_millis(100)).await;
    addr
}

async fn user_id(app: &TestApp, token: &str) -> Uuid {
    let (_, me) = app.get("/api/v1/me", Some(token)).await;
    me["id"].as_str().unwrap().parse().unwrap()
}

async fn new_project(app: &TestApp, token: &str) -> Uuid {
    let (status, p) = app
        .post("/api/v1/projects", Some(token), json!({"name": "Live"}))
        .await;
    assert_eq!(status, StatusCode::CREATED);
    p["id"].as_str().unwrap().parse().unwrap()
}

async fn new_doc(app: &TestApp, token: &str, project: Uuid, name: &str, text: &str) -> Uuid {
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

async fn stored_text(app: &TestApp, token: &str, project: Uuid, doc: Uuid) -> String {
    let (status, content) = app
        .get(
            &format!("/api/v1/projects/{project}/files/{doc}/content"),
            Some(token),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    content["text"].as_str().unwrap().to_owned()
}

async fn collab_token(app: &TestApp, bearer: &str, project: Uuid) -> (StatusCode, Value) {
    app.post(
        &format!("/api/v1/projects/{project}/collab-token"),
        Some(bearer),
        json!({}),
    )
    .await
}

/// What a client saw.
#[derive(Debug)]
enum Seen {
    Messages(Vec<Message>),
    Closed(Option<u16>),
}

struct Client {
    ws: WebSocketStream<MaybeTlsStream<TcpStream>>,
    doc: Doc,
    events: Vec<Value>,
    presence: HashMap<u64, Arc<str>>,
}

impl Client {
    /// Opens a socket and completes the y-sync handshake.
    async fn connect(addr: SocketAddr, token: &str) -> Client {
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

    fn synced_once(&self) -> bool {
        self.events.iter().any(|e| e["type"] == "_synced")
    }

    async fn send(&mut self, frame: Vec<u8>) {
        self.ws.send(WsMessage::Binary(frame.into())).await.unwrap();
    }

    async fn next(&mut self) -> Seen {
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
    async fn until(&mut self, done: impl Fn(&Client) -> bool) {
        while !done(self) {
            match self.next().await {
                Seen::Messages(messages) => self.apply(messages).await,
                Seen::Closed(code) => panic!("socket closed with {code:?}"),
            }
        }
    }

    /// Waits for the socket to close and returns the close code.
    async fn closed(&mut self) -> Option<u16> {
        loop {
            match self.next().await {
                Seen::Messages(messages) => self.apply(messages).await,
                Seen::Closed(code) => return code,
            }
        }
    }

    async fn apply(&mut self, messages: Vec<Message>) {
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

    fn apply_update(&self, update: &[u8]) {
        self.doc
            .transact_mut()
            .apply_update(Update::decode_v1(update).unwrap())
            .unwrap();
    }

    fn text(&self, doc: Uuid) -> String {
        let text = self.doc.get_or_insert_text(text_name(doc).as_str());
        text.get_string(&self.doc.transact())
    }

    /// Edits locally and sends the change.
    async fn insert(&mut self, doc: Uuid, index: u32, chunk: &str) {
        let text = self.doc.get_or_insert_text(text_name(doc).as_str());
        let before = self.doc.transact().state_vector();
        text.insert(&mut self.doc.transact_mut(), index, chunk);
        let update = self.doc.transact().encode_state_as_update_v1(&before);
        self.send(protocol::sync_update(update)).await;
    }

    async fn set_presence(&mut self, client: u64, clock: u32, json: &str) {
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

    fn last_event(&self, kind: &str) -> Option<&Value> {
        self.events.iter().rev().find(|e| e["type"] == kind)
    }
}

async fn wait_unloaded(app: &TestApp) {
    for _ in 0..100 {
        if app.state.hub().documents() == 0 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the live document was not unloaded");
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn editors_share_edits_and_they_are_saved(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    let addr = serve(&app).await;
    let alice = app.login("alice");
    let bob = app.login("bob");
    let bob_id = user_id(&app, &bob).await;
    let project = new_project(&app, &alice).await;
    let doc = new_doc(&app, &alice, project, "main.tex", "Hello").await;
    app.db
        .projects()
        .upsert_member(project, bob_id, DbRole::Editor)
        .await
        .unwrap();

    let (_, token) = collab_token(&app, &alice, project).await;
    assert_eq!(token["role"], "owner");
    let mut a = Client::connect(addr, token["token"].as_str().unwrap()).await;
    let (_, token) = collab_token(&app, &bob, project).await;
    let mut b = Client::connect(addr, token["token"].as_str().unwrap()).await;
    assert_eq!(a.text(doc), "Hello");
    assert_eq!(b.text(doc), "Hello");
    assert_eq!(b.last_event("hello").unwrap()["role"], "editor");
    assert_eq!(b.last_event("hello").unwrap()["read_only"], false);

    a.insert(doc, 5, " world").await;
    b.until(|c| c.text(doc) == "Hello world").await;
    b.insert(doc, 0, ">> ").await;
    a.until(|c| c.text(doc) == ">> Hello world").await;

    // Edits reach storage within a flush interval.
    for _ in 0..50 {
        if stored_text(&app, &alice, project, doc).await == ">> Hello world" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(
        stored_text(&app, &alice, project, doc).await,
        ">> Hello world"
    );

    // Many edits fold the log into the snapshot.
    for i in 0..20 {
        a.insert(doc, 0, &i.to_string()).await;
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let expected = a.text(doc);
    b.until(|c| c.text(doc) == expected).await;

    // Everyone leaves: the room saves and unloads; reopening shows the text.
    drop(a);
    drop(b);
    wait_unloaded(&app).await;
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM collab_updates WHERE project_id = $1")
        .bind(project)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(rows, 0, "the log is folded into the snapshot on unload");
    assert_eq!(stored_text(&app, &alice, project, doc).await, expected);
    let (_, token) = collab_token(&app, &bob, project).await;
    let b = Client::connect(addr, token["token"].as_str().unwrap()).await;
    assert_eq!(b.text(doc), expected);
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn viewers_and_reviewers_cannot_edit(pool: PgPool) {
    let app = TestApp::new(pool);
    let addr = serve(&app).await;
    let alice = app.login("alice");
    let carol = app.login("carol");
    let rita = app.login("rita");
    let carol_id = user_id(&app, &carol).await;
    let rita_id = user_id(&app, &rita).await;
    let project = new_project(&app, &alice).await;
    let doc = new_doc(&app, &alice, project, "main.tex", "Text").await;
    let projects = app.db.projects();
    projects
        .upsert_member(project, carol_id, DbRole::Viewer)
        .await
        .unwrap();
    projects
        .upsert_member(project, rita_id, DbRole::Reviewer)
        .await
        .unwrap();

    let (_, token) = collab_token(&app, &alice, project).await;
    let mut a = Client::connect(addr, token["token"].as_str().unwrap()).await;
    for (bearer, role) in [(&carol, "viewer"), (&rita, "reviewer")] {
        let (_, token) = collab_token(&app, bearer, project).await;
        assert_eq!(token["role"], role);
        let mut c = Client::connect(addr, token["token"].as_str().unwrap()).await;
        assert_eq!(c.last_event("hello").unwrap()["read_only"], true);
        c.insert(doc, 0, "vandal ").await;
        c.until(|c| c.last_event("error").is_some()).await;
        assert_eq!(c.last_event("error").unwrap()["code"], "forbidden");
        // They still follow the owner's edits.
        let len = a.text(doc).len() as u32;
        a.insert(doc, len, "!").await;
        let expected = a.text(doc);
        c.until(|c| c.text(doc).ends_with(&expected)).await;
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(stored_text(&app, &alice, project, doc).await, "Text!!");
    assert_eq!(a.text(doc), "Text!!");
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn sockets_need_a_valid_token_and_membership(pool: PgPool) {
    let app = TestApp::new(pool);
    let addr = serve(&app).await;
    let alice = app.login("alice");
    let bob = app.login("bob");
    let bob_id = user_id(&app, &bob).await;
    let project = new_project(&app, &alice).await;

    let status_of = |url: String| async move {
        match tokio_tungstenite::connect_async(url).await {
            Ok(_) => StatusCode::SWITCHING_PROTOCOLS,
            Err(tokio_tungstenite::tungstenite::Error::Http(response)) => {
                StatusCode::from_u16(response.status().as_u16()).unwrap()
            }
            Err(error) => panic!("{error}"),
        }
    };
    assert_eq!(
        status_of(format!("ws://{addr}/collab")).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        status_of(format!("ws://{addr}/collab?token=ctk1.e30.AAAA")).await,
        StatusCode::UNAUTHORIZED
    );
    // Outsiders get no token.
    let (status, _) = collab_token(&app, &bob, project).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // A token stops working once its holder is removed.
    let projects = app.db.projects();
    projects
        .upsert_member(project, bob_id, DbRole::Editor)
        .await
        .unwrap();
    let (_, token) = collab_token(&app, &bob, project).await;
    projects.remove_member(project, bob_id).await.unwrap();
    assert_eq!(
        status_of(format!(
            "ws://{addr}/collab?token={}",
            token["token"].as_str().unwrap()
        ))
        .await,
        StatusCode::FORBIDDEN
    );
    // Read-only API tokens open viewer sockets.
    let (status, pat) = app
        .post(
            "/api/v1/me/tokens",
            Some(&alice),
            json!({"name": "ro", "scope": "read"}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{pat}");
    let (status, token) = collab_token(&app, pat["token"].as_str().unwrap(), project).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(token["role"], "viewer");
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn role_changes_removals_and_bans_apply_to_open_sockets(pool: PgPool) {
    let app = TestApp::new(pool);
    let addr = serve(&app).await;
    let alice = app.login("alice");
    let bob = app.login("bob");
    let dave = app.login("dave");
    let bob_id = user_id(&app, &bob).await;
    let dave_id = user_id(&app, &dave).await;
    let project = new_project(&app, &alice).await;
    let doc = new_doc(&app, &alice, project, "main.tex", "").await;
    let projects = app.db.projects();
    for user in [bob_id, dave_id] {
        projects
            .upsert_member(project, user, DbRole::Editor)
            .await
            .unwrap();
    }
    let (_, token) = collab_token(&app, &bob, project).await;
    let mut b = Client::connect(addr, token["token"].as_str().unwrap()).await;
    let (_, token) = collab_token(&app, &dave, project).await;
    let mut d = Client::connect(addr, token["token"].as_str().unwrap()).await;

    projects
        .upsert_member(project, bob_id, DbRole::Viewer)
        .await
        .unwrap();
    b.until(|c| c.last_event("role").is_some()).await;
    assert_eq!(b.last_event("role").unwrap()["role"], "viewer");
    assert_eq!(b.last_event("role").unwrap()["read_only"], true);
    b.insert(doc, 0, "no").await;
    b.until(|c| c.last_event("error").is_some()).await;

    projects.remove_member(project, bob_id).await.unwrap();
    assert_eq!(b.closed().await, Some(protocol::close::FORBIDDEN));

    app.db.users().set_ban(dave_id, Some("spam")).await.unwrap();
    assert_eq!(d.closed().await, Some(protocol::close::FORBIDDEN));
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn files_created_through_the_api_reach_open_sockets(pool: PgPool) {
    let app = TestApp::new(pool);
    let addr = serve(&app).await;
    let alice = app.login("alice");
    let project = new_project(&app, &alice).await;
    let (_, token) = collab_token(&app, &alice, project).await;
    let mut a = Client::connect(addr, token["token"].as_str().unwrap()).await;
    let doc = new_doc(&app, &alice, project, "chapter.tex", "From the API").await;
    a.until(|c| c.text(doc) == "From the API").await;
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn presence_is_relayed_and_cannot_be_spoofed(pool: PgPool) {
    let app = TestApp::new(pool);
    let addr = serve(&app).await;
    let alice = app.login("alice");
    let bob = app.login("bob");
    let bob_id = user_id(&app, &bob).await;
    let project = new_project(&app, &alice).await;
    app.db
        .projects()
        .upsert_member(project, bob_id, DbRole::Editor)
        .await
        .unwrap();
    let (_, token) = collab_token(&app, &alice, project).await;
    let mut a = Client::connect(addr, token["token"].as_str().unwrap()).await;
    let (_, token) = collab_token(&app, &bob, project).await;
    let mut b = Client::connect(addr, token["token"].as_str().unwrap()).await;

    a.set_presence(111, 1, r#"{"name":"Alice"}"#).await;
    b.until(|c| c.presence.contains_key(&111)).await;

    // Bob cannot overwrite Alice's presence; his own goes through.
    b.set_presence(111, 9, r#"{"name":"Mallory"}"#).await;
    b.set_presence(222, 1, r#"{"name":"Bob"}"#).await;
    a.until(|c| c.presence.contains_key(&222)).await;
    assert!(!a.presence.contains_key(&111) || &*a.presence[&111] != r#"{"name":"Mallory"}"#);
    assert_eq!(&*b.presence[&111], r#"{"name":"Alice"}"#);

    // A late joiner gets everyone's presence; a leaver's is removed.
    let (_, token) = collab_token(&app, &alice, project).await;
    let c = Client::connect(addr, token["token"].as_str().unwrap()).await;
    let mut c = c;
    c.until(|c| c.presence.len() == 2).await;
    drop(a);
    b.until(|c| !c.presence.contains_key(&111)).await;
    c.until(|c| !c.presence.contains_key(&111)).await;
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn shutdown_saves_and_closes_sockets(pool: PgPool) {
    let app = TestApp::new(pool);
    let addr = serve(&app).await;
    let alice = app.login("alice");
    let project = new_project(&app, &alice).await;
    let doc = new_doc(&app, &alice, project, "main.tex", "").await;
    let (_, token) = collab_token(&app, &alice, project).await;
    let mut a = Client::connect(addr, token["token"].as_str().unwrap()).await;
    a.insert(doc, 0, "saved on shutdown").await;
    // Make sure the server applied it before shutting down.
    let (_, token) = collab_token(&app, &alice, project).await;
    let mut watcher = Client::connect(addr, token["token"].as_str().unwrap()).await;
    watcher.until(|c| c.text(doc) == "saved on shutdown").await;

    app.state.hub().shutdown().await;
    assert_eq!(a.closed().await, Some(protocol::close::RESTART));
    assert_eq!(app.state.hub().documents(), 0);
    assert_eq!(
        stored_text(&app, &alice, project, doc).await,
        "saved on shutdown"
    );
    // New sockets are refused while shutting down.
    let (_, token) = collab_token(&app, &alice, project).await;
    let refused = tokio_tungstenite::connect_async(format!(
        "ws://{addr}/collab?token={}",
        token["token"].as_str().unwrap()
    ))
    .await;
    assert!(refused.is_err());
}
