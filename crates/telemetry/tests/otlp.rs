#![allow(clippy::unwrap_used)]
//! Spans reach an OTLP/HTTP collector.

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::routing::post;
use texink_config::{LogFormat, TelemetryConfig};

#[tokio::test(flavor = "multi_thread")]
async fn spans_are_exported_over_otlp_http() {
    let received: Arc<Mutex<Vec<Vec<u8>>>> = Arc::default();
    let app = Router::new()
        .route(
            "/v1/traces",
            post(
                |State(r): State<Arc<Mutex<Vec<Vec<u8>>>>>, body: Bytes| async move {
                    r.lock().unwrap().push(body.to_vec());
                    ""
                },
            ),
        )
        .with_state(received.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let config = TelemetryConfig {
        log_filter: "info".into(),
        log_format: LogFormat::Pretty,
        otlp_endpoint: Some(format!("http://{addr}")),
    };
    let telemetry = texink_telemetry::init_logging(&config, "texink-test").unwrap();
    {
        let span = tracing::info_span!("compile_job", project = "p1");
        let _entered = span.enter();
        tracing::info!("inside");
    }
    telemetry.shutdown();
    let bodies = received.lock().unwrap();
    assert!(!bodies.is_empty(), "no export request arrived");
    let all: Vec<u8> = bodies.concat();
    let text = String::from_utf8_lossy(&all);
    assert!(text.contains("compile_job"), "span name missing");
    assert!(text.contains("texink-test"), "service name missing");
}
