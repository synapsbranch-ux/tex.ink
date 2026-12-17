#![allow(dead_code, clippy::unwrap_used)]
//! Shared helpers for server integration tests: the full router on a fresh
//! database, with a test token issuer.

pub mod collab_client;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use http_body_util::BodyExt;
use metrics_exporter_prometheus::PrometheusBuilder;
use serde_json::Value;
use sqlx::PgPool;
use texink_auth::Authenticator;
use texink_auth::testing::TestIssuer;
use texink_config::Config;
use texink_db::Db;
use texink_server::{AppState, Role, build_router};
use tower::ServiceExt;

/// Live-document tuning that keeps tests fast.
pub fn room_options() -> texink_collab::RoomOptions {
    texink_collab::RoomOptions {
        flush_interval: std::time::Duration::from_millis(20),
        compact_after: 4,
        idle_unload: std::time::Duration::from_millis(300),
        resync_interval: std::time::Duration::from_millis(500),
        outbox_capacity: 512,
        lease_ttl: std::time::Duration::from_millis(900),
    }
}

pub struct TestApp {
    pub router: Router,
    pub db: Db,
    pub issuer: TestIssuer,
    pub state: AppState,
}

impl TestApp {
    pub fn new(pool: PgPool) -> Self {
        Self::with_config(pool, Config::default())
    }

    pub fn with_config(pool: PgPool, mut config: Config) -> Self {
        let management = (
            std::mem::take(&mut config.auth.management_token),
            std::mem::take(&mut config.auth.management_url),
            std::mem::take(&mut config.auth.dns_resolver_url),
        );
        config.auth = TestIssuer::config();
        (
            config.auth.management_token,
            config.auth.management_url,
            config.auth.dns_resolver_url,
        ) = management;
        let issuer = TestIssuer::new("test-key");
        let db = Db::from_pool(pool);
        let auth = Authenticator::with_verifier(issuer.verifier(), db.clone());
        let handle = PrometheusBuilder::new().build_recorder().handle();
        let dir = std::env::temp_dir().join(format!("texink-test-{}", uuid::Uuid::now_v7()));
        // Signed storage URLs point at the server, as in production.
        let storage =
            texink_storage::Storage::local(&dir, &config.server.public_url, b"test-secret")
                .unwrap();
        let state = AppState::with_room_options(
            config,
            db.clone(),
            auth,
            storage,
            b"test-secret",
            Role::expand(&[Role::All]),
            handle,
            room_options(),
        );
        Self {
            router: build_router(state.clone()),
            db,
            issuer,
            state,
        }
    }

    /// A bearer token for a user identified by `subject`.
    pub fn login(&self, subject: &str) -> String {
        self.issuer.token_for(subject, &format!("User {subject}"))
    }

    pub async fn call(
        &self,
        method: Method,
        uri: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut request = Request::builder().method(method).uri(uri);
        if let Some(token) = token {
            request = request.header("authorization", format!("Bearer {token}"));
        }
        let request = match body {
            Some(json) => request
                .header("content-type", "application/json")
                .body(Body::from(json.to_string())),
            None => request.body(Body::empty()),
        }
        .unwrap();
        let response = self.router.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let value = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into()))
        };
        (status, value)
    }

    pub async fn get(&self, uri: &str, token: Option<&str>) -> (StatusCode, Value) {
        self.call(Method::GET, uri, token, None).await
    }

    pub async fn post(&self, uri: &str, token: Option<&str>, body: Value) -> (StatusCode, Value) {
        self.call(Method::POST, uri, token, Some(body)).await
    }

    pub async fn put(&self, uri: &str, token: Option<&str>, body: Value) -> (StatusCode, Value) {
        self.call(Method::PUT, uri, token, Some(body)).await
    }

    pub async fn patch(&self, uri: &str, token: Option<&str>, body: Value) -> (StatusCode, Value) {
        self.call(Method::PATCH, uri, token, Some(body)).await
    }

    pub async fn delete(&self, uri: &str, token: Option<&str>) -> (StatusCode, Value) {
        self.call(Method::DELETE, uri, token, None).await
    }
}
