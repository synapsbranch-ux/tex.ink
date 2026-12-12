//! Logging, tracing and metrics setup shared by every TexInk binary.

use metrics_exporter_prometheus::{PrometheusBuilder, PrometheusHandle};
use texink_config::{LogFormat, TelemetryConfig};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

#[derive(Debug, thiserror::Error)]
pub enum TelemetryError {
    #[error("invalid log filter: {0}")]
    Filter(String),
    #[error("could not install the subscriber: {0}")]
    Subscriber(String),
    #[error("could not install the metrics recorder: {0}")]
    Metrics(String),
}

/// Installs the global `tracing` subscriber. `RUST_LOG`, when set, wins
/// over the configured filter.
pub fn init_logging(config: &TelemetryConfig) -> Result<(), TelemetryError> {
    let filter = match std::env::var("RUST_LOG") {
        Ok(value) if !value.is_empty() => EnvFilter::try_new(value),
        _ => EnvFilter::try_new(&config.log_filter),
    }
    .map_err(|e| TelemetryError::Filter(e.to_string()))?;

    let registry = tracing_subscriber::registry().with(filter);
    let result = match config.log_format {
        LogFormat::Json => registry
            .with(
                tracing_subscriber::fmt::layer()
                    .json()
                    .flatten_event(true)
                    .with_current_span(true),
            )
            .try_init(),
        LogFormat::Pretty => registry.with(tracing_subscriber::fmt::layer()).try_init(),
    };
    result.map_err(|e| TelemetryError::Subscriber(e.to_string()))
}

/// Installs the global Prometheus recorder and returns the handle that
/// renders the `/metrics` page.
pub fn init_metrics() -> Result<PrometheusHandle, TelemetryError> {
    let handle = PrometheusBuilder::new()
        .set_buckets(&[
            0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0, 60.0, 120.0,
            300.0, 600.0,
        ])
        .map_err(|e| TelemetryError::Metrics(e.to_string()))?
        .install_recorder()
        .map_err(|e| TelemetryError::Metrics(e.to_string()))?;
    describe_metrics();
    Ok(handle)
}

/// Names of the metrics the platform records.
pub mod names {
    pub const HTTP_REQUESTS: &str = "texink_http_requests_total";
    pub const HTTP_DURATION: &str = "texink_http_request_duration_seconds";
    pub const OPEN_SOCKETS: &str = "texink_collab_sockets";
    pub const OPEN_DOCUMENTS: &str = "texink_collab_documents";
    pub const QUEUE_WAIT: &str = "texink_compile_queue_wait_seconds";
    pub const COMPILE_DURATION: &str = "texink_compile_duration_seconds";
}

fn describe_metrics() {
    use metrics::{describe_counter, describe_gauge, describe_histogram};
    describe_counter!(
        names::HTTP_REQUESTS,
        "HTTP requests by method, route and status"
    );
    describe_histogram!(names::HTTP_DURATION, "HTTP request duration");
    describe_gauge!(names::OPEN_SOCKETS, "Open collaboration sockets");
    describe_gauge!(names::OPEN_DOCUMENTS, "Live documents held in memory");
    describe_histogram!(names::QUEUE_WAIT, "Time a compile waited in the queue");
    describe_histogram!(names::COMPILE_DURATION, "Compile run time on a worker");
}
