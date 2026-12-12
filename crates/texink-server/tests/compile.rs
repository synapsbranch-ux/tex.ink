#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Compiles end to end: the API queues, the scheduler hands the job to a
//! real `texink-compiler` worker over its socket, `latexmk` builds, outputs
//! go through signed local-storage URLs, and editors hear about it on the
//! collaboration socket.
//!
//! Tests that build need TeX Live with `latexmk`; they are skipped when it
//! is missing, except in CI (`TEST_LATEXMK=1`).

mod common;

use std::net::SocketAddr;
use std::time::Duration;

use axum::http::StatusCode;
use common::TestApp;
use common::collab_client::{Client, collab_token, new_doc, new_project, start_with};
use serde_json::{Value, json};
use sqlx::PgPool;
use texink_compiler::sandbox::{Limits, Preference, Sandbox};
use texink_compiler::worker::{Worker, WorkerConfig};
use texink_config::Config;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

const KEY: &str = "test-worker-key-that-is-long-enough";

fn tex_available() -> bool {
    let available = std::process::Command::new("latexmk")
        .arg("-v")
        .output()
        .is_ok_and(|o| o.status.success());
    if !available {
        assert!(
            std::env::var_os("TEST_LATEXMK").is_none(),
            "TEST_LATEXMK is set but latexmk is missing"
        );
        eprintln!("latexmk is not installed: skipping");
    }
    available
}

/// A server running every role, its scheduler and its compile event
/// forwarder.
async fn server(pool: PgPool) -> (TestApp, SocketAddr) {
    let mut config = Config::default();
    config.compile.worker_key = KEY.into();
    let (app, addr) = start_with(pool, config).await;
    tokio::spawn(app.state.scheduler().clone().run());
    tokio::spawn(texink_server::events::forward_compile_events(
        app.state.clone(),
    ));
    tokio::time::sleep(Duration::from_millis(100)).await;
    (app, addr)
}

struct TestWorker {
    stop: CancellationToken,
    task: tokio::task::JoinHandle<()>,
    _cache: tempfile::TempDir,
}

/// Connects an in-process worker.
async fn worker(addr: SocketAddr, name: &str) -> TestWorker {
    let cache = tempfile::tempdir().unwrap();
    let sandbox = Sandbox::detect(Preference::Auto, Limits::default())
        .await
        .unwrap();
    let worker = Worker::new(WorkerConfig {
        server_url: format!("http://{addr}"),
        key: KEY.into(),
        name: name.into(),
        slots: 2,
        cache_dir: cache.path().to_path_buf(),
        sandbox,
        http: reqwest::Client::builder().no_proxy().build().unwrap(),
    });
    let stop = CancellationToken::new();
    let task = tokio::spawn(worker.run(stop.clone()));
    TestWorker {
        stop,
        task,
        _cache: cache,
    }
}

