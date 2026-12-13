//! Wiring of the TexInk server: shared state, roles and the HTTP router.

mod csp;
pub mod events;
mod health;
mod http;
pub mod maintenance;
mod openapi;
mod roles;
mod state;

pub use http::{api_context, build_router};
pub use openapi::document_json as openapi_json;
pub use roles::Role;
pub use state::AppState;

/// Resolves when the process receives Ctrl-C or SIGTERM. Marks the state as
/// draining so readiness turns false and load balancers stop routing here.
pub async fn shutdown_signal(state: AppState) {
    let ctrl_c = async {
        if let Err(error) = tokio::signal::ctrl_c().await {
            tracing::error!(%error, "could not listen for ctrl-c");
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(error) => {
                tracing::error!(%error, "could not listen for SIGTERM");
                std::future::pending::<()>().await;
            }
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {},
        () = terminate => {},
    }
    state.begin_shutdown();
    // Live documents are saved and their sockets told to reconnect before
    // the HTTP server stops.
    state.hub().shutdown().await;
    // Compiles running on this server's workers go back to the queue.
    if state.runs(Role::Compile) {
        state.scheduler().shutdown().await;
    }
}

/// The key that signs local-storage URLs and encrypts tokens at rest:
/// `security.encryption_key` (base64, 32 bytes). In development an empty
/// key is replaced by a random one for the life of the process.
pub fn signing_secret(config: &texink_config::Config) -> anyhow::Result<Vec<u8>> {
    use base64::Engine;
    let encoded = config.security.encryption_key.trim();
    if encoded.is_empty() {
        anyhow::ensure!(
            config.mode == texink_config::Mode::Development,
            "security.encryption_key is required in production"
        );
        let mut key = vec![0u8; 32];
        getrandom::fill(&mut key).map_err(|e| anyhow::anyhow!("random key: {e}"))?;
        tracing::warn!("security.encryption_key is empty: using a random key for this process");
        return Ok(key);
    }
    let key = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|e| anyhow::anyhow!("security.encryption_key is not base64: {e}"))?;
    anyhow::ensure!(
        key.len() == 32,
        "security.encryption_key must decode to 32 bytes"
    );
    Ok(key)
}
