#![allow(clippy::unwrap_used)]
//! Zip import, zip download and project copy.

mod common;

use std::io::{Cursor, Read, Write};

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use common::TestApp;
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use tower::ServiceExt;
use zip::write::SimpleFileOptions;

fn sha(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn build_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in files {
        writer
            .start_file(*name, SimpleFileOptions::default())
            .unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

async fn raw(
    app: &TestApp,
    method: Method,
    uri: &str,
    token: Option<&str>,
    body: Vec<u8>,
) -> (StatusCode, Vec<u8>) {
    let mut request = Request::builder().method(method).uri(uri);
    if let Some(t) = token {
        request = request.header("authorization", format!("Bearer {t}"));
    }
    let response = app
        .router
        .clone()
        .oneshot(request.body(Body::from(body)).unwrap())
        .await
        .unwrap();
    let status = response.status();
    (
        status,
        response
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
}

async fn import(
    app: &TestApp,
    token: &str,
    file_name: &str,
    archive: &[u8],
) -> (StatusCode, Value) {
    let (status, ticket) = app
        .post(
            "/api/v1/imports/zip",
            Some(token),
            json!({"size": archive.len(), "sha256": sha(archive), "file_name": file_name}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{ticket}");
    if let Some(url) = ticket["request"]["url"].as_str() {
        let path = &url[url.find("/api/").unwrap()..];
        let (status, _) = raw(app, Method::PUT, path, None, archive.to_vec()).await;
        assert_eq!(status, StatusCode::OK);
    }
    let id = ticket["upload_id"].as_str().unwrap();
    app.post(
        &format!("/api/v1/imports/zip/{id}/confirm"),
        Some(token),
        json!({}),
    )
    .await
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn imports_a_zip_with_main_document_and_compiler(pool: PgPool) {
    let app = TestApp::new(pool);
    let alice = app.login("alice");
    let main = b"% !TEX program = xelatex\n\\documentclass{article}\n\\begin{document}\\input{chapters/one}\\end{document}";
    let archive = build_zip(&[
        ("thesis/main.tex", main),
        ("thesis/chapters/one.tex", b"Chapter one"),
        ("thesis/figures/plot.png", b"\x89PNG fake"),
        ("thesis/refs.bib", b"@book{a, title={A}}"),
        ("__MACOSX/thesis/._main.tex", b"junk"),
    ]);
    let (status, project) = import(&app, &alice, "My Thesis.zip", &archive).await;
    assert_eq!(status, StatusCode::CREATED, "{project}");
    assert_eq!(project["name"], "My Thesis");
    assert_eq!(project["compiler"], "xelatex");
    let pid = project["id"].as_str().unwrap();

    let (_, tree) = app
        .get(&format!("/api/v1/projects/{pid}/files"), Some(&alice))
        .await;
    let mut names: Vec<_> = tree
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
            "doc:main.tex",
            "doc:one.tex",
            "doc:refs.bib",
            "file:plot.png",
            "folder:chapters",
            "folder:figures"
        ]
    );
    let main_entry = tree
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == "main.tex")
        .unwrap();
    assert_eq!(project["main_document_id"], main_entry["id"]);
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn refuses_dangerous_archives(pool: PgPool) {
    let app = TestApp::new(pool);
    let alice = app.login("alice");
    let (status, body) = import(
        &app,
        &alice,
        "evil.zip",
        &build_zip(&[("../../etc/cron.d/x", b"boom")]),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let bomb = vec![0u8; 16 * 1024 * 1024];
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    writer.start_file("zeros.bin", options).unwrap();
    writer.write_all(&bomb).unwrap();
    let archive = writer.finish().unwrap().into_inner();
    let (status, body) = import(&app, &alice, "bomb.zip", &archive).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("zip bomb")
    );
    let (status, _) = import(&app, &alice, "junk.zip", b"definitely not a zip").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (_, list) = app.get("/api/v1/projects", Some(&alice)).await;
    assert!(
        list.as_array().unwrap().is_empty(),
        "no project is created on failure"
    );
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn download_round_trips_and_copy_duplicates(pool: PgPool) {
    let app = TestApp::new(pool);
    let alice = app.login("alice");
    let archive = build_zip(&[
        ("main.tex", b"\\documentclass{article}"),
        ("img/a.png", b"\x89PNG"),
    ]);
    let (_, project) = import(&app, &alice, "Paper.zip", &archive).await;
    let pid = project["id"].as_str().unwrap();

    let (status, bytes) = raw(
        &app,
        Method::GET,
        &format!("/api/v1/projects/{pid}/download"),
        Some(&alice),
        vec![],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut text = String::new();
    zip.by_name("main.tex")
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    assert_eq!(text, "\\documentclass{article}");
    assert!(zip.by_name("img/a.png").is_ok());

    let (status, copy) = app
        .post(
            &format!("/api/v1/projects/{pid}/copy"),
            Some(&alice),
            json!({"name": "Paper (copy)"}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{copy}");
    let cid = copy["id"].as_str().unwrap();
    assert_ne!(cid, pid);
    let (_, tree) = app
        .get(&format!("/api/v1/projects/{cid}/files"), Some(&alice))
        .await;
    assert_eq!(tree.as_array().unwrap().len(), 3);
    let main = tree
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == "main.tex")
        .unwrap();
    assert_eq!(
        copy["main_document_id"], main["id"],
        "main document follows the copy"
    );
    // The binary is shared, not duplicated: two projects and their first
    // versions hold the one blob.
    let refcount: i32 = sqlx::query_scalar("SELECT refcount FROM blobs WHERE sha256 = $1")
        .bind(sha(b"\x89PNG"))
        .fetch_one(app.db.pool())
        .await
        .unwrap();
    assert_eq!(refcount, 4);

    let eve = app.login("eve");
    let (status, _) = app
        .post(
            &format!("/api/v1/projects/{pid}/copy"),
            Some(&eve),
            json!({"name": "stolen"}),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}