async fn wait_finished(app: &TestApp, token: &str, project: Uuid) -> Value {
    for _ in 0..600 {
        let (status, compile) = app
            .get(&format!("/api/v1/projects/{project}/compile"), Some(token))
            .await;
        assert_eq!(status, StatusCode::OK, "{compile}");
        if !["queued", "running"].contains(&compile["status"].as_str().unwrap()) {
            return compile;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the compile did not finish");
}

/// Fetches a signed output URL through the router.
async fn download(app: &TestApp, url: &str) -> (StatusCode, Value) {
    let path = &url[url.find("/api/").unwrap()..];
    app.get(path, None).await
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn a_compile_runs_on_a_worker_and_reports_back(pool: PgPool) {
    if !tex_available() {
        return;
    }
    let (app, addr) = server(pool).await;
    let w1 = worker(addr, "w1").await;
    let token = app.login("alice");
    let project = new_project(&app, &token).await;
    let main = new_doc(
        &app,
        &token,
        project,
        "main.tex",
        "\\documentclass{article}\n\\begin{document}\nHello\n\\end{document}\n",
    )
    .await;

    // An editor types, saves through the socket, then compiles.
    let (_, collab) = collab_token(&app, &token, project).await;
    let mut client = Client::connect(addr, collab["token"].as_str().unwrap()).await;
    client.insert(main, 47, "\\undefinedmacro\n").await;
    client
        .send(texink_collab::protocol::raw_event(
            br#"{"type":"save","id":7}"#,
        ))
        .await;
    client
        .until(|c| {
            c.events
                .iter()
                .any(|e| e["type"] == "saved" && e["id"] == 7)
        })
        .await;
    assert_eq!(client.last_event("saved").unwrap()["ok"], true);

    let (status, queued) = app
        .post(
            &format!("/api/v1/projects/{project}/compile"),
            Some(&token),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{queued}");
    assert_eq!(queued["main_file"], "main.tex");
    assert_eq!(queued["engine"], "pdflatex");

    let done = wait_finished(&app, &token, project).await;
    assert_eq!(done["status"], "succeeded", "{done}");
    assert_eq!(done["id"], queued["id"]);
    assert_eq!(done["pages"], 1);
    // The edit made just before the compile is in it.
    let entries = done["entries"].as_array().unwrap();
    assert!(
        entries.iter().any(|e| e["level"] == "error"
            && e["file"] == "main.tex"
            && e["message"]
                .as_str()
                .unwrap()
                .contains("Undefined control sequence")),
        "{entries:?}"
    );

    let (status, pdf) = download(&app, done["outputs"]["pdf"].as_str().unwrap()).await;
    assert_eq!(status, StatusCode::OK);
    assert!(pdf.as_str().unwrap().starts_with("%PDF"));
    let (status, log) = download(&app, done["outputs"]["log"].as_str().unwrap()).await;
    assert_eq!(status, StatusCode::OK);
    assert!(log.as_str().unwrap().contains("undefinedmacro"));
    // A get link cannot be used to upload.
    let pdf_url = done["outputs"]["pdf"].as_str().unwrap();
    let (status, _) = app
        .call(
            axum::http::Method::PUT,
            &pdf_url[pdf_url.find("/api/").unwrap()..],
            None,
            Some(json!("x")),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Editors saw the compile go through its states.
    client
        .until(|c| {
            c.events
                .iter()
                .any(|e| e["type"] == "compile" && e["state"] == "succeeded")
        })
        .await;
    let states: Vec<&str> = client
        .events
        .iter()
        .filter(|e| e["type"] == "compile")
        .map(|e| e["state"].as_str().unwrap())
        .collect();
    assert_eq!(states, ["queued", "running", "succeeded"]);

    // A second compile reuses the worker's cache and the affinity row.
    let (status, _) = app
        .post(
            &format!("/api/v1/projects/{project}/compile"),
            Some(&token),
            json!({"auto": true}),
        )
        .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let again = wait_finished(&app, &token, project).await;
    assert_eq!(again["status"], "succeeded", "{again}");
    assert_eq!(again["auto"], true);
    let affinity: String =
        sqlx::query_scalar("SELECT worker_name FROM compile_affinity WHERE project_id = $1")
            .bind(project)
            .fetch_one(app.db.pool())
            .await
            .unwrap();
    assert_eq!(affinity, "w1");

    // Strangers see nothing.
    let mallory = app.login("mallory");
    let (status, _) = app
        .get(
            &format!("/api/v1/projects/{project}/compile"),
            Some(&mallory),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = app
        .post(
            &format!("/api/v1/projects/{project}/compile"),
            Some(&mallory),
            json!({}),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    w1.stop.cancel();
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn a_failed_build_is_reported_without_a_pdf(pool: PgPool) {
    if !tex_available() {
        return;
    }
    let (app, addr) = server(pool).await;
    let w1 = worker(addr, "w1").await;
    let token = app.login("alice");
    let project = new_project(&app, &token).await;
    new_doc(
        &app,
        &token,
        project,
        "paper.tex",
        "\\documentclass{article}\n\\usepackage{nosuchpackage}\n\\begin{document}\nx\n\\end{document}\n",
    )
    .await;
    let (status, _) = app
        .post(
            &format!("/api/v1/projects/{project}/compile"),
            Some(&token),
            json!({"clean": true}),
        )
        .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let done = wait_finished(&app, &token, project).await;
    assert_eq!(done["status"], "failed", "{done}");
    assert!(done["outputs"]["pdf"].is_null());
    assert!(done["outputs"]["log"].is_string());
    let entries = done["entries"].as_array().unwrap();
    assert!(
        entries
            .iter()
            .any(|e| e["missing_file"] == "nosuchpackage.sty"),
        "{entries:?}"
    );
    w1.stop.cancel();
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn queued_compiles_are_replaced_and_stopped(pool: PgPool) {
    // No worker: compiles stay queued.
    let (app, _addr) = server(pool).await;
    let token = app.login("alice");
    let project = new_project(&app, &token).await;
    let uri = format!("/api/v1/projects/{project}/compile");

    // Nothing to build yet.
    let (status, body) = app.post(&uri, Some(&token), json!({})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let (status, _) = app.get(&uri, Some(&token)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    new_doc(
        &app,
        &token,
        project,
        "main.tex",
        "\\documentclass{article}\\begin{document}x\\end{document}",
    )
    .await;
    let (_, first) = app.post(&uri, Some(&token), json!({})).await;
    let (_, second) = app.post(&uri, Some(&token), json!({})).await;
    assert_eq!(second["status"], "queued");
    assert_eq!(second["queue_position"], 0);
    let (_, old) = app
        .get(
            &format!(
                "/api/v1/projects/{project}/compiles/{}",
                first["id"].as_str().unwrap()
            ),
            Some(&token),
        )
        .await;
    assert_eq!(old["status"], "replaced");

    let (status, stopped) = app
        .post(&format!("{uri}/stop"), Some(&token), json!({}))
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(stopped["id"], second["id"]);
    assert_eq!(stopped["status"], "stopped");
    let (status, _) = app
        .post(&format!("{uri}/stop"), Some(&token), json!({}))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn the_worker_socket_needs_the_key(pool: PgPool) {
    let (_app, addr) = server(pool.clone()).await;
    let url = format!("ws://{addr}/internal/worker");
    let error = tokio_tungstenite::connect_async(&url).await.unwrap_err();
    assert!(error.to_string().contains("401"), "{error}");

    // Without a configured key the route does not exist.
    let (_app, addr) = start_with(pool, Config::default()).await;
    let error = tokio_tungstenite::connect_async(format!("ws://{addr}/internal/worker"))
        .await
        .unwrap_err();
    assert!(error.to_string().contains("404"), "{error}");
}

/// A document that never finishes compiling.
const ENDLESS: &str =
    "\\documentclass{article}\n\\begin{document}\n\\def\\x{\\x}\\x\n\\end{document}\n";

async fn wait_status(app: &TestApp, token: &str, project: Uuid, status: &str) -> Value {
    for _ in 0..300 {
        let (_, compile) = app
            .get(&format!("/api/v1/projects/{project}/compile"), Some(token))
            .await;
        if compile["status"] == status {
            return compile;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the compile never became {status}");
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn running_compiles_can_be_stopped_and_survive_a_lost_worker(pool: PgPool) {
    if !tex_available() {
        return;
    }
    let (app, addr) = server(pool).await;
    let token = app.login("alice");
    let project = new_project(&app, &token).await;
    new_doc(&app, &token, project, "main.tex", ENDLESS).await;
    let uri = format!("/api/v1/projects/{project}/compile");

    // Stop while running: the worker kills the build.
    let w1 = worker(addr, "w1").await;
    app.post(&uri, Some(&token), json!({})).await;
    wait_status(&app, &token, project, "running").await;
    let (status, _) = app
        .post(&format!("{uri}/stop"), Some(&token), json!({}))
        .await;
    assert_eq!(status, StatusCode::OK);
    let stopped = wait_finished(&app, &token, project).await;
    assert_eq!(stopped["status"], "stopped", "{stopped}");

    // The worker goes away mid-build: the compile waits for another one.
    let (_, queued) = app.post(&uri, Some(&token), json!({})).await;
    wait_status(&app, &token, project, "running").await;
    // The connection drops without a goodbye.
    w1.task.abort();
    let requeued = wait_status(&app, &token, project, "queued").await;
    assert_eq!(requeued["id"], queued["id"]);
    let _w2 = worker(addr, "w2").await;
    let running = wait_status(&app, &token, project, "running").await;
    assert_eq!(running["id"], queued["id"]);
    let attempts: i32 = sqlx::query_scalar("SELECT attempts FROM compiles WHERE id = $1")
        .bind(queued["id"].as_str().unwrap().parse::<Uuid>().unwrap())
        .fetch_one(app.db.pool())
        .await
        .unwrap();
    assert_eq!(attempts, 2);
    app.post(&format!("{uri}/stop"), Some(&token), json!({}))
        .await;
    wait_finished(&app, &token, project).await;
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn synctex_jumps_between_source_and_pdf(pool: PgPool) {
    if !tex_available() {
        return;
    }
    let (app, addr) = server(pool).await;
    let w1 = worker(addr, "w1").await;
    let token = app.login("alice");
    let project = new_project(&app, &token).await;
    let (_, folder) = app
        .post(
            &format!("/api/v1/projects/{project}/files"),
            Some(&token),
            json!({"kind": "folder", "name": "chap"}),
        )
        .await;
    new_doc(
        &app,
        &token,
        project,
        "main.tex",
        "\\documentclass{article}\n\\begin{document}\nHello world.\n\n\\input{chap/one}\n\\newpage\nSecond page text.\n\\end{document}\n",
    )
    .await;
    let (status, _) = app
        .post(
            &format!("/api/v1/projects/{project}/files"),
            Some(&token),
            json!({"kind": "doc", "name": "one.tex", "parent_id": folder["id"],
                   "content": "Chapter one text here.\n\nMore text.\n"}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    app.post(
        &format!("/api/v1/projects/{project}/compile"),
        Some(&token),
        json!({}),
    )
    .await;
    let done = wait_finished(&app, &token, project).await;
    assert_eq!(done["status"], "succeeded", "{done}");
    let base = format!(
        "/api/v1/projects/{project}/compiles/{}/synctex",
        done["id"].as_str().unwrap()
    );

    let (status, found) = app
        .get(
            &format!("{base}/forward?file=chap/one.tex&line=1"),
            Some(&token),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{found}");
    let rect = &found["rects"][0];
    assert_eq!(rect["page"], 1);
    assert!((rect["x"].as_f64().unwrap() - 133.77).abs() < 0.1, "{rect}");
    let (_, second) = app
        .get(
            &format!("{base}/forward?file=main.tex&line=7"),
            Some(&token),
        )
        .await;
    assert_eq!(second["rects"][0]["page"], 2);
    let (_, none) = app
        .get(
            &format!("{base}/forward?file=nope.tex&line=1"),
            Some(&token),
        )
        .await;
    assert_eq!(none["rects"], json!([]));

    let (status, source) = app
        .get(&format!("{base}/inverse?page=1&x=150&y=149"), Some(&token))
        .await;
    assert_eq!(status, StatusCode::OK, "{source}");
    assert_eq!(source, json!({"file": "chap/one.tex", "line": 1}));
    let (_, source) = app
        .get(&format!("{base}/inverse?page=2&x=150&y=137"), Some(&token))
        .await;
    assert_eq!(source, json!({"file": "main.tex", "line": 7}));

    let mallory = app.login("mallory");
    let (status, _) = app
        .get(&format!("{base}/inverse?page=1&x=1&y=1"), Some(&mallory))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    w1.stop.cancel();
}
