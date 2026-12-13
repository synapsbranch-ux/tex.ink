#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Project chat: history pages, mentions, unread counters, edit, delete,
//! permissions and live `chat` events.

mod common;

use std::time::Duration;

use axum::http::{Method, StatusCode};
use common::collab_client::{Client, collab_token, new_project, start, user_id};
use serde_json::json;
use sqlx::PgPool;
use texink_db::projects::DbRole;

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn project_chat_works_end_to_end(pool: PgPool) {
    let (app, addr) = start(pool).await;
    tokio::spawn(texink_server::events::forward_compile_events(
        app.state.clone(),
    ));
    tokio::time::sleep(Duration::from_millis(100)).await;

    let owner = app.login("olga");
    let viewer = app.login("vic");
    let stranger = app.login("sam");
    let project = new_project(&app, &owner).await;
    let owner_id = user_id(&app, &owner).await;
    let viewer_id = user_id(&app, &viewer).await;
    let stranger_id = user_id(&app, &stranger).await;
    app.db
        .projects()
        .upsert_member(project, viewer_id, DbRole::Viewer)
        .await
        .unwrap();
    let base = format!("/api/v1/projects/{project}/chat");

    let (_, collab) = collab_token(&app, &viewer, project).await;
    let mut client = Client::connect(addr, collab["token"].as_str().unwrap()).await;

    // An empty chat; strangers see nothing and cannot write.
    let (status, page) = app.get(&base, Some(&viewer)).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    assert_eq!(page["messages"], json!([]));
    assert_eq!(page["unread"]["unread"], 0);
    let (status, _) = app.get(&base, Some(&stranger)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = app
        .post(&base, Some(&stranger), json!({"body": "hi"}))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // The owner writes, mentioning the viewer; the viewer hears it live.
    let (status, first) = app
        .post(
            &base,
            Some(&owner),
            json!({"body": "  Hi @User vic, see section 2  ", "mentions": [viewer_id, viewer_id]}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{first}");
    assert_eq!(first["body"], "Hi @User vic, see section 2");
    assert_eq!(first["author_name"], "User olga");
    assert_eq!(first["mentions"], json!([viewer_id]));
    let first_id = first["id"].as_str().unwrap().to_owned();
    client
        .until(|c| {
            c.events
                .iter()
                .any(|e| e["type"] == "chat" && e["message_id"] == first_id.as_str())
        })
        .await;

    // Unread for the viewer (with one mention), not for the author.
    let (_, unread) = app.get(&format!("{base}/unread"), Some(&viewer)).await;
    assert_eq!(unread["unread"], 1);
    assert_eq!(unread["mentions"], 1);
    let (_, unread) = app.get(&format!("{base}/unread"), Some(&owner)).await;
    assert_eq!(unread["unread"], 0);

    // Viewers chat too. Bad input is refused.
    let (status, reply) = app
        .post(&base, Some(&viewer), json!({"body": "Thanks!"}))
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, _) = app.post(&base, Some(&viewer), json!({"body": "   "})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = app
        .post(&base, Some(&viewer), json!({"body": "x".repeat(4001)}))
        .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    let (status, _) = app
        .post(
            &base,
            Some(&viewer),
            json!({"body": "hey", "mentions": [stranger_id]}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Reading moves the marker forward only, never past the newest.
    let seq = reply["seq"].as_i64().unwrap();
    let (status, unread) = app
        .post(
            &format!("{base}/read"),
            Some(&owner),
            json!({"seq": seq + 100}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(unread["unread"], 0);
    assert_eq!(unread["last_read_seq"], seq);
    let (_, unread) = app
        .post(&format!("{base}/read"), Some(&owner), json!({"seq": 0}))
        .await;
    assert_eq!(unread["last_read_seq"], seq);
    // Posting marks one's own message read.
    let (_, unread) = app.get(&format!("{base}/unread"), Some(&viewer)).await;
    assert_eq!(unread["unread"], 0);

    // Only the author edits; the owner may delete anyone's message.
    let (status, edited) = app
        .call(
            Method::PATCH,
            &format!("{base}/{first_id}"),
            Some(&owner),
            Some(json!({"body": "See section 3"})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(edited["body"], "See section 3");
    assert!(edited["edited_at"].is_string());
    let (status, _) = app
        .call(
            Method::PATCH,
            &format!("{base}/{first_id}"),
            Some(&viewer),
            Some(json!({"body": "hacked"})),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = app
        .delete(&format!("{base}/{first_id}"), Some(&viewer))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let reply_id = reply["id"].as_str().unwrap();
    let (status, _) = app
        .delete(&format!("{base}/{reply_id}"), Some(&owner))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    client
        .until(|c| {
            c.events
                .iter()
                .any(|e| e["type"] == "chat" && e["message_id"] == reply_id && e["deleted"] == true)
        })
        .await;

    // History pages: newest 50 first, then older ones, then catch-up.
    for i in 0..60 {
        app.db
            .chat()
            .post(project, owner_id, &format!("note {i}"), &[])
            .await
            .unwrap();
    }
    let (_, page) = app.get(&base, Some(&viewer)).await;
    let messages = page["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 50);
    assert_eq!(page["more"], true);
    assert_eq!(page["unread"]["unread"], 60);
    let oldest = messages[0]["seq"].as_i64().unwrap();
    let (_, older) = app
        .get(&format!("{base}?before={oldest}"), Some(&viewer))
        .await;
    assert_eq!(older["more"], false);
    assert_eq!(older["messages"][0]["body"], "See section 3");
    let newest = messages[49]["seq"].as_i64().unwrap();
    let (_, after) = app
        .get(&format!("{base}?after={newest}"), Some(&viewer))
        .await;
    assert_eq!(after["messages"], json!([]));

    // Sending is rate limited per account.
    let mut limited = false;
    for _ in 0..40 {
        let (status, _) = app
            .post(&base, Some(&viewer), json!({"body": "spam"}))
            .await;
        if status == StatusCode::TOO_MANY_REQUESTS {
            limited = true;
            break;
        }
    }
    assert!(limited);
}
