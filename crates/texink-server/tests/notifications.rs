#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Notifications: mentions in comments and chat, assignments, invitations,
//! role changes, transfers and suggestion decisions; the live stream;
//! read state; preferences; email digests; banners.

mod common;

use std::time::Duration;

use axum::http::{Method, StatusCode};
use common::collab_client::{new_doc, new_project, start_with, user_id};
use serde_json::{Value, json};
use sqlx::PgPool;
use texink_config::Config;
use texink_db::projects::DbRole;

/// Reads `/me/events` until an event of this type arrives.
async fn next_event(response: &mut reqwest::Response, kind: &str) -> Value {
    let mut buffer = String::new();
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let chunk = response.chunk().await.unwrap().expect("stream ended");
            buffer.push_str(&String::from_utf8_lossy(&chunk));
            while let Some(end) = buffer.find("\n\n") {
                let block: String = buffer.drain(..end + 2).collect();
                for line in block.lines() {
                    if let Some(data) = line.strip_prefix("data: ") {
                        let event: Value = serde_json::from_str(data).unwrap();
                        if event["type"] == kind {
                            return event;
                        }
                    }
                }
            }
        }
    })
    .await
    .expect("no such event")
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn notifications_work_end_to_end(pool: PgPool) {
    let mail = std::env::temp_dir().join(format!("texink-mail-{}", uuid::Uuid::now_v7()));
    let mut config = Config::default();
    config.mail.file_dir = mail.clone();
    let (app, addr) = start_with(pool, config).await;
    tokio::spawn(texink_server::events::forward_compile_events(
        app.state.clone(),
    ));
    tokio::time::sleep(Duration::from_millis(150)).await;

    let owner = app.login("olga");
    let eve = app.login("eve");
    let owner_id = user_id(&app, &owner).await;
    let eve_id = user_id(&app, &eve).await;
    let project = new_project(&app, &owner).await;
    let doc = new_doc(&app, &owner, project, "main.tex", "Hello world\n").await;
    app.db
        .projects()
        .upsert_member(project, eve_id, DbRole::Editor)
        .await
        .unwrap();

    // Eve's tab listens.
    let client = reqwest::Client::new();
    let mut stream = client
        .get(format!("http://{addr}/api/v1/me/events"))
        .bearer_auth(&eve)
        .send()
        .await
        .unwrap();
    assert_eq!(stream.status(), StatusCode::OK);
    next_event(&mut stream, "ready").await;

    // A mention in the chat reaches Eve live; the author gets nothing.
    let (status, _) = app
        .post(
            &format!("/api/v1/projects/{project}/chat"),
            Some(&owner),
            json!({"body": "@User eve please look", "mentions": [eve_id, owner_id]}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    next_event(&mut stream, "notification").await;
    let (_, page) = app.get("/api/v1/me/notifications", Some(&eve)).await;
    assert_eq!(page["unread"], 1);
    let first = &page["items"][0];
    assert_eq!(first["kind"], "mention");
    assert_eq!(first["actor_name"], "User olga");
    assert!(
        first["title"]
            .as_str()
            .unwrap()
            .contains("mentioned you in the chat")
    );
    assert_eq!(first["body"], "@User eve please look");
    assert_eq!(first["url"], format!("/project/{project}?panel=chat"));
    let (_, mine) = app.get("/api/v1/me/notifications", Some(&owner)).await;
    assert_eq!(mine["unread"], 0);

    // A comment mention and an assignment.
    let (status, thread) = app
        .post(
            &format!("/api/v1/projects/{project}/comments"),
            Some(&owner),
            json!({"file_id": doc, "start": "AQIDBA==", "end": "BQYHCA==", "quote": "Hello",
                   "body": "check this @User eve", "mentions": [eve_id]}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let thread_id = thread["id"].as_str().unwrap();
    app.call(
        Method::PATCH,
        &format!("/api/v1/projects/{project}/comments/{thread_id}"),
        Some(&owner),
        Some(json!({"assignee_id": eve_id})),
    )
    .await;
    let (_, page) = app.get("/api/v1/me/notifications", Some(&eve)).await;
    assert_eq!(page["unread"], 3);
    assert_eq!(page["items"][0]["kind"], "assigned");
    assert_eq!(page["items"][0]["body"], "Hello");
    assert_eq!(
        page["items"][0]["url"],
        format!("/project/{project}?panel=review&thread={thread_id}")
    );

    // Suggestion decisions, summed per author; members only.
    let (status, _) = app
        .post(
            &format!("/api/v1/projects/{project}/suggestions/decided"),
            Some(&owner),
            json!({"accepted": [eve_id, eve_id], "rejected": [eve_id, uuid::Uuid::now_v7()]}),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, page) = app.get("/api/v1/me/notifications", Some(&eve)).await;
    assert!(
        page["items"][0]["title"]
            .as_str()
            .unwrap()
            .contains("accepted 2 and rejected 1 of your suggestions")
    );

    // Read one, then all; the stream says so.
    let id = page["items"][0]["id"].as_str().unwrap();
    let (_, unread) = app
        .post(
            "/api/v1/me/notifications/read",
            Some(&eve),
            json!({"ids": [id]}),
        )
        .await;
    assert_eq!(unread["unread"], 3);
    next_event(&mut stream, "notification_read").await;
    // Not someone else's.
    let (_, unread) = app
        .post(
            "/api/v1/me/notifications/read",
            Some(&owner),
            json!({"ids": [page["items"][1]["id"]]}),
        )
        .await;
    assert_eq!(unread["unread"], 0);
    let (_, page) = app.get("/api/v1/me/notifications", Some(&eve)).await;
    assert_eq!(page["unread"], 3);

    // Paging.
    let (_, older) = app
        .get(
            &format!(
                "/api/v1/me/notifications?before={}&limit=2",
                page["items"][1]["id"].as_str().unwrap()
            ),
            Some(&eve),
        )
        .await;
    assert_eq!(older["items"].as_array().unwrap().len(), 2);
    assert_eq!(older["items"][0]["id"], page["items"][2]["id"]);

    // The digest emails unread mentions and assignments (not the read
    // suggestion notice, whose email is off by default) once.
    let sent =
        texink_api::notify::send_digests(&app.db, app.state.mailer(), "https://tex.example", 0)
            .await
            .unwrap();
    assert_eq!(sent, 1);
    let emails: Vec<String> = std::fs::read_dir(&mail)
        .unwrap()
        .map(|e| std::fs::read_to_string(e.unwrap().path()).unwrap())
        .collect();
    assert_eq!(emails.len(), 1);
    let email = emails[0]
        .replace("=\r\n", "")
        .replace("=\n", "")
        .replace("=3D", "=");
    assert!(email.contains("To: eve@example.com"));
    assert!(email.contains("3 new notifications on TexInk"));
    assert!(email.contains("mentioned you in the chat"));
    let again =
        texink_api::notify::send_digests(&app.db, app.state.mailer(), "https://tex.example", 0)
            .await
            .unwrap();
    assert_eq!(again, 0);

    // Preferences: mentions off entirely means nothing is stored.
    let (status, prefs) = app
        .call(
            Method::PUT,
            "/api/v1/me/notifications/preferences",
            Some(&eve),
            Some(json!([{"kind": "mention", "in_app": false, "email": false}])),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{prefs}");
    let mention = prefs
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["kind"] == "mention")
        .unwrap();
    assert_eq!(mention["in_app"], false);
    let (status, _) = app
        .call(
            Method::PUT,
            "/api/v1/me/notifications/preferences",
            Some(&eve),
            Some(json!([{"kind": "nonsense", "in_app": true, "email": true}])),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    app.post(
        &format!("/api/v1/projects/{project}/chat"),
        Some(&owner),
        json!({"body": "again @User eve", "mentions": [eve_id]}),
    )
    .await;
    let (_, page) = app.get("/api/v1/me/notifications", Some(&eve)).await;
    assert_eq!(page["items"].as_array().unwrap().len(), 4);

    // Viewers cannot report decisions; role changes and transfers notify.
    let (_, _) = app
        .call(
            Method::PATCH,
            &format!("/api/v1/projects/{project}/members/{eve_id}"),
            Some(&owner),
            Some(json!({"role": "viewer"})),
        )
        .await;
    let (status, _) = app
        .post(
            &format!("/api/v1/projects/{project}/suggestions/decided"),
            Some(&eve),
            json!({"accepted": [owner_id]}),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = app
        .post(
            &format!("/api/v1/projects/{project}/transfer"),
            Some(&owner),
            json!({"user_id": eve_id}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (_, page) = app.get("/api/v1/me/notifications", Some(&eve)).await;
    assert_eq!(page["items"][0]["kind"], "transfer");
    assert_eq!(page["items"][1]["kind"], "role");

    // Banners reach every open stream.
    let id = app
        .db
        .notifications()
        .publish_banner("Maintenance at 22:00 UTC", "warning", None, None, "test")
        .await
        .unwrap();
    next_event(&mut stream, "banner").await;
    let (_, banners) = app.get("/api/v1/banners", Some(&eve)).await;
    assert_eq!(banners[0]["id"], id.to_string());
    assert_eq!(banners[0]["level"], "warning");
    app.db.notifications().clear_banners().await.unwrap();
    let (_, banners) = app.get("/api/v1/banners", Some(&eve)).await;
    assert_eq!(banners, json!([]));
}
