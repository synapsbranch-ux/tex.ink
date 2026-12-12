#![allow(clippy::unwrap_used)]

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use metrics_exporter_prometheus::PrometheusBuilder;
use sqlx::PgPool;
use texink_auth::Authenticator;
use texink_config::Config;
use texink_db::Db;
use texink_server::{AppState, Role, build_router};
use tower::ServiceExt;

fn state(pool: PgPool, config: Config) -> AppState {
    let handle = PrometheusBuilder::new().build_recorder().handle();
    let db = Db::from_pool(pool);
    let auth = Authenticator::new(&config.auth, db.clone());
    let storage = texink_storage::Storage::local(
        &std::env::temp_dir().join("texink-http-test"),
        "http://localhost",
        b"k",
    )
    .unwrap();
    AppState::new(
        config,
        db,
        auth,
        storage,
        b"k",
        Role::expand(&[Role::All]),
        handle,
    )
}

async fn get(app: axum::Router, uri: &str) -> (StatusCode, axum::http::HeaderMap, String) {
    let response = app
        .oneshot(Request::get(uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, headers, String::from_utf8(body.to_vec()).unwrap())
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn health_and_readiness(pool: PgPool) {
    let state = state(pool, Config::default());
    let app = build_router(state.clone());
    let (status, headers, body) = get(app.clone(), "/health").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("\"ok\""));
    assert!(headers.contains_key("x-request-id"));
    assert_eq!(headers["x-content-type-options"], "nosniff");

    let (status, _, _) = get(app.clone(), "/health/ready").await;
    assert_eq!(status, StatusCode::OK);
    state.begin_shutdown();
    let (status, _, body) = get(app, "/health/ready").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(body.contains("draining"));
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn unknown_api_route_returns_stable_error(pool: PgPool) {
    let app = build_router(state(pool, Config::default()));
    let (status, _, body) = get(app, "/api/v1/nope").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let value: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(value["error"]["code"], "not_found");
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn openapi_document_is_served(pool: PgPool) {
    let app = build_router(state(pool, Config::default()));
    let (status, _, body) = get(app, "/api/v1/openapi.json").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("/health/ready"));
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn web_app_falls_back_to_index(pool: PgPool) {
    let dir = std::env::temp_dir().join(format!("texink-web-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("index.html"), "<html>app</html>").unwrap();
    let mut config = Config::default();
    config.server.web_dir = Some(dir.clone());
    let app = build_router(state(pool, config));
    let (status, _, body) = get(app, "/project/123").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "<html>app</html>");
    std::fs::remove_dir_all(dir).unwrap();
}

#[sqlx::test(migrator = "texink_db::MIGRATOR")]
async fn me_requires_a_credential(pool: PgPool) {
    let app = build_router(state(pool, Config::default()));
    let (status, _, body) = get(app, "/api/v1/me").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert!(body.contains("unauthenticated"));
}
