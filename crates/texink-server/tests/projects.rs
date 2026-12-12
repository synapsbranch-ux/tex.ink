#![allow(clippy::unwrap_used)]
//! Dashboard project routes and the role matrix.

mod common;

use axum::http::StatusCode;
use common::TestApp;
use serde_json::{Value, json};
use sqlx::PgPool;
use texink_db::projects::DbRole;
use uuid::Uuid;

async fn user_id(app: &TestApp, token: &str) -> Uuid {
    let (_, me) = app.get("/api/v1/me", Some(token)).await;
    me["id"].as_str().unwrap().parse().unwrap()
}

async fn create(app: &TestApp, token: &str, name: &str) -> Value {
    let (status, project) = app
        .post("/api/v1/projects", Some(token), json!({"name": name}))
        .await;
    assert_eq!(status, StatusCode::CREATED, "{project}");
    project
}

fn names(list: &Value) -> Vec<String> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap().to_owned())
        .collect()
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn create_list_search_and_sort(pool: PgPool) {
    let app = TestApp::new(pool);
    let alice = app.login("alice");
    let thesis = create(&app, &alice, "Thesis").await;
    assert_eq!(thesis["role"], "owner");
    assert_eq!(thesis["compiler"], "pdflatex");
    create(&app, &alice, "article draft").await;
    create(&app, &alice, "Beamer talk").await;

    let (_, list) = app
        .get("/api/v1/projects?sort=name&order=asc", Some(&alice))
        .await;
    assert_eq!(names(&list), ["article draft", "Beamer talk", "Thesis"]);
    let (_, list) = app.get("/api/v1/projects?q=THES", Some(&alice)).await;
    assert_eq!(names(&list), ["Thesis"]);
    let (_, list) = app.get("/api/v1/projects", Some(&alice)).await;
    assert_eq!(
        names(&list)[0],
        "Beamer talk",
        "newest activity first by default"
    );
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn names_are_validated(pool: PgPool) {
    let app = TestApp::new(pool);
    let alice = app.login("alice");
    for name in [
        json!(""),
        json!("   "),
        json!("a".repeat(256)),
        json!("bad\u{0007}"),
    ] {
        let (status, _) = app
            .post("/api/v1/projects", Some(&alice), json!({"name": name}))
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }
    // 255 bytes of UTF-8 is the limit, not 255 characters.
    let (status, _) = app
        .post(
            "/api/v1/projects",
            Some(&alice),
            json!({"name": "é".repeat(128)}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    create(&app, &alice, &"é".repeat(127)).await;
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn strangers_get_not_found(pool: PgPool) {
    let app = TestApp::new(pool);
    let alice = app.login("alice");
    let eve = app.login("eve");
    let project = create(&app, &alice, "Private").await;
    let uri = format!("/api/v1/projects/{}", project["id"].as_str().unwrap());
    let (status, body) = app.get(&uri, Some(&eve)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "not_found");
    let (status, _) = app
        .call(
            axum::http::Method::PATCH,
            &uri,
            Some(&eve),
            Some(json!({"name": "x"})),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = app.get("/api/v1/projects", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn views_archive_and_trash_are_per_member(pool: PgPool) {
    let app = TestApp::new(pool);
    let alice = app.login("alice");
    let bob = app.login("bob");
    let bob_id = user_id(&app, &bob).await;
    let shared = create(&app, &alice, "Shared paper").await;
    create(&app, &alice, "Own notes").await;
    let shared_id: Uuid = shared["id"].as_str().unwrap().parse().unwrap();
    app.db
        .projects()
        .upsert_member(shared_id, bob_id, DbRole::Editor)
        .await
        .unwrap();

    let (_, owned) = app.get("/api/v1/projects?view=owned", Some(&alice)).await;
    assert_eq!(owned.as_array().unwrap().len(), 2);
    let (_, bob_shared) = app.get("/api/v1/projects?view=shared", Some(&bob)).await;
    assert_eq!(names(&bob_shared), ["Shared paper"]);
    assert_eq!(bob_shared[0]["role"], "editor");
    assert_eq!(bob_shared[0]["owner"]["display_name"], "User alice");

    // Bob archives it: it leaves his active list, not Alice's.
    let (status, p) = app
        .post(
            &format!("/api/v1/projects/{shared_id}/archive"),
            Some(&bob),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(p["archived"], true);
    let (_, bob_all) = app.get("/api/v1/projects", Some(&bob)).await;
    assert!(names(&bob_all).is_empty());
    let (_, bob_archived) = app.get("/api/v1/projects?view=archived", Some(&bob)).await;
    assert_eq!(names(&bob_archived), ["Shared paper"]);
    let (_, alice_all) = app.get("/api/v1/projects", Some(&alice)).await;
    assert_eq!(alice_all.as_array().unwrap().len(), 2);

    // Trash and restore.
    app.post(
        &format!("/api/v1/projects/{shared_id}/trash"),
        Some(&bob),
        json!({}),
    )
    .await;
    let (_, trash) = app.get("/api/v1/projects?view=trash", Some(&bob)).await;
    assert_eq!(names(&trash), ["Shared paper"]);
    let (_, archived) = app.get("/api/v1/projects?view=archived", Some(&bob)).await;
    assert!(names(&archived).is_empty(), "trash wins over archive");
    app.delete(&format!("/api/v1/projects/{shared_id}/trash"), Some(&bob))
        .await;
    app.delete(&format!("/api/v1/projects/{shared_id}/archive"), Some(&bob))
        .await;
    let (_, bob_all) = app.get("/api/v1/projects", Some(&bob)).await;
    assert_eq!(names(&bob_all), ["Shared paper"]);
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn only_the_owner_manages_settings_and_deletion(pool: PgPool) {
    let app = TestApp::new(pool);
    let alice = app.login("alice");
    let bob = app.login("bob");
    let bob_id = user_id(&app, &bob).await;
    let project = create(&app, &alice, "Paper").await;
    let id: Uuid = project["id"].as_str().unwrap().parse().unwrap();
    app.db
        .projects()
        .upsert_member(id, bob_id, DbRole::Editor)
        .await
        .unwrap();
    let uri = format!("/api/v1/projects/{id}");

    let patch = |token: &str, body: Value| {
        let token = token.to_owned();
        let uri = uri.clone();
        let app = &app;
        async move {
            app.call(axum::http::Method::PATCH, &uri, Some(&token), Some(body))
                .await
        }
    };
    let (status, _) = patch(&bob, json!({"name": "Mine"})).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, p) = patch(
        &alice,
        json!({"name": "Paper v2", "compiler": "xelatex", "spellcheck_language": "fr"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (p["name"].as_str(), p["compiler"].as_str()),
        (Some("Paper v2"), Some("xelatex"))
    );
    let (status, _) = patch(&alice, json!({"spellcheck_language": "klingon"})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // Deleting needs the owner, and the project in the owner's trash.
    let (status, _) = app.delete(&uri, Some(&bob)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, body) = app.delete(&uri, Some(&alice)).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    app.post(&format!("{uri}/trash"), Some(&alice), json!({}))
        .await;
    let (status, _) = app.delete(&uri, Some(&alice)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = app.get(&uri, Some(&bob)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn leave_and_transfer(pool: PgPool) {
    let app = TestApp::new(pool);
    let alice = app.login("alice");
    let bob = app.login("bob");
    let carol = app.login("carol");
    let bob_id = user_id(&app, &bob).await;
    let carol_id = user_id(&app, &carol).await;
    let project = create(&app, &alice, "Book").await;
    let id: Uuid = project["id"].as_str().unwrap().parse().unwrap();
    app.db
        .projects()
        .upsert_member(id, bob_id, DbRole::Editor)
        .await
        .unwrap();
    app.db
        .projects()
        .upsert_member(id, carol_id, DbRole::Viewer)
        .await
        .unwrap();

    // The owner cannot leave; a member can.
    let (status, _) = app
        .post(
            &format!("/api/v1/projects/{id}/leave"),
            Some(&alice),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = app
        .post(
            &format!("/api/v1/projects/{id}/leave"),
            Some(&carol),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = app
        .get(&format!("/api/v1/projects/{id}"), Some(&carol))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Transfer to a non-member fails; to Bob succeeds and Alice stays as editor.
    let (status, _) = app
        .post(
            &format!("/api/v1/projects/{id}/transfer"),
            Some(&alice),
            json!({"user_id": carol_id}),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = app
        .post(
            &format!("/api/v1/projects/{id}/transfer"),
            Some(&bob),
            json!({"user_id": bob_id}),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, p) = app
        .post(
            &format!("/api/v1/projects/{id}/transfer"),
            Some(&alice),
            json!({"user_id": bob_id}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{p}");
    assert_eq!(p["role"], "editor");
    assert_eq!(p["owner"]["display_name"], "User bob");
    let (_, bobs) = app.get("/api/v1/projects?view=owned", Some(&bob)).await;
    assert_eq!(names(&bobs), ["Book"]);
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn move_needs_a_workspace_the_owner_belongs_to(pool: PgPool) {
    let app = TestApp::new(pool);
    let alice = app.login("alice");
    let eve = app.login("eve");
    let project = create(&app, &alice, "Movable").await;
    let id = project["id"].as_str().unwrap();
    let (_, eve_ws) = app.get("/api/v1/workspaces", Some(&eve)).await;
    let eve_personal = eve_ws[0]["id"].clone();
    let (status, _) = app
        .post(
            &format!("/api/v1/projects/{id}/move"),
            Some(&alice),
            json!({"workspace_id": eve_personal}),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, alice_ws) = app.get("/api/v1/workspaces", Some(&alice)).await;
    assert_eq!(alice_ws[0]["personal"], true);
    let (status, _) = app
        .post(
            &format!("/api/v1/projects/{id}/move"),
            Some(&alice),
            json!({"workspace_id": alice_ws[0]["id"]}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn read_tokens_cannot_change_projects(pool: PgPool) {
    let app = TestApp::new(pool);
    let alice = app.login("alice");
    let (_, created) = app
        .post(
            "/api/v1/me/tokens",
            Some(&alice),
            json!({"name": "ro", "scope": "read"}),
        )
        .await;
    let pat = created["token"].as_str().unwrap();
    let (status, _) = app
        .post("/api/v1/projects", Some(pat), json!({"name": "x"}))
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = app.get("/api/v1/projects", Some(pat)).await;
    assert_eq!(status, StatusCode::OK);
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn a_blank_project_starts_with_a_main_document(pool: PgPool) {
    let app = TestApp::new(pool);
    let token = app.login("alice");
    let (status, project) = app
        .post(
            "/api/v1/projects",
            Some(&token),
            json!({"name": "My {Thesis}"}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let id = project["id"].as_str().unwrap();
    let (_, files) = app
        .get(&format!("/api/v1/projects/{id}/files"), Some(&token))
        .await;
    let files = files.as_array().unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0]["name"], "main.tex");
    assert_eq!(project["main_document_id"], files[0]["id"]);
    let (_, content) = app
        .get(
            &format!(
                "/api/v1/projects/{id}/files/{}/content",
                files[0]["id"].as_str().unwrap()
            ),
            Some(&token),
        )
        .await;
    let text = content["text"].as_str().unwrap_or_default();
    assert!(text.contains("\\title{My Thesis}"), "{content}");
    assert!(text.contains("\\begin{document}"));

    let (_, empty) = app
        .post(
            "/api/v1/projects",
            Some(&token),
            json!({"name": "Empty", "starter": false}),
        )
        .await;
    let (_, files) = app
        .get(
            &format!("/api/v1/projects/{}/files", empty["id"].as_str().unwrap()),
            Some(&token),
        )
        .await;
    assert_eq!(files, json!([]));
}
