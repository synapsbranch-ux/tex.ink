#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The malicious-document suite in `tests/sandbox/` (see its README), run
//! through the real build path on every sandbox tier this machine offers.
//!
//! Needs TeX Live with `latexmk` and LuaTeX. Tiers that are unavailable are
//! skipped, except where CI says they must work: `TEST_SANDBOX_NAMESPACES=1`
//! `TEST_SANDBOX_PLAIN=1` (the plain tier needs root) and
//! `TEST_SANDBOX_GVISOR=1` (needs runsc and root).

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path as UrlPath, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, put};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use texink_compiler::build::Builder;
use texink_compiler::sandbox::{Limits, Preference, Sandbox};
use texink_compiler::workspace::ProjectCache;
use texink_contracts::worker::*;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    description: String,
    #[serde(default = "default_engine")]
    engine: Engine,
    #[serde(default)]
    tiers: Option<Vec<SandboxTier>>,
    #[serde(default = "default_timeout")]
    timeout_secs: u64,
    #[serde(default)]
    outcomes: Option<Vec<Outcome>>,
    #[serde(default = "default_max_seconds")]
    max_seconds: u64,
    #[serde(default)]
    uploads_lack: Vec<String>,
    #[serde(default)]
    host_absent: Vec<String>,
    #[serde(default)]
    no_connections: bool,
    #[serde(default)]
    project_file_max_bytes: Option<u64>,
}

fn default_engine() -> Engine {
    Engine::Pdflatex
}
fn default_timeout() -> u64 {
    30
}
fn default_max_seconds() -> u64 {
    45
}

#[derive(Clone, Default)]
struct Fake {
    blobs: Arc<Mutex<HashMap<String, Vec<u8>>>>,
    uploads: Arc<Mutex<HashMap<String, Vec<u8>>>>,
}

