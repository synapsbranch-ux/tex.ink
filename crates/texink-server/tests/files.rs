#![allow(clippy::unwrap_used)]
//! File tree, documents and uploads through presigned URLs (local backend).

mod common;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use common::TestApp;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use texink_db::projects::DbRole;
use tower::ServiceExt;
use uuid::Uuid;

async fn project(app: &TestApp, token: &str) -> String {
    let (_, p) = app
        .post(
            "/api/v1/projects",
            Some(token),
            json!({"name": "Files", "starter": false}),
        )
        .await;
    p["id"].as_str().unwrap().to_owned()
}

async fn create(app: &TestApp, token: &str, pid: &str, body: Value) -> (StatusCode, Value) {
    app.post(&format!("/api/v1/projects/{pid}/files"), Some(token), body)
        .await
}

/// Sends bytes to a presigned URL by routing it through the app.
async fn send_bytes(app: &TestApp, url: &str, data: &[u8]) -> StatusCode {
    let path = &url[url.find("/api/").unwrap()..];
    let request = Request::builder()
        .method(Method::PUT)
        .uri(path)
        .body(Body::from(data.to_vec()))
        .unwrap();
    let response = app.router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let _ = response.into_body().collect().await;
    status
}

fn sha(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

async fn upload(
    app: &TestApp,
    token: &str,
    pid: &str,
    name: &str,
    data: &[u8],
    parent: Value,
) -> (StatusCode, Value) {
    let (status, ticket) = app
        .post(
            &format!("/api/v1/projects/{pid}/uploads"),
            Some(token),
            json!({"name": name, "parent_id": parent, "size": data.len(), "sha256": sha(data)}),
        )
        .await;
    if status != StatusCode::CREATED {
        return (status, ticket);
    }
    if let Some(url) = ticket["request"]["url"].as_str() {
        assert_eq!(send_bytes(app, url, data).await, StatusCode::OK);
    }
    let upload_id = ticket["upload_id"].as_str().unwrap();
    app.post(
        &format!("/api/v1/projects/{pid}/uploads/{upload_id}/confirm"),
        Some(token),
        json!({}),
    )
    .await
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn folders_documents_and_main_document(pool: PgPool) {
    let app = TestApp::new(pool);
    let alice = app.login("alice");
    let pid = project(&app, &alice).await;

    let (status, folder) = create(
        &app,
        &alice,
        &pid,
        json!({"kind": "folder", "name": "chapters"}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let source = "\\documentclass{article}\n\\begin{document}\nHello\n\\end{document}\n";
    let (status, main) = create(
        &app,
        &alice,
        &pid,
        json!({"kind": "doc", "name": "main.tex", "content": source}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(main["size"], source.len());
    let (_, intro) = create(
        &app,
        &alice,
        &pid,
        json!({"kind": "doc", "name": "intro.tex", "parent_id": folder["id"], "content": "Intro"}),
    )
    .await;
    assert_eq!(intro["parent_id"], folder["id"]);

    let (_, p) = app
        .get(&format!("/api/v1/projects/{pid}"), Some(&alice))
        .await;
    assert_eq!(
        p["main_document_id"], main["id"],
        "first \\documentclass file becomes main"
    );

    let (_, tree) = app
        .get(&format!("/api/v1/projects/{pid}/files"), Some(&alice))
        .await;
    assert_eq!(tree.as_array().unwrap().len(), 3);
    let (_, content) = app
        .get(
            &format!(
                "/api/v1/projects/{pid}/files/{}/content",
                main["id"].as_str().unwrap()
            ),
            Some(&alice),
        )
        .await;
    assert_eq!(content, json!({"kind": "doc", "text": source}));

    // Same name in the same folder is refused; in another folder it is fine.
    let (status, body) = create(
        &app,
        &alice,
        &pid,
        json!({"kind": "doc", "name": "main.tex"}),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "name_taken");
    let (status, _) = create(
        &app,
        &alice,
        &pid,
        json!({"kind": "doc", "name": "main.tex", "parent_id": folder["id"]}),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn rename_move_and_cycles(pool: PgPool) {
    let app = TestApp::new(pool);
    let alice = app.login("alice");
    let pid = project(&app, &alice).await;
    let (_, a) = create(&app, &alice, &pid, json!({"kind": "folder", "name": "a"})).await;
    let (_, b) = create(
        &app,
        &alice,
        &pid,
        json!({"kind": "folder", "name": "b", "parent_id": a["id"]}),
    )
    .await;
    let (_, doc) = create(&app, &alice, &pid, json!({"kind": "doc", "name": "x.tex"})).await;
    let patch = |id: &Value, body: Value| {
        let uri = format!(
            "/api/v1/projects/{pid}/files/{}",
            id["id"].as_str().unwrap()
        );
        let token = alice.clone();
        let app = &app;
        async move {
            app.call(Method::PATCH, &uri, Some(&token), Some(body))
                .await
        }
    };

    let (status, moved) = patch(&doc, json!({"parent_id": b["id"], "name": "y.tex"})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (moved["name"].as_str(), &moved["parent_id"]),
        (Some("y.tex"), &b["id"])
    );
    let (status, _) = patch(&a, json!({"parent_id": b["id"]})).await;
    assert_eq!(
        status,
        StatusCode::CONFLICT,
        "a folder cannot move into its own child"
    );
    let (status, _) = patch(&a, json!({"parent_id": a["id"]})).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = patch(&b, json!({"parent_id": doc["id"]})).await;
    assert_eq!(status, StatusCode::CONFLICT, "the parent must be a folder");
    let (status, root) = patch(&moved, json!({"parent_id": null})).await;
    assert_eq!(status, StatusCode::OK);
    assert!(root["parent_id"].is_null());
    let (status, _) = patch(&b, json!({"name": "bad/name"})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn roles_limit_file_changes(pool: PgPool) {
    let app = TestApp::new(pool);
    let alice = app.login("alice");
    let victor = app.login("victor");
    let (_, me) = app.get("/api/v1/me", Some(&victor)).await;
    let victor_id: Uuid = me["id"].as_str().unwrap().parse().unwrap();
    let pid = project(&app, &alice).await;
    let (_, doc) = create(
        &app,
        &alice,
        &pid,
        json!({"kind": "doc", "name": "a.tex", "content": "x"}),
    )
    .await;
    app.db
        .projects()
        .upsert_member(pid.parse().unwrap(), victor_id, DbRole::Reviewer)
        .await
        .unwrap();

    let (status, _) = create(&app, &victor, &pid, json!({"kind": "folder", "name": "f"})).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = app
        .delete(
            &format!(
                "/api/v1/projects/{pid}/files/{}",
                doc["id"].as_str().unwrap()
            ),
            Some(&victor),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = app
        .get(&format!("/api/v1/projects/{pid}/files"), Some(&victor))
        .await;
    assert_eq!(status, StatusCode::OK);
    let eve = app.login("eve");
    let (status, _) = app
        .get(&format!("/api/v1/projects/{pid}/files"), Some(&eve))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn uploads_binary_and_text_files(pool: PgPool) {
    let app = TestApp::new(pool);
    let alice = app.login("alice");
    let pid = project(&app, &alice).await;
    let png = b"\x89PNG\r\n\x1a\n fake image bytes";

    let (status, image) = upload(&app, &alice, &pid, "figure.png", png, Value::Null).await;
    assert_eq!(status, StatusCode::CREATED, "{image}");
    assert_eq!(image["kind"], "file");
    assert_eq!(image["size"], png.len());
    let (_, content) = app
        .get(
            &format!(
                "/api/v1/projects/{pid}/files/{}/content",
                image["id"].as_str().unwrap()
            ),
            Some(&alice),
        )
        .await;
    assert_eq!(content["content_type"], "image/png");
    let url = content["url"].as_str().unwrap();
    let url = url[url.find("/api/").unwrap()..].to_owned();
    let (status, _) = app.get(&url, None).await;
    assert_eq!(status, StatusCode::OK);

    // A .bib upload becomes an editable document.
    let bib = b"@article{knuth84, title={Literate Programming}}";
    let (status, doc) = upload(&app, &alice, &pid, "refs.bib", bib, Value::Null).await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(doc["kind"], "doc");

    // The same bytes elsewhere need no second transfer.
    let (_, folder) = create(
        &app,
        &alice,
        &pid,
        json!({"kind": "folder", "name": "copy"}),
    )
    .await;
    let (_, ticket) = app
        .post(
            &format!("/api/v1/projects/{pid}/uploads"),
            Some(&alice),
            json!({"name": "figure.png", "parent_id": folder["id"], "size": png.len(), "sha256": sha(png)}),
        )
        .await;
    assert!(ticket["request"].is_null(), "deduplicated upload: {ticket}");
    let refcount: i32 = sqlx::query_scalar("SELECT refcount FROM blobs WHERE sha256 = $1")
        .bind(sha(png))
        .fetch_one(app.db.pool())
        .await
        .unwrap();
    assert_eq!(refcount, 1);

    // Deleting the image releases the blob reference.
    app.delete(
        &format!(
            "/api/v1/projects/{pid}/files/{}",
            image["id"].as_str().unwrap()
        ),
        Some(&alice),
    )
    .await;
    let (refcount, orphaned): (i32, bool) =
        sqlx::query_as("SELECT refcount, orphaned_at IS NOT NULL FROM blobs WHERE sha256 = $1")
            .bind(sha(png))
            .fetch_one(app.db.pool())
            .await
            .unwrap();
    assert_eq!((refcount, orphaned), (0, true));
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn upload_urls_only_accept_the_signed_bytes(pool: PgPool) {
    let app = TestApp::new(pool);
    let alice = app.login("alice");
    let pid = project(&app, &alice).await;
    let data = b"original bytes";
    let (_, ticket) = app
        .post(
            &format!("/api/v1/projects/{pid}/uploads"),
            Some(&alice),
            json!({"name": "a.pdf", "size": data.len(), "sha256": sha(data)}),
        )
        .await;
    let url = ticket["request"]["url"].as_str().unwrap();
    assert_eq!(
        send_bytes(&app, url, b"forged  bytes!").await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        send_bytes(&app, url, b"short").await,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        send_bytes(&app, &url.replace("sig=", "sig=0"), data).await,
        StatusCode::FORBIDDEN
    );
    // Confirming before the bytes arrive is refused.
    let upload_id = ticket["upload_id"].as_str().unwrap();
    let (status, _) = app
        .post(
            &format!("/api/v1/projects/{pid}/uploads/{upload_id}/confirm"),
            Some(&alice),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn storage_limit_and_size_limit(pool: PgPool) {
    let app = TestApp::new(pool);
    sqlx::query("UPDATE plan_limits SET storage_bytes = 40 WHERE plan = 'free'")
        .execute(app.db.pool())
        .await
        .unwrap();
    let alice = app.login("alice");
    let pid = project(&app, &alice).await;
    let (status, _) = upload(&app, &alice, &pid, "a.bin", &[1u8; 30], Value::Null).await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, body) = upload(&app, &alice, &pid, "b.bin", &[2u8; 30], Value::Null).await;
    assert_eq!(status, StatusCode::PAYMENT_REQUIRED);
    assert_eq!(body["error"]["limit"], "storage");
    let (_, usage) = app
        .get(&format!("/api/v1/projects/{pid}/storage"), Some(&alice))
        .await;
    assert_eq!(usage, json!({"used_bytes": 30, "limit_bytes": 40}));

    let (status, body) = app
        .post(
            &format!("/api/v1/projects/{pid}/uploads"),
            Some(&alice),
            json!({"name": "huge.bin", "size": 200u64 * 1024 * 1024, "sha256": "a".repeat(64)}),
        )
        .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(body["error"]["limit"], "upload_size");
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn maintenance_sweeps_orphaned_blobs(pool: PgPool) {
    let app = TestApp::new(pool);
    let alice = app.login("alice");
    let pid = project(&app, &alice).await;
    let data = b"to be orphaned";
    let (_, file) = upload(&app, &alice, &pid, "o.bin", data, Value::Null).await;
    app.delete(
        &format!(
            "/api/v1/projects/{pid}/files/{}",
            file["id"].as_str().unwrap()
        ),
        Some(&alice),
    )
    .await;

    // Inside the grace period nothing is deleted.
    let (_, blobs) = texink_server::maintenance::run_once(&app.state)
        .await
        .unwrap();
    assert_eq!(blobs, 0);
    sqlx::query("UPDATE blobs SET orphaned_at = now() - interval '2 hours'")
        .execute(app.db.pool())
        .await
        .unwrap();
    let (_, blobs) = texink_server::maintenance::run_once(&app.state)
        .await
        .unwrap();
    assert_eq!(blobs, 1);
    let hash = texink_storage::BlobHash::parse(&sha(data)).unwrap();
    assert_eq!(app.state.storage().size(&hash).await.unwrap(), None);
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn the_jobs_role_schedules_maintenance(pool: PgPool) {
    let app = TestApp::new(pool.clone());
    texink_server::maintenance::spawn(app.state.clone());
    let mut done = false;
    for _ in 0..100 {
        let state: Option<String> = sqlx::query_scalar(
            "SELECT state::text FROM jobs WHERE kind = $1 ORDER BY created_at LIMIT 1",
        )
        .bind(texink_server::maintenance::KIND)
        .fetch_optional(&pool)
        .await
        .unwrap();
        if state.as_deref() == Some("succeeded") {
            done = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(done, "the maintenance job did not run");
    let next: bool = sqlx::query_scalar(
        "SELECT next_run_at > now() + interval '9 minutes' FROM job_schedules WHERE name = $1",
    )
    .bind(texink_server::maintenance::KIND)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(next);
    app.state.begin_shutdown();
}
