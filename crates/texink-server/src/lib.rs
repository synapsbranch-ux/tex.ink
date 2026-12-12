//! Wiring of the TexInk server: shared state, roles and the HTTP router.

mod health;
mod http;
mod openapi;
mod roles;
mod state;

pub use http::build_router;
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
}
