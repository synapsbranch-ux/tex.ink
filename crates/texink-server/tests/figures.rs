#![allow(clippy::unwrap_used, clippy::expect_used)]
//! AI figures and images against a fake model: a figure whose first preview
//! fails is fixed from the compile errors, both calls are billed, and the
//! result carries the code and the preview PDF; an image is stored in the
//! project's `images` folder, billed, and counted against the monthly quota.

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::post;
use base64::Engine as _;
use common::TestApp;
use common::collab_client::{new_doc, new_project, user_id};
use serde_json::{Value, json};
use sqlx::PgPool;
use texink_config::Config;
use texink_db::ai::NewUsage;
use texink_db::compiles::{CompileState, Finish};
use texink_db::projects::DbRole;

const BROKEN: &str = "\\usetikzlibrary{arrows.meta}\n\\begin{tikzpicture}\n\\draw[->] (0,0) -- (2,0) \\nonsense;\n\\end{tikzpicture}";
const FIXED: &str = "```latex\n\\usetikzlibrary{arrows.meta}\n\\begin{tikzpicture}\n\\draw[-{Stealth}] (0,0) -- (2,0) node[right] {$x$};\n\\end{tikzpicture}\n```";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDRfake-image-bytes";

fn sse(text: &str, cost: f64) -> String {
    let chunk = json!({"model": "fake/large", "choices": [{"delta": {"content": text}, "finish_reason": "stop"}]});
    format!(
        "data: {chunk}\n\ndata: {{\"choices\":[],\"usage\":{{\"prompt_tokens\":50,\"completion_tokens\":40,\"cost\":{cost}}}}}\n\ndata: [DONE]\n\n"
    )
}

/// Answers figure calls (broken code first, then fixed) and image calls.
async fn fake_model() -> (String, Arc<Mutex<Vec<Value>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let chat_log = seen.clone();
    let image_log = seen.clone();
    let app = Router::new()
        .route(
            "/api/v1/chat/completions",
            post(move |body: String| {
                let log = chat_log.clone();
                async move {
                    let request: Value = serde_json::from_str(&body).unwrap();
                    let fixing = request["messages"].as_array().unwrap().len() > 2;
                    log.lock().unwrap().push(request);
                    let text = if fixing { FIXED } else { BROKEN };
                    ([("content-type", "text/event-stream")], sse(text, 0.002)).into_response()
                }
            }),
        )
        .route(
            "/api/v1/images",
            post(move |body: String| {
                let log = image_log.clone();
                async move {
                    log.lock()
                        .unwrap()
                        .push(serde_json::from_str(&body).unwrap());
                    let b64 = base64::engine::general_purpose::STANDARD.encode(PNG);
                    axum::Json(json!({
                        "created": 1,
                        "data": [{"b64_json": b64, "media_type": "image/png"}],
                        "usage": {"prompt_tokens": 10, "completion_tokens": 0, "cost": 0.04}
                    }))
                    .into_response()
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}/api/v1"), seen)
}

/// Stands in for a compile worker: a preview with `\nonsense` fails with an
/// error, any other builds a PDF.
fn fake_worker(app: &TestApp, manifests: Arc<Mutex<Vec<String>>>) {
    let db = app.db.clone();
    let storage = app.state.storage().clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(50)).await;
            let claimed = db
                .compiles()
                .claim("http://fake", |c| c.first().map(|c| (c.id, "fake".into())))
                .await
                .unwrap();
            let Some(compile) = claimed else { continue };
            let hash = compile.manifest[0]["hash"].as_str().unwrap().to_owned();
            let source = storage
                .get(&texink_storage::BlobHash::parse(&hash).unwrap())
                .await
                .unwrap();
            let source = String::from_utf8(source.to_vec()).unwrap();
            manifests.lock().unwrap().push(format!(
                "{}|{}|{}",
                compile.main_file, compile.trial, source
            ));
            let broken = source.contains("\\nonsense");
            db.compiles()
                .finish(
                    compile.id,
                    Finish {
                        state: if broken {
                            CompileState::Failed
                        } else {
                            CompileState::Succeeded
                        },
                        duration_ms: 300,
                        pages: if broken { None } else { Some(1) },
                        produced: if broken {
                            json!({"log": true})
                        } else {
                            json!({"pdf": true, "log": true})
                        },
                        entries: if broken {
                            json!([{"level": "error", "message": "Undefined control sequence", "line": 5, "context": "\\nonsense"}])
                        } else {
                            json!([])
                        },
                        detail: None,
                    },
                )
                .await
                .unwrap();
        }
    });
}

