#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Review comments: threads, replies, resolve, assign, mentions, edit,
//! delete, permissions and live `comment` events.

mod common;

use std::time::Duration;

use axum::http::{Method, StatusCode};
use common::collab_client::{Client, collab_token, new_doc, new_project, start, user_id};
use serde_json::{Value, json};
use sqlx::PgPool;
use texink_db::projects::DbRole;

fn thread_body(file: uuid::Uuid, body: &str) -> Value {
    json!({"file_id": file, "start": "AQIDBA==", "end": "BQYHCA==", "quote": "Hello", "body": body})
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn comment_threads_work_end_to_end(pool: PgPool) {
    let (app, addr) = start(pool).await;
    tokio::spawn(texink_server::events::forward_compile_events(
        app.state.clone(),
    ));
    tokio::time::sleep(Duration::from_millis(100)).await;

    let owner = app.login("olga");
    let reviewer = app.login("rita");
    let viewer = app.login("vic");
    let stranger = app.login("sam");
    let project = new_project(&app, &owner).await;
    let doc = new_doc(&app, &owner, project, "main.tex", "Hello world\n").await;
    let owner_id = user_id(&app, &owner).await;
    let reviewer_id = user_id(&app, &reviewer).await;
    let viewer_id = user_id(&app, &viewer).await;
    let stranger_id = user_id(&app, &stranger).await;
    let projects = app.db.projects();
    projects
        .upsert_member(project, reviewer_id, DbRole::Reviewer)
        .await
        .unwrap();
    projects
        .upsert_member(project, viewer_id, DbRole::Viewer)
        .await
        .unwrap();

    let (_, collab) = collab_token(&app, &owner, project).await;
    let mut client = Client::connect(addr, collab["token"].as_str().unwrap()).await;

    // Members are listed for mentions and assignment; strangers see nothing.
    let base = format!("/api/v1/projects/{project}");
    let (status, members) = app.get(&format!("{base}/members"), Some(&viewer)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(members.as_array().unwrap().len(), 3);
    assert_eq!(members[0]["role"], "owner");
    let (status, _) = app.get(&format!("{base}/comments"), Some(&stranger)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // A reviewer starts a thread mentioning the owner.
    let mut first = thread_body(doc, "  Is this right? @User olga  ");
    first["mentions"] = json!([owner_id, owner_id]);
    let (status, thread) = app
        .post(&format!("{base}/comments"), Some(&reviewer), first)
        .await;
    assert_eq!(status, StatusCode::CREATED, "{thread}");
    let id = thread["id"].as_str().unwrap().to_owned();
    assert_eq!(thread["quote"], "Hello");
    assert_eq!(thread["comments"][0]["body"], "Is this right? @User olga");
    assert_eq!(thread["comments"][0]["author_name"], "User rita");
    assert_eq!(thread["comments"][0]["mentions"], json!([owner_id]));
    client
        .until(|c| {
            c.events
                .iter()
                .any(|e| e["type"] == "comment" && e["thread_id"] == id.as_str())
        })
        .await;

    // Viewers read but cannot comment; strangers cannot be mentioned.
    let (status, _) = app
        .post(
            &format!("{base}/comments"),
            Some(&viewer),
            thread_body(doc, "hi"),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let mut bad = thread_body(doc, "hi");
    bad["mentions"] = json!([stranger_id]);
    let (status, _) = app
        .post(&format!("{base}/comments"), Some(&owner), bad)
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let mut bad = thread_body(doc, "hi");
    bad["start"] = json!("not base64!");
    let (status, _) = app
        .post(&format!("{base}/comments"), Some(&owner), bad)
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = app
        .post(
            &format!("{base}/comments"),
            Some(&owner),
            thread_body(doc, "   "),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // A file of another project is not found.
    let other = new_project(&app, &owner).await;
    let other_doc = new_doc(&app, &owner, other, "x.tex", "x").await;
    let (status, _) = app
        .post(
            &format!("{base}/comments"),
            Some(&owner),
            thread_body(other_doc, "hi"),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // The owner replies, assigns it to the reviewer and resolves it.
    let thread_url = format!("{base}/comments/{id}");
    let (status, thread) = app
        .post(
            &format!("{thread_url}/replies"),
            Some(&owner),
            json!({"body": "Yes, fixed."}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(thread["comments"].as_array().unwrap().len(), 2);
    let reply_id = thread["comments"][1]["id"].as_str().unwrap().to_owned();
    let (status, thread) = app
        .call(
            Method::PATCH,
            &thread_url,
            Some(&owner),
            Some(json!({"assignee_id": reviewer_id, "resolved": true})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{thread}");
    assert_eq!(thread["assignee_name"], "User rita");
    assert_eq!(thread["resolved_by_name"], "User olga");
    assert!(thread["resolved_at"].is_string());
    // Reopen and unassign; assigning a stranger fails.
    let (_, thread) = app
        .call(
            Method::PATCH,
            &thread_url,
            Some(&reviewer),
            Some(json!({"assignee_id": null, "resolved": false})),
        )
        .await;
    assert!(thread["resolved_at"].is_null());
    assert!(thread["assignee_id"].is_null());
    let (status, _) = app
        .call(
            Method::PATCH,
            &thread_url,
            Some(&owner),
            Some(json!({"assignee_id": stranger_id})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Only the author edits; the owner may delete anyone's comment.
    let reply_url = format!("{thread_url}/replies/{reply_id}");
    let (status, _) = app
        .call(
            Method::PATCH,
            &reply_url,
            Some(&reviewer),
            Some(json!({"body": "hacked"})),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, thread) = app
        .call(
            Method::PATCH,
            &reply_url,
            Some(&owner),
            Some(json!({"body": "Yes, fixed now."})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(thread["comments"][1]["body"], "Yes, fixed now.");
    assert!(thread["comments"][1]["edited_at"].is_string());
    let (status, _) = app.delete(&reply_url, Some(&reviewer)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let first_id = thread["comments"][0]["id"].as_str().unwrap().to_owned();
    let (status, _) = app
        .delete(&format!("{thread_url}/replies/{first_id}"), Some(&owner))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, thread) = app.get(&thread_url, Some(&viewer)).await;
    assert_eq!(thread["comments"].as_array().unwrap().len(), 1);
    // Deleting the last comment deletes the thread.
    let (status, _) = app.delete(&reply_url, Some(&owner)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = app.get(&thread_url, Some(&owner)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    client
        .until(|c| {
            c.events.iter().any(|e| {
                e["type"] == "comment" && e["thread_id"] == id.as_str() && e["deleted"] == true
            })
        })
        .await;

    // Only the thread's author or the owner deletes a whole thread, and
    // deleting the document deletes its threads.
    let (_, thread) = app
        .post(
            &format!("{base}/comments"),
            Some(&owner),
            thread_body(doc, "owner's"),
        )
        .await;
    let url = format!("{base}/comments/{}", thread["id"].as_str().unwrap());
    let (status, _) = app.delete(&url, Some(&reviewer)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = app
        .delete(&format!("{base}/files/{doc}"), Some(&owner))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, list) = app.get(&format!("{base}/comments"), Some(&owner)).await;
    assert_eq!(list, json!([]));
}
