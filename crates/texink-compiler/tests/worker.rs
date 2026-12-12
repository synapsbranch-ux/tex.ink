#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The worker against a fake server: real WebSocket, real presigned-style
//! downloads and uploads, real `latexmk`.
//!
//! Needs TeX Live with `latexmk`. Skipped when it is missing, except in CI
//! (`TEST_LATEXMK=1`), where a missing TeX fails the run.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{get, put};
use futures_util::{SinkExt, StreamExt};
use sha2::{Digest, Sha256};
use texink_compiler::sandbox::{Limits, Preference, Sandbox};
use texink_compiler::worker::{Worker, WorkerConfig};
use texink_contracts::worker::*;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

/// The test's ends of the worker socket.
type Channels = (mpsc::Receiver<ServerMessage>, mpsc::Sender<WorkerMessage>);

#[derive(Clone, Default)]
struct Fake {
    blobs: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    uploads: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    sockets: Arc<Mutex<Option<Channels>>>,
}

async fn blob(State(fake): State<Fake>, Path(hash): Path<String>) -> impl IntoResponse {
    match fake.blobs.lock().unwrap().get(&hash) {
        Some(data) => (StatusCode::OK, data.clone()).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn upload(State(fake): State<Fake>, Path(name): Path<String>, body: Bytes) -> StatusCode {
    fake.uploads.lock().unwrap().insert(name, body.to_vec());
    StatusCode::OK
}

async fn socket(
    State(fake): State<Fake>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> impl IntoResponse {
    if headers.get("authorization").and_then(|v| v.to_str().ok()) != Some("Bearer test-key") {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let channels = fake.sockets.lock().unwrap().take();
    ws.on_upgrade(move |socket| relay(socket, channels))
        .into_response()
}

async fn relay(socket: WebSocket, channels: Option<Channels>) {
    let Some((mut to_worker, from_worker)) = channels else {
        return;
    };
    let (mut sink, mut stream) = socket.split();
    loop {
        tokio::select! {
            message = to_worker.recv() => {
                let Some(message) = message else { break };
                let text = serde_json::to_string(&message).unwrap();
                if sink.send(Message::Text(text.into())).await.is_err() { break; }
            }
            frame = stream.next() => match frame {
                Some(Ok(Message::Text(text))) => {
                    let _ = from_worker.send(serde_json::from_str(&text).unwrap()).await;
                }
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                Some(Ok(_)) => {}
            }
        }
    }
}

struct Harness {
    addr: SocketAddr,
    fake: Fake,
    to_worker: mpsc::Sender<ServerMessage>,
    from_worker: mpsc::Receiver<WorkerMessage>,
    tier: SandboxTier,
    shutdown: CancellationToken,
    stopped: tokio::task::JoinHandle<()>,
    _cache: tempfile::TempDir,
}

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

async fn start(preference: Preference) -> Harness {
    let fake = Fake::default();
    let (to_worker, to_worker_rx) = mpsc::channel(16);
    let (from_worker_tx, from_worker) = mpsc::channel(16);
    *fake.sockets.lock().unwrap() = Some((to_worker_rx, from_worker_tx));
    let app = Router::new()
        .route("/blobs/{hash}", get(blob))
        .route("/upload/{name}", put(upload))
        .route("/internal/worker", get(socket))
        .with_state(fake.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let cache = tempfile::tempdir().unwrap();
    let sandbox = Sandbox::detect(preference, Limits::default())
        .await
        .unwrap();
    let tier = sandbox.tier();
    let worker = Worker::new(WorkerConfig {
        server_url: format!("http://{addr}"),
        key: "test-key".into(),
        name: "test".into(),
        slots: 2,
        cache_dir: cache.path().to_path_buf(),
        sandbox,
        http: reqwest::Client::new(),
    });
    let shutdown = CancellationToken::new();
    let stopped = tokio::spawn(worker.run(shutdown.clone()));
    let mut harness = Harness {
        addr,
        fake,
        to_worker,
        from_worker,
        tier,
        shutdown,
        stopped,
        _cache: cache,
    };
    match harness.next().await {
        WorkerMessage::Hello {
            protocol, slots, ..
        } => {
            assert_eq!(protocol, PROTOCOL_VERSION);
            assert_eq!(slots, 2);
        }
        other => panic!("expected hello, got {other:?}"),
    }
    harness
}

impl Harness {
    async fn next(&mut self) -> WorkerMessage {
        tokio::time::timeout(Duration::from_secs(120), self.from_worker.recv())
            .await
            .expect("worker did not answer")
            .expect("worker disconnected")
    }

    fn presigned(&self, path: &str) -> Presigned {
        Presigned {
            url: format!("http://{}{path}", self.addr),
            headers: vec![],
        }
    }

    fn job(&self, project: Uuid, files: &[(&str, &str)], main: &str) -> Job {
        let job_id = Uuid::now_v7();
        let files = files
            .iter()
            .map(|(path, text)| {
                let hash = hex::encode(Sha256::digest(text.as_bytes()));
                self.fake
                    .blobs
                    .lock()
                    .unwrap()
                    .insert(hash.clone(), text.as_bytes().to_vec());
                ManifestFile {
                    path: (*path).into(),
                    size: text.len() as u64,
                    get: self.presigned(&format!("/blobs/{hash}")),
                    hash,
                }
            })
            .collect();
        Job {
            job_id,
            project_id: project,
            engine: Engine::Pdflatex,
            main_file: main.into(),
            files,
            outputs: OutputTargets {
                pdf: self.presigned(&format!("/upload/{job_id}.pdf")),
                synctex: self.presigned(&format!("/upload/{job_id}.synctex.gz")),
                log: self.presigned(&format!("/upload/{job_id}.log")),
                blg: self.presigned(&format!("/upload/{job_id}.blg")),
            },
            timeout_secs: 60,
            clean: false,
        }
    }

    async fn run(&mut self, job: Job) -> JobResult {
        let job_id = job.job_id;
        self.to_worker
            .send(ServerMessage::Job(Box::new(job)))
            .await
            .unwrap();
        loop {
            match self.next().await {
                WorkerMessage::Started { job_id: started } => assert_eq!(started, job_id),
                WorkerMessage::Finished(result) => {
                    assert_eq!(result.job_id, job_id);
                    return *result;
                }
                other => panic!("unexpected {other:?}"),
            }
        }
    }

    fn uploaded(&self, name: &str) -> Option<Vec<u8>> {
        self.fake.uploads.lock().unwrap().get(name).cloned()
    }
}

const MAIN: &str =
    "\\documentclass{article}\n\\begin{document}\n\\input{chapters/one}\n\\end{document}\n";

#[tokio::test]
async fn builds_a_project_and_reuses_its_cache() {
    if !tex_available() {
        return;
    }
    let mut h = start(Preference::Auto).await;
    eprintln!("sandbox tier: {:?}", h.tier);
    let project = Uuid::now_v7();
    let job = h.job(
        project,
        &[("main.tex", MAIN), ("chapters/one.tex", "First version.\n")],
        "main.tex",
    );
    let id = job.job_id;
    let result = h.run(job).await;
    assert_eq!(result.outcome, Outcome::Success, "{result:?}");
    assert_eq!(result.pages, Some(1));
    assert_eq!(result.fetched, 2);
    assert!(
        h.uploaded(&format!("{id}.pdf"))
            .unwrap()
            .starts_with(b"%PDF")
    );
    assert!(result.produced.synctex.is_some());
    let log = String::from_utf8(h.uploaded(&format!("{id}.log")).unwrap()).unwrap();
    assert!(log.contains("chapters/one.tex"));

    // Only the changed file is fetched the second time.
    let job = h.job(
        project,
        &[
            ("main.tex", MAIN),
            ("chapters/one.tex", "Second version.\n"),
        ],
        "main.tex",
    );
    let result = h.run(job).await;
    assert_eq!(result.outcome, Outcome::Success);
    assert_eq!(result.fetched, 1);

    // A document with errors still reports them in the log; one that
    // cannot produce a page fails without a PDF.
    let job = h.job(
        project,
        &[(
            "main.tex",
            "\\documentclass{article}\n\\begin{document}\n\\undefined\n\\end{document}\n",
        )],
        "main.tex",
    );
    let id = job.job_id;
    let result = h.run(job).await;
    assert_eq!(result.outcome, Outcome::Failure, "{result:?}");
    assert!(h.uploaded(&format!("{id}.pdf")).is_none());
    let log = String::from_utf8(h.uploaded(&format!("{id}.log")).unwrap()).unwrap();
    assert!(log.contains("Undefined control sequence"));

    h.to_worker.send(ServerMessage::Drain).await.unwrap();
    tokio::time::timeout(Duration::from_secs(10), h.stopped)
        .await
        .expect("worker did not stop after drain")
        .unwrap();
}

#[tokio::test]
async fn endless_builds_time_out_and_can_be_stopped() {
    if !tex_available() {
        return;
    }
    let mut h = start(Preference::Auto).await;
    let endless =
        "\\documentclass{article}\n\\begin{document}\n\\loop\\iftrue\\repeat\n\\end{document}\n";
    let mut job = h.job(Uuid::now_v7(), &[("main.tex", endless)], "main.tex");
    job.timeout_secs = 2;
    let result = h.run(job).await;
    assert_eq!(result.outcome, Outcome::Timeout);
    assert!(result.duration_ms < 10_000, "{result:?}");

    let job = h.job(Uuid::now_v7(), &[("main.tex", endless)], "main.tex");
    let job_id = job.job_id;
    h.to_worker
        .send(ServerMessage::Job(Box::new(job)))
        .await
        .unwrap();
    assert!(matches!(h.next().await, WorkerMessage::Started { .. }));
    tokio::time::sleep(Duration::from_millis(500)).await;
    h.to_worker
        .send(ServerMessage::Stop { job_id })
        .await
        .unwrap();
    match h.next().await {
        WorkerMessage::Finished(result) => assert_eq!(result.outcome, Outcome::Stopped),
        other => panic!("unexpected {other:?}"),
    }
    h.shutdown.cancel();
}

#[tokio::test]
async fn bad_manifests_are_refused() {
    if !tex_available() {
        return;
    }
    let mut h = start(Preference::Auto).await;
    let job = h.job(Uuid::now_v7(), &[("../escape.tex", "x")], "../escape.tex");
    let result = h.run(job).await;
    assert_eq!(result.outcome, Outcome::Error);
    assert!(result.detail.unwrap().contains("unsafe path"));

    let mut job = h.job(Uuid::now_v7(), &[("main.tex", MAIN)], "main.tex");
    job.files[0].hash = hex::encode(Sha256::digest(b"something else"));
    let result = h.run(job).await;
    assert_eq!(result.outcome, Outcome::Error);
    assert!(result.detail.unwrap().contains("does not match"));
}

#[tokio::test]
async fn the_namespace_sandbox_hides_the_host() {
    if !tex_available() {
        return;
    }
    let mut h = start(Preference::Auto).await;
    if h.tier != SandboxTier::Namespaces {
        assert!(
            std::env::var_os("TEST_SANDBOX_NAMESPACES").is_none(),
            "bubblewrap must work here"
        );
        eprintln!("bubblewrap is not usable: skipping");
        return;
    }
    let doc =
        "\\documentclass{article}\n\\begin{document}\n\\input{/etc/hostname}\n\\end{document}\n";
    let job = h.job(Uuid::now_v7(), &[("main.tex", doc)], "main.tex");
    let id = job.job_id;
    let result = h.run(job).await;
    assert_ne!(result.outcome, Outcome::Error, "{result:?}");
    let log = String::from_utf8(h.uploaded(&format!("{id}.log")).unwrap()).unwrap();
    // The file exists on the host but not in the sandbox.
    assert!(std::path::Path::new("/etc/hostname").exists());
    assert!(log.contains("/etc/hostname.tex' not found"), "{log}");
}

#[tokio::test]
async fn the_plain_tier_builds_too() {
    if !tex_available() {
        return;
    }
    let mut h = start(Preference::Plain).await;
    assert_eq!(h.tier, SandboxTier::Plain);
    let job = h.job(
        Uuid::now_v7(),
        &[("main.tex", MAIN), ("chapters/one.tex", "Plain tier.\n")],
        "main.tex",
    );
    let result = h.run(job).await;
    assert_eq!(result.outcome, Outcome::Success, "{result:?}");
    assert_eq!(result.pages, Some(1));
}