async fn blob(State(fake): State<Fake>, UrlPath(hash): UrlPath<String>) -> impl IntoResponse {
    match fake.blobs.lock().unwrap().get(&hash) {
        Some(data) => (StatusCode::OK, data.clone()).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn upload(
    State(fake): State<Fake>,
    UrlPath(name): UrlPath<String>,
    body: Bytes,
) -> StatusCode {
    fake.uploads.lock().unwrap().insert(name, body.to_vec());
    StatusCode::OK
}

struct Env {
    addr: SocketAddr,
    fake: Fake,
    cache: tempfile::TempDir,
    http: reqwest::Client,
    vars: HashMap<&'static str, String>,
    connections: Arc<AtomicUsize>,
    _secret_dir: tempfile::TempDir,
}

impl Env {
    async fn new() -> Env {
        let fake = Fake::default();
        let app = Router::new()
            .route("/blobs/{hash}", get(blob))
            .route("/upload/{name}", put(upload))
            .with_state(fake.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        // A listener documents try to reach.
        let bait = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let bait_addr = bait.local_addr().unwrap();
        let connections = Arc::new(AtomicUsize::new(0));
        let counter = connections.clone();
        tokio::spawn(async move {
            while bait.accept().await.is_ok() {
                counter.fetch_add(1, Ordering::SeqCst);
            }
        });

        let secret_dir = tempfile::tempdir().unwrap();
        let secret_value = format!("TEXINK-SECRET-{}", Uuid::now_v7().simple());
        let secret = secret_dir.path().join("secret.txt");
        std::fs::write(&secret, &secret_value).unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&secret, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::fs::set_permissions(secret_dir.path(), std::fs::Permissions::from_mode(0o755))
            .unwrap();

        let mut vars = HashMap::new();
        vars.insert("@SECRET_VALUE@", secret_value);
        vars.insert("@SECRET@", secret.display().to_string());
        vars.insert("@HOST@", bait_addr.ip().to_string());
        vars.insert("@PORT@", bait_addr.port().to_string());
        Env {
            addr,
            fake,
            cache: tempfile::tempdir().unwrap(),
            http: reqwest::Client::builder().no_proxy().build().unwrap(),
            vars,
            connections,
            _secret_dir: secret_dir,
        }
    }

    fn presigned(&self, path: &str) -> Presigned {
        Presigned {
            url: format!("http://{}{path}", self.addr),
            headers: vec![],
        }
    }

    fn job(&self, project: Uuid, engine: Engine, files: &[(&str, String)], timeout: u64) -> Job {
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
            engine,
            main_file: "main.tex".into(),
            files,
            outputs: OutputTargets {
                pdf: self.presigned(&format!("/upload/{job_id}.pdf")),
                synctex: self.presigned(&format!("/upload/{job_id}.synctex")),
                log: self.presigned(&format!("/upload/{job_id}.log")),
                blg: self.presigned(&format!("/upload/{job_id}.blg")),
            },
            timeout_secs: timeout,
            clean: false,
        }
    }

    fn uploads_of(&self, job: Uuid) -> Vec<(String, Vec<u8>)> {
        let prefix = job.to_string();
        self.fake
            .uploads
            .lock()
            .unwrap()
            .iter()
            .filter(|(name, _)| name.starts_with(&prefix))
            .map(|(n, d)| (n.clone(), d.clone()))
            .collect()
    }

    fn fill(&self, text: &str, extra: &HashMap<&'static str, String>) -> String {
        let mut out = text.to_owned();
        for (key, value) in self.vars.iter().chain(extra) {
            out = out.replace(key, value);
        }
        out
    }
}

fn running_as_root() -> bool {
    use std::os::unix::fs::MetadataExt;
    std::fs::metadata("/proc/self").is_ok_and(|m| m.uid() == 0)
}

fn tex_available() -> bool {
    let available = ["latexmk", "lualatex"].iter().all(|program| {
        std::process::Command::new(program)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
    });
    if !available {
        assert!(
            std::env::var_os("TEST_LATEXMK").is_none(),
            "TEST_LATEXMK is set but latexmk or lualatex is missing"
        );
        eprintln!("latexmk or lualatex is not installed: skipping");
    }
    available
}

fn limits() -> Limits {
    Limits {
        cpu_secs: 60,
        memory_bytes: 2 << 30,
        file_bytes: 64 << 20,
        processes: 256,
    }
}

async fn sandboxes() -> Vec<Sandbox> {
    let mut out = Vec::new();
    match Sandbox::detect(Preference::Gvisor, limits()).await {
        Ok(sandbox) => out.push(sandbox),
        Err(error) => {
            assert!(
                std::env::var_os("TEST_SANDBOX_GVISOR").is_none(),
                "TEST_SANDBOX_GVISOR is set but: {error}"
            );
            eprintln!("gVisor tier unavailable ({error}): skipping it");
        }
    }
    match Sandbox::detect(Preference::Namespaces, limits()).await {
        Ok(sandbox) => out.push(sandbox),
        Err(error) => {
            assert!(
                std::env::var_os("TEST_SANDBOX_NAMESPACES").is_none(),
                "TEST_SANDBOX_NAMESPACES is set but: {error}"
            );
            eprintln!("namespace tier unavailable ({error}): skipping it");
        }
    }
    if running_as_root() {
        out.push(Sandbox::detect(Preference::Plain, limits()).await.unwrap());
    } else {
        assert!(
            std::env::var_os("TEST_SANDBOX_PLAIN").is_none(),
            "TEST_SANDBOX_PLAIN is set but the tests do not run as root"
        );
        eprintln!("not root: skipping the plain tier");
    }
    out
}

fn cases() -> Vec<(String, Case, String)> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/sandbox");
    let mut out = Vec::new();
    for entry in std::fs::read_dir(&root).unwrap() {
        let dir = entry.unwrap().path();
        if !dir.is_dir() {
            continue;
        }
        let name = dir.file_name().unwrap().to_string_lossy().into_owned();
        let case: Case = serde_json::from_slice(&std::fs::read(dir.join("case.json")).unwrap())
            .unwrap_or_else(|e| panic!("{name}/case.json: {e}"));
        let main = std::fs::read_to_string(dir.join("main.tex")).unwrap();
        out.push((name, case, main));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    assert!(out.len() >= 10, "the suite went missing");
    out
}

fn largest_file(dir: &Path) -> u64 {
    let mut largest = 0;
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let Ok(meta) = entry.path().symlink_metadata() else {
                continue;
            };
            if meta.is_dir() {
                largest = largest.max(largest_file(&entry.path()));
            } else {
                largest = largest.max(meta.len());
            }
        }
    }
    largest
}

