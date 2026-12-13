#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Bring your own AI key: a member saves an OpenRouter key (checked first,
//! stored encrypted), their AI calls then use it and spend no credits, a
//! refusal shows on the account page, and tokens cannot touch the key.

mod common;

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use common::TestApp;
use serde_json::{Value, json};
use sqlx::PgPool;
use texink_config::Config;

const GOOD: &str = "sk-or-v1-0123456789abcdef0123456789abcdef3f9a";

#[derive(Clone, Default)]
struct Fake {
    /// Keys OpenRouter accepts.
    accepted: Arc<Mutex<HashSet<String>>>,
    /// The key each chat call was made with.
    used: Arc<Mutex<Vec<String>>>,
}

fn bearer(headers: &HeaderMap) -> String {
    headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or_default()
        .to_owned()
}

async fn fake_openrouter() -> (String, Fake) {
    let fake = Fake::default();
    fake.accepted.lock().unwrap().insert(GOOD.to_owned());
    let (check, chat) = (fake.clone(), fake.clone());
    let app = Router::new()
        .route(
            "/api/v1/key",
            get(move |headers: HeaderMap| {
                let fake = check.clone();
                async move {
                    if fake.accepted.lock().unwrap().contains(&bearer(&headers)) {
                        axum::Json(json!({"data": {"label": "sk-or-v1-012...f9a", "limit": 20.0, "usage": 1.25}}))
                            .into_response()
                    } else {
                        (StatusCode::UNAUTHORIZED, axum::Json(json!({"error": {"message": "No auth credentials found"}})))
                            .into_response()
                    }
                }
            }),
        )
        .route(
            "/api/v1/chat/completions",
            post(move |headers: HeaderMap| {
                let fake = chat.clone();
                async move {
                    let key = bearer(&headers);
                    fake.used.lock().unwrap().push(key.clone());
                    if !fake.accepted.lock().unwrap().contains(&key) {
                        return (StatusCode::UNAUTHORIZED, axum::Json(json!({"error": {"message": "User not found."}})))
                            .into_response();
                    }
                    let chunks = [
                        "data: {\"model\":\"fake/small\",\"choices\":[{\"delta\":{\"content\":\"Better text.\"},\"finish_reason\":\"stop\"}]}\n\n",
                        "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":40,\"completion_tokens\":6,\"cost\":0.02}}\n\n",
                        "data: [DONE]\n\n",
                    ];
                    ([("content-type", "text/event-stream")], chunks.concat()).into_response()
                }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}/api/v1"), fake)
}

/// A server whose operator set no OpenRouter key: only members' own keys work.
fn config(base_url: &str) -> Config {
    let mut config = Config::default();
    config.ai.openrouter_base_url = base_url.into();
    config.ai.small_model = "fake/small".into();
    config
}

async fn project(app: &TestApp, token: &str) -> String {
    let (status, project) = app
        .post(
            "/api/v1/projects",
            Some(token),
            json!({"name": "Paper", "starter": false}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    project["id"].as_str().unwrap().to_owned()
}

async fn rephrase(app: &TestApp, token: &str, id: &str) -> (StatusCode, Value) {
    app.post(
        &format!("/api/v1/projects/{id}/ai/quick"),
        Some(token),
        json!({"action": "rephrase", "selection": "Some text."}),
    )
    .await
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn a_member_brings_their_own_key(pool: PgPool) {
    let (url, fake) = fake_openrouter().await;
    let app = TestApp::with_config(pool.clone(), config(&url));
    let token = app.login("ada");
    let id = project(&app, &token).await;

    // No server key and no own key: AI is off, the account page offers a key.
    let (_, ai) = app
        .get(&format!("/api/v1/projects/{id}/ai"), Some(&token))
        .await;
    assert_eq!(ai["available"], false);
    assert_eq!(ai["reason"], "not_configured");
    let (status, mine) = app.get("/api/v1/me/ai-key", Some(&token)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(mine["supported"], true);
    assert_eq!(mine["server_ai"], false);
    assert!(mine.get("key").is_none());

    // A key OpenRouter refuses, or that is not a key at all, is not saved.
    let (status, body) = app
        .call(
            Method::PUT,
            "/api/v1/me/ai-key",
            Some(&token),
            Some(json!({"key": "sk-or-v1-revoked-0000000000000000"})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("does not accept")
    );
    let (status, _) = app
        .call(
            Method::PUT,
            "/api/v1/me/ai-key",
            Some(&token),
            Some(json!({"key": "short key"})),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        app.get("/api/v1/me/ai-key", Some(&token))
            .await
            .1
            .get("key")
            .is_none()
    );

    // A good key is checked, saved encrypted and shown only by its end.
    let (status, mine) = app
        .call(
            Method::PUT,
            "/api/v1/me/ai-key",
            Some(&token),
            Some(json!({"key": format!("  {GOOD}\n")})),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{mine}");
    assert_eq!(mine["key"]["hint"], "…3f9a");
    assert_eq!(mine["key"]["enabled"], true);
    assert_eq!(mine["key"]["usage_usd"], 1.25);
    assert!(mine["key"]["verified_at"].is_string());
    assert!(!mine.to_string().contains(GOOD));
    let stored: Vec<u8> = sqlx::query_scalar("SELECT key_ciphertext FROM user_ai_keys")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(!String::from_utf8_lossy(&stored).contains("sk-or-"));

    // AI works now, with the member's key and no credits.
    let (_, ai) = app
        .get(&format!("/api/v1/projects/{id}/ai"), Some(&token))
        .await;
    assert_eq!(ai["available"], true, "{ai}");
    assert_eq!(ai["own_key"], true);
    let (status, body) = rephrase(&app, &token, &id).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let text = body.as_str().unwrap();
    assert!(text.contains("\"millicredits\":0"), "{text}");
    assert_eq!(fake.used.lock().unwrap().last().unwrap(), GOOD);
    let (_, ai) = app
        .get(&format!("/api/v1/projects/{id}/ai"), Some(&token))
        .await;
    assert_eq!(ai["credits"]["used_millicredits"], 0);
    let own: bool = sqlx::query_scalar("SELECT own_key FROM ai_usage")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(own);
    let (_, mine) = app.get("/api/v1/me/ai-key", Some(&token)).await;
    assert!(mine["key"]["last_used_at"].is_string());

    // Another member of the project does not ride on Ada's key.
    let bob = app.login("bob");
    let bob_project = project(&app, &bob).await;
    let (_, ai) = app
        .get(&format!("/api/v1/projects/{bob_project}/ai"), Some(&bob))
        .await;
    assert_eq!(ai["available"], false);

    // Turned off, the key stays but is not used.
    let (status, mine) = app
        .call(
            Method::PATCH,
            "/api/v1/me/ai-key",
            Some(&token),
            Some(json!({"enabled": false})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(mine["key"]["enabled"], false);
    let (_, ai) = app
        .get(&format!("/api/v1/projects/{id}/ai"), Some(&token))
        .await;
    assert_eq!(ai["available"], false);
    app.call(
        Method::PATCH,
        "/api/v1/me/ai-key",
        Some(&token),
        Some(json!({"enabled": true})),
    )
    .await;

    // Revoked at OpenRouter: the call says it is the member's key, and the
    // account page shows why until a test passes again.
    fake.accepted.lock().unwrap().clear();
    let (status, body) = rephrase(&app, &token, &id).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["error"]["limit"], "own_key_refused");
    let mut refused = Value::Null;
    for _ in 0..50 {
        refused = app.get("/api/v1/me/ai-key", Some(&token)).await.1;
        if refused["key"]["last_error"].is_string() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(
        refused["key"]["last_error"]
            .as_str()
            .unwrap()
            .contains("refused your key")
    );
    fake.accepted.lock().unwrap().insert(GOOD.to_owned());
    let (status, mine) = app
        .post("/api/v1/me/ai-key/test", Some(&token), json!({}))
        .await;
    assert_eq!(status, StatusCode::OK, "{mine}");
    assert!(mine["key"].get("last_error").is_none());

    // Deleted, AI goes back to what the server offers.
    let (status, _) = app.delete("/api/v1/me/ai-key", Some(&token)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, ai) = app
        .get(&format!("/api/v1/projects/{id}/ai"), Some(&token))
        .await;
    assert_eq!(ai["available"], false);
    let (status, _) = app
        .post("/api/v1/me/ai-key/test", Some(&token), json!({}))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn tokens_cannot_read_or_replace_the_key(pool: PgPool) {
    let (url, _fake) = fake_openrouter().await;
    let app = TestApp::with_config(pool, config(&url));
    let session = app.login("cy");
    let (status, created) = app
        .post(
            "/api/v1/me/tokens",
            Some(&session),
            json!({"name": "cli", "scope": "read"}),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    let pat = created["token"].as_str().unwrap();
    let (status, _) = app.get("/api/v1/me/ai-key", Some(pat)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = app
        .call(
            Method::PUT,
            "/api/v1/me/ai-key",
            Some(pat),
            Some(json!({"key": GOOD})),
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}