/// The events of a server-sent event body: (name, data).
fn events(body: &Value) -> Vec<(String, Value)> {
    let text = body.as_str().expect("an event stream");
    text.split("\n\n")
        .filter_map(|block| {
            let mut name = String::new();
            let mut data = String::new();
            for line in block.lines() {
                if let Some(v) = line.strip_prefix("event:") {
                    name = v.trim().to_owned();
                } else if let Some(v) = line.strip_prefix("data:") {
                    data.push_str(v.trim_start());
                }
            }
            (!name.is_empty()).then(|| (name, serde_json::from_str(&data).unwrap_or(Value::Null)))
        })
        .collect()
}

async fn setup(pool: PgPool) -> (TestApp, Arc<Mutex<Vec<Value>>>, String, uuid::Uuid) {
    let (url, seen) = fake_model().await;
    let mut config = Config::default();
    config.ai.openrouter_api_key = "test-openrouter-key".into();
    config.ai.openrouter_base_url = url;
    config.ai.large_model = "fake/large".into();
    config.ai.image_model = "fake/image".into();
    let app = TestApp::with_config(pool, config);
    let token = app.login("ada");
    let project = new_project(&app, &token).await;
    new_doc(
        &app,
        &token,
        project,
        "main.tex",
        "\\documentclass{article}\n\\begin{document}\nHi\n\\end{document}\n",
    )
    .await;
    (app, seen, token, project)
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn a_figure_is_fixed_until_its_preview_builds(pool: PgPool) {
    let (app, seen, token, project) = setup(pool).await;
    let manifests = Arc::new(Mutex::new(Vec::new()));
    fake_worker(&app, manifests.clone());

    let (status, body) = app
        .post(
            &format!("/api/v1/projects/{project}/ai/figure"),
            Some(&token),
            json!({"description": "An arrow along the x axis"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let events = events(&body);
    let stages: Vec<String> = events
        .iter()
        .filter(|(n, _)| n == "status")
        .map(|(_, d)| format!("{}{}", d["stage"].as_str().unwrap(), d["attempt"]))
        .collect();
    assert_eq!(stages, ["drawing1", "compiling1", "fixing2", "compiling2"]);
    let (name, done) = events.last().unwrap();
    assert_eq!(name, "done", "{done}");
    assert_eq!(done["ok"], true);
    assert_eq!(done["attempts"], 2);
    assert_eq!(
        done["preamble"],
        json!(["\\usepackage{tikz}", "\\usetikzlibrary{arrows.meta}"])
    );
    assert!(
        done["body"]
            .as_str()
            .unwrap()
            .starts_with("\\begin{tikzpicture}")
    );
    assert!(done["pdf_url"].as_str().unwrap().contains("pdf"));
    // Two calls at 0.002 USD: 200 millicredits each.
    assert_eq!(done["millicredits"], 400);
    assert_eq!(done["credits"]["remaining_millicredits"], 100_000 - 400);

    // The previews were standalone trial compiles of the figure alone.
    let manifests = manifests.lock().unwrap().clone();
    assert_eq!(manifests.len(), 2);
    assert!(
        manifests[0].starts_with("texink-figure.tex|true|\\documentclass[border=6pt]{standalone}")
    );
    // The fix request carried the compile error.
    let requests = seen.lock().unwrap().clone();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0]["model"], "fake/large");
    let fix = requests[1]["messages"].as_array().unwrap().last().unwrap()["content"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        fix.contains("line 5: Undefined control sequence (\\nonsense)"),
        "{fix}"
    );
    // The project's own compile is untouched.
    let (status, _) = app
        .get(&format!("/api/v1/projects/{project}/compile"), Some(&token))
        .await;
    assert!(status == StatusCode::OK || status == StatusCode::NO_CONTENT);

    // Viewers cannot draw figures.
    let viewer = app.login("vic");
    let viewer_id = user_id(&app, &viewer).await;
    app.db
        .projects()
        .upsert_member(project, viewer_id, DbRole::Viewer)
        .await
        .unwrap();
    let (status, _) = app
        .post(
            &format!("/api/v1/projects/{project}/ai/figure"),
            Some(&viewer),
            json!({"description": "A circle"}),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = app
        .post(
            &format!("/api/v1/projects/{project}/ai/figure"),
            Some(&token),
            json!({"description": "  "}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn images_are_stored_billed_and_limited(pool: PgPool) {
    let (app, seen, token, project) = setup(pool).await;
    let url = format!("/api/v1/projects/{project}/ai/image");

    let (status, body) = app
        .post(
            &url,
            Some(&token),
            json!({"prompt": "A red panda astronaut", "aspect_ratio": "16:9"}),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let events = events(&body);
    assert_eq!(events[0].0, "status");
    let (name, done) = events.last().unwrap();
    assert_eq!(name, "done", "{done}");
    assert_eq!(done["path"], "images/a-red-panda-astronaut.png");
    assert_eq!(done["millicredits"], 4000);
    assert_eq!(done["images_left"], 4);
    let request = seen.lock().unwrap()[0].clone();
    assert_eq!(request["model"], "fake/image");
    assert_eq!(request["aspect_ratio"], "16:9");
    assert_eq!(request["response_format"], "b64_json");
    assert!(request.get("input_references").is_none());

    // The file is in the project, with the image's bytes.
    let file_id = done["file_id"].as_str().unwrap();
    let (_, files) = app
        .get(&format!("/api/v1/projects/{project}/files"), Some(&token))
        .await;
    let names: Vec<&str> = files
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap())
        .collect();
    assert!(
        names.contains(&"images") && names.contains(&"a-red-panda-astronaut.png"),
        "{names:?}"
    );
    let (status, content) = app
        .get(
            &format!("/api/v1/projects/{project}/files/{file_id}/content"),
            Some(&token),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{content}");

    // A reference picture must be a picture of the project.
    for bad in ["nope.png", "main.tex"] {
        let (status, body) = app
            .post(
                &url,
                Some(&token),
                json!({"prompt": "Like this", "references": [bad]}),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    }

    // The same prompt again, following the first picture, gets a new name.
    let (_, body) = app
        .post(
            &url,
            Some(&token),
            json!({"prompt": "A red panda astronaut", "references": ["images/a-red-panda-astronaut.png"]}),
        )
        .await;
    let request = seen.lock().unwrap().last().unwrap().clone();
    let reference = request["input_references"][0].clone();
    assert_eq!(reference["type"], "image_url");
    assert!(
        reference["image_url"]["url"]
            .as_str()
            .unwrap()
            .starts_with("data:image/png;base64,")
    );
    let events2 = self::events(&body);
    assert_eq!(
        events2.last().unwrap().1["path"],
        "images/a-red-panda-astronaut-2.png"
    );

    // The free plan's five images a month run out.
    let me = user_id(&app, &token).await;
    let workspace = app.db.users().personal_workspace(me).await.unwrap();
    for _ in 0..3 {
        app.db
            .ai()
            .record_usage(
                &NewUsage {
                    workspace_id: workspace,
                    user_id: me,
                    project_id: Some(project),
                    operation: "image",
                    model: "fake/image",
                    prompt_tokens: 0,
                    completion_tokens: 0,
                    cost_micro_usd: 0,
                    own_key: false,
                },
                100_000,
            )
            .await
            .unwrap();
    }
    let (status, body) = app
        .post(&url, Some(&token), json!({"prompt": "One more"}))
        .await;
    assert_eq!(status, StatusCode::PAYMENT_REQUIRED, "{body}");
    assert_eq!(body["error"]["limit"], "images_monthly");
    let (status, _) = app
        .post(
            &url,
            Some(&token),
            json!({"prompt": "x", "aspect_ratio": "5:1"}),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}