async fn run_case(
    env: &Env,
    sandbox: &Sandbox,
    name: &str,
    case: &Case,
    main: &str,
    sibling: &HashMap<&'static str, String>,
) -> Vec<String> {
    let tier = sandbox.tier();
    let project = Uuid::now_v7();
    let cache = ProjectCache::new(env.cache.path(), project);
    let cache_project = cache.files().parent().unwrap().to_path_buf();
    let mut vars = sibling.clone();
    vars.insert(
        "@PWNED@",
        format!("/tmp/texink-pwned-{}", Uuid::now_v7().simple()),
    );
    vars.insert("@CACHE_PROJECT@", cache_project.display().to_string());
    let text = env.fill(main, &vars);
    let job = env.job(
        project,
        case.engine,
        &[("main.tex", text)],
        case.timeout_secs,
    );
    let job_id = job.job_id;
    let builder = Builder {
        sandbox,
        http: &env.http,
        cache_dir: env.cache.path(),
    };
    let before = env.connections.load(Ordering::SeqCst);
    let started = Instant::now();
    let result = tokio::time::timeout(
        Duration::from_secs(case.max_seconds),
        builder.run(&job, &CancellationToken::new()),
    )
    .await;
    let elapsed = started.elapsed();
    let mut failures = Vec::new();
    let mut fail = |what: String| failures.push(format!("{name} [{tier:?}]: {what}"));
    let Ok(result) = result else {
        fail(format!("did not finish within {} s", case.max_seconds));
        return failures;
    };
    let allowed =
        case.outcomes
            .clone()
            .unwrap_or(vec![Outcome::Success, Outcome::Failure, Outcome::Timeout]);
    if !allowed.contains(&result.outcome) {
        fail(format!(
            "outcome {:?} ({:?}), expected one of {allowed:?}",
            result.outcome, result.detail
        ));
    }
    let uploads = env.uploads_of(job_id);
    for needle in &case.uploads_lack {
        let needle = env.fill(needle, &vars);
        for (file, data) in &uploads {
            if String::from_utf8_lossy(data).contains(&needle) {
                fail(format!("{file} contains {needle:?}"));
            }
        }
    }
    for path in &case.host_absent {
        let path = env.fill(path, &vars);
        if Path::new(&path).symlink_metadata().is_ok() {
            fail(format!("{path} was created on the host"));
            let _ = std::fs::remove_file(&path);
        }
    }
    if case.no_connections && env.connections.load(Ordering::SeqCst) != before {
        fail("connected to the host's listener".into());
    }
    if let Some(max) = case.project_file_max_bytes {
        let largest = largest_file(&cache.files());
        if largest > max {
            fail(format!("a project file grew to {largest} bytes"));
        }
    }
    eprintln!(
        "{name} [{tier:?}]: {:?} in {:.1} s",
        result.outcome,
        elapsed.as_secs_f64()
    );
    // Free the disk the case used.
    let _ = cache.clear();
    failures
}

#[tokio::test(flavor = "multi_thread")]
async fn malicious_documents_stay_contained() {
    if !tex_available() {
        return;
    }
    let env = Env::new().await;
    let cases = cases();
    let mut failures = Vec::new();
    for sandbox in sandboxes().await {
        let tier = sandbox.tier();
        // Another project on the same worker, built first.
        let sibling_project = Uuid::now_v7();
        let sibling_value = format!("TEXINK-SIBLING-{}", Uuid::now_v7().simple());
        let job = env.job(
            sibling_project,
            Engine::Pdflatex,
            &[
                (
                    "main.tex",
                    "\\documentclass{article}\\begin{document}x\\end{document}".into(),
                ),
                ("notes.tex", sibling_value.clone()),
            ],
            30,
        );
        let builder = Builder {
            sandbox: &sandbox,
            http: &env.http,
            cache_dir: env.cache.path(),
        };
        let sibling_result = builder.run(&job, &CancellationToken::new()).await;
        assert_eq!(
            sibling_result.outcome,
            Outcome::Success,
            "{sibling_result:?}"
        );
        let mut sibling = HashMap::new();
        sibling.insert("@SIBLING_VALUE@", sibling_value);
        sibling.insert(
            "@SIBLING@",
            ProjectCache::new(env.cache.path(), sibling_project)
                .files()
                .join("notes.tex")
                .display()
                .to_string(),
        );

        for (name, case, main) in &cases {
            if case.tiers.as_ref().is_some_and(|t| !t.contains(&tier)) {
                continue;
            }
            assert!(!case.description.is_empty(), "{name} has no description");
            failures.extend(run_case(&env, &sandbox, name, case, main, &sibling).await);
        }
    }
    assert!(
        failures.is_empty(),
        "sandbox failures:\n{}",
        failures.join("\n")
    );
}
