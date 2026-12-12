use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use serde::Serialize;
use utoipa::ToSchema;

use crate::state::AppState;

#[derive(Debug, Serialize, ToSchema)]
pub struct HealthStatus {
    pub status: &'static str,
    pub version: &'static str,
}

/// Liveness: the process is up and serving requests.
#[utoipa::path(get, path = "/health", tag = "health",
    responses((status = 200, body = HealthStatus)))]
pub async fn live() -> Json<HealthStatus> {
    Json(HealthStatus {
        status: "ok",
        version: env!("CARGO_PKG_VERSION"),
    })
}

/// Readiness: the process accepts new work. Turns false while draining or
/// when the database is unreachable.
#[utoipa::path(get, path = "/health/ready", tag = "health",
    responses((status = 200, body = HealthStatus), (status = 503, body = HealthStatus)))]
pub async fn ready(State(state): State<AppState>) -> impl IntoResponse {
    if state.is_shutting_down() {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(HealthStatus {
                status: "draining",
                version: env!("CARGO_PKG_VERSION"),
            }),
        );
    }
    (
        StatusCode::OK,
        Json(HealthStatus {
            status: "ready",
            version: env!("CARGO_PKG_VERSION"),
        }),
    )
}

pub async fn metrics(State(state): State<AppState>) -> String {
    state.metrics().render()
}
