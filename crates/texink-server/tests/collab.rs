#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The collaboration socket end to end on one server: real WebSockets and a
//! `yrs` client speaking y-sync, as the browser's Yjs does.

mod common;

use std::time::Duration;

use axum::http::StatusCode;
use common::collab_client::*;
use serde_json::json;
use sqlx::PgPool;
use texink_collab::protocol;
use texink_db::projects::DbRole;

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn editors_share_edits_and_they_are_saved(pool: PgPool) {
    let (app, addr) = start(pool.clone()).await;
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
    let (app, addr) = start(pool).await;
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
    let (app, addr) = start(pool).await;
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
    let (app, addr) = start(pool).await;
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
    let (app, addr) = start(pool).await;
    let alice = app.login("alice");
    let project = new_project(&app, &alice).await;
    let (_, token) = collab_token(&app, &alice, project).await;
    let mut a = Client::connect(addr, token["token"].as_str().unwrap()).await;
    let doc = new_doc(&app, &alice, project, "chapter.tex", "From the API").await;
    a.until(|c| c.text(doc) == "From the API").await;
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn presence_is_relayed_and_cannot_be_spoofed(pool: PgPool) {
    let (app, addr) = start(pool).await;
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
    let (app, addr) = start(pool).await;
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

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn reviewers_suggest_through_the_server_and_editors_accept(pool: PgPool) {
    use texink_collab::suggestions::{self, NewSuggestion};
    use yrs::updates::decoder::Decode;
    use yrs::{ReadTxn, Transact};

    let (app, addr) = start(pool).await;
    let alice = app.login("alice");
    let rita = app.login("rita");
    let carol = app.login("carol");
    let rita_id = user_id(&app, &rita).await;
    let carol_id = user_id(&app, &carol).await;
    let project = new_project(&app, &alice).await;
    let doc = new_doc(&app, &alice, project, "main.tex", "The answer is 41.").await;
    let projects = app.db.projects();
    projects
        .upsert_member(project, rita_id, DbRole::Reviewer)
        .await
        .unwrap();
    projects
        .upsert_member(project, carol_id, DbRole::Viewer)
        .await
        .unwrap();

    let (_, token) = collab_token(&app, &alice, project).await;
    let mut a = Client::connect(addr, token["token"].as_str().unwrap()).await;
    let (_, token) = collab_token(&app, &rita, project).await;
    let mut r = Client::connect(addr, token["token"].as_str().unwrap()).await;

    // Rita builds the suggestion on a scratch copy of her document and sends it.
    let scratch = yrs::Doc::new();
    scratch
        .transact_mut()
        .apply_update(yrs::Update::decode_v1(&suggestions::state(&r.doc)).unwrap())
        .unwrap();
    suggestions::create(
        &scratch,
        &NewSuggestion {
            file: doc,
            from: 14,
            to: 16,
            insert: "42",
            // The server replaces a forged author with the socket's user.
            author_id: uuid::Uuid::now_v7(),
            author_name: "Rita",
            origin: None,
        },
    )
    .unwrap();
    let suggestion = suggestions::list(&scratch).pop().unwrap();
    let event = |value: serde_json::Value| protocol::raw_event(value.to_string().as_bytes());
    r.send(event(json!({"type": "suggest", "suggestion": suggestion})))
        .await;

    // Everyone gets it, attributed to Rita; the text is unchanged.
    a.until(|c| !suggestions::list(&c.doc).is_empty()).await;
    let seen = suggestions::list(&a.doc).pop().unwrap();
    assert_eq!(seen.author_id, rita_id);
    assert_eq!(seen.insert, "42");
    r.until(|c| !suggestions::list(&c.doc).is_empty()).await;
    assert_eq!(a.text(doc), "The answer is 41.");

    // A viewer cannot suggest; a reviewer cannot touch others' suggestions.
    let (_, token) = collab_token(&app, &carol, project).await;
    let mut c = Client::connect(addr, token["token"].as_str().unwrap()).await;
    c.send(event(json!({"type": "unsuggest", "id": seen.id})))
        .await;
    c.until(|c| c.last_event("error").is_some()).await;
    assert_eq!(c.last_event("error").unwrap()["code"], "forbidden");
    let mut bad = seen.clone();
    bad.start = "AAAA".into();
    r.send(event(json!({"type": "suggest", "suggestion": bad})))
        .await;
    r.until(|c| c.last_event("error").is_some()).await;
    assert_eq!(r.last_event("error").unwrap()["code"], "bad_suggestion");

    // Alice (an editor) accepts it in her document; the change reaches everyone.
    let before = a.doc.transact().state_vector();
    suggestions::accept(&a.doc, seen.id).unwrap().unwrap();
    let update = a.doc.transact().encode_state_as_update_v1(&before);
    a.send(protocol::sync_update(update)).await;
    r.until(|c| c.text(doc) == "The answer is 42.").await;
    assert!(suggestions::list(&r.doc).is_empty());
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(
        stored_text(&app, &alice, project, doc).await,
        "The answer is 42."
    );
}
