#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Choosing AI models: the offered list, a member's choice reaching
//! OpenRouter, refusals for unlisted or wrong-kind models, and going back
//! to the default.

mod common;

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::http::{Method, StatusCode};
use axum::response::IntoResponse;
use axum::routing::post;
use common::TestApp;
use serde_json::{Value, json};
use sqlx::PgPool;
use texink_config::Config;

/// Starts a fake OpenRouter that records the model of each chat call.
async fn fake_openrouter() -> (String, Arc<Mutex<Vec<String>>>) {
    let models = Arc::new(Mutex::new(Vec::new()));
    let seen = models.clone();
    let app = Router::new().route(
        "/api/v1/chat/completions",
        post(move |axum::Json(body): axum::Json<Value>| {
            let seen = seen.clone();
            async move {
                let model = body["model"].as_str().unwrap_or_default().to_owned();
                seen.lock().unwrap().push(model.clone());
                let chunks = [
                    format!("data: {{\"model\":\"{model}\",\"choices\":[{{\"delta\":{{\"content\":\"Better text.\"}},\"finish_reason\":\"stop\"}}]}}\n\n"),
                    "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":40,\"completion_tokens\":6,\"cost\":0.001}}\n\n".into(),
                    "data: [DONE]\n\n".into(),
                ];
                ([("content-type", "text/event-stream")], chunks.concat()).into_response()
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}/api/v1"), models)
}

async fn put(app: &TestApp, token: &str, body: Value) -> (StatusCode, Value) {
    app.call(Method::PUT, "/api/v1/me/ai-models", Some(token), Some(body))
        .await
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn members_choose_their_models(pool: PgPool) {
    let (url, seen) = fake_openrouter().await;
    let mut config = Config::default();
    config.ai.openrouter_base_url = url;
    config.ai.openrouter_api_key = "sk-or-v1-server".into();
    config.ai.small_model = "fake/small".into();
    let app = TestApp::with_config(pool, config);
    let token = app.login("ada");

    // The list, the defaults and no choice yet.
    let (status, settings) = app.get("/api/v1/me/ai-models", Some(&token)).await;
    assert_eq!(status, StatusCode::OK, "{settings}");
    assert_eq!(settings["defaults"]["quick"], "fake/small");
    assert_eq!(settings["effective"]["quick"], "fake/small");
    assert_eq!(settings["chosen"]["quick"], Value::Null);
    assert_eq!(settings["custom_allowed"], false);
    let options = settings["options"].as_array().unwrap();
    assert!(options.iter().any(|o| o["kind"] == "image"));
    let sonnet = options
        .iter()
        .find(|o| o["id"] == "anthropic/claude-sonnet-5.5")
        .unwrap();
    assert_eq!(sonnet["provider"], "anthropic");
    assert_eq!(sonnet["kind"], "text");

    // A listed model is saved and used for quick edits.
    let (status, settings) = put(
        &app,
        &token,
        json!({"quick": "anthropic/claude-sonnet-5.5", "image": "google/gemini-3-pro-image"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{settings}");
    assert_eq!(
        settings["effective"]["quick"],
        "anthropic/claude-sonnet-5.5"
    );
    assert_eq!(settings["effective"]["image"], "google/gemini-3-pro-image");
    let (_, project) = app
        .post(
            "/api/v1/projects",
            Some(&token),
            json!({"name": "Paper", "starter": false}),
        )
        .await;
    let id = project["id"].as_str().unwrap();
    let (status, _) = app
        .post(
            &format!("/api/v1/projects/{id}/ai/quick"),
            Some(&token),
            json!({"action": "rephrase", "selection": "Some text."}),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        seen.lock().unwrap().last().map(String::as_str),
        Some("anthropic/claude-sonnet-5.5")
    );

    // Unlisted models need one's own key; a text model cannot draw.
    let (status, error) = put(&app, &token, json!({"quick": "someone/secret-model"})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        error["error"]["message"]
            .as_str()
            .unwrap()
            .contains("own OpenRouter key")
    );
    let (status, _) = put(
        &app,
        &token,
        json!({"image": "anthropic/claude-sonnet-5.5"}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = put(&app, &token, json!({"agent": "x", "extra": 1})).await;
    assert!(status.is_client_error());

    // Null goes back to the default.
    let (status, settings) = put(&app, &token, json!({"quick": null})).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(settings["effective"]["quick"], "fake/small");
    assert_eq!(settings["chosen"]["image"], Value::Null);
    app.post(
        &format!("/api/v1/projects/{id}/ai/quick"),
        Some(&token),
        json!({"action": "rephrase", "selection": "Some text."}),
    )
    .await;
    assert_eq!(
        seen.lock().unwrap().last().map(String::as_str),
        Some("fake/small")
    );
}
