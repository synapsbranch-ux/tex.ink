#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The starter template gallery and projects created from a template.

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use common::TestApp;
use http_body_util::BodyExt;
use serde_json::json;
use sqlx::PgPool;
use tower::ServiceExt;

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn gallery_is_public_and_creates_projects(pool: PgPool) {
    let app = TestApp::new(pool);

    // Anyone can list the gallery.
    let (status, list) = app.get("/api/v1/templates", None).await;
    assert_eq!(status, StatusCode::OK, "{list}");
    let list = list.as_array().unwrap();
    assert!(list.len() >= 9);
    let thesis = list.iter().find(|t| t["slug"] == "thesis").unwrap();
    assert_eq!(thesis["category"], "Academic");
    assert_eq!(thesis["compiler"], "pdflatex");
    assert!(thesis["pages"].as_u64().unwrap() > 1);

    let (status, detail) = app.get("/api/v1/templates/thesis", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(detail["main"], "main.tex");
    assert!(
        detail["files"]
            .as_array()
            .unwrap()
            .contains(&json!("chapters/introduction.tex"))
    );
    let (status, _) = app.get("/api/v1/templates/nope", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Thumbnails and previews are cacheable binary assets.
    for (path, kind, magic) in [
        ("thumbnail.png", "image/png", &b"\x89PNG"[..]),
        ("preview.pdf", "application/pdf", &b"%PDF"[..]),
    ] {
        let response = app
            .router
            .clone()
            .oneshot(
                Request::get(format!("/api/v1/templates/thesis/{path}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()[header::CONTENT_TYPE], kind);
        assert!(
            response.headers()[header::CACHE_CONTROL]
                .to_str()
                .unwrap()
                .contains("max-age")
        );
        let body = response.into_body().collect().await.unwrap().to_bytes();
        assert!(body.starts_with(magic));
    }

    // Creating a project from a template copies its files and main document.
    let alice = app.login("alice");
    let (status, project) = app
        .post(
            "/api/v1/projects",
            Some(&alice),
            json!({"name": "My thesis", "template": "thesis"}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{project}");
    let pid = project["id"].as_str().unwrap();
    let (_, tree) = app
        .get(&format!("/api/v1/projects/{pid}/files"), Some(&alice))
        .await;
    let mut names: Vec<String> = tree
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            format!(
                "{}:{}",
                e["kind"].as_str().unwrap(),
                e["name"].as_str().unwrap()
            )
        })
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "doc:background.tex",
            "doc:introduction.tex",
            "doc:main.tex",
            "doc:references.bib",
            "folder:chapters",
        ]
    );
    let main = tree
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == "main.tex")
        .unwrap();
    assert_eq!(project["main_document_id"], main["id"]);

    // An unknown template creates nothing.
    let (status, _) = app
        .post(
            "/api/v1/projects",
            Some(&alice),
            json!({"name": "Nope", "template": "../thesis"}),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, projects) = app.get("/api/v1/projects", Some(&alice)).await;
    let count = projects
        .as_array()
        .or_else(|| projects["projects"].as_array())
        .map(Vec::len);
    assert_eq!(count, Some(1), "{projects}");
}
