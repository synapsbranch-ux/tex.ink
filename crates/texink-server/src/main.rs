//! `texink-server`: the TexInk modular monolith. The `--role` flag selects
//! which modules this process runs.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::Context;
use axum::serve::ListenerExt;
use clap::Parser;
use texink_auth::Authenticator;
use texink_config::Config;
use texink_db::Db;
use texink_server::{AppState, Role, build_router};
use tokio::net::TcpListener;

#[derive(Debug, Parser)]
#[command(name = "texink-server", version, about = "TexInk server")]
struct Args {
    /// Path of the configuration file.
    #[arg(long, env = "TEXINK_CONFIG", default_value = "texink.toml")]
    config: PathBuf,
    /// Modules to run. Repeat the flag or separate with commas. `all` runs
    /// every module in this process.
    #[arg(
        long = "role",
        value_enum,
        value_delimiter = ',',
        default_value = "all"
    )]
    roles: Vec<Role>,
    /// Apply pending database migrations at startup.
    #[arg(long, env = "TEXINK_MIGRATE")]
    migrate: bool,
    /// Print the OpenAPI document and exit.
    #[arg(long)]
    print_openapi: bool,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    if args.print_openapi {
        println!("{}", texink_server::openapi_json());
        return Ok(());
    }
    let config = Config::load(Some(&args.config)).context("loading configuration")?;
    let telemetry = texink_telemetry::init_logging(&config.telemetry, "texink-server")?;
    let metrics = texink_telemetry::init_metrics()?;

    let db = Db::connect(&config.database)
        .await
        .context("connecting to PostgreSQL")?;
    if args.migrate {
        db.migrate().await.context("applying migrations")?;
    }
    let auth = Authenticator::new(&config.auth, db.clone());
    let secret = texink_server::signing_secret(&config)?;
    let storage =
        texink_storage::Storage::from_config(&config.storage, &config.server.public_url, &secret)
            .context("opening object storage")?;
    let roles = Role::expand(&args.roles);
    let grace = Duration::from_secs(config.server.shutdown_grace_secs);
    let bind = config.server.bind;
    let state = AppState::new(config, db, auth, storage, &secret, roles, metrics);
    if state.runs(Role::Jobs) {
        texink_server::maintenance::spawn(state.clone());
    }
    if state.runs(Role::Collab) {
        tokio::spawn(state.hub().clone().listen());
        tokio::spawn(texink_server::events::forward_compile_events(state.clone()));
    }
    if state.runs(Role::Compile) {
        tokio::spawn(state.scheduler().clone().run());
    }
    let app = build_router(state.clone());

    let listener = TcpListener::bind(bind)
        .await
        .with_context(|| format!("binding {bind}"))?;
    // Small collaboration frames go out at once instead of waiting for the
    // peer's delayed ACK (Nagle's algorithm adds about 40 ms per edit).
    let listener = listener.tap_io(|stream| {
        if let Err(error) = stream.set_nodelay(true) {
            tracing::debug!(%error, "could not set TCP_NODELAY");
        }
    });
    tracing::info!(%bind, roles = ?state.roles(), "texink-server listening");
    axum::serve(listener, app)
        .with_graceful_shutdown(texink_server::shutdown_signal(state.clone()))
        .await?;
    tracing::info!(grace_secs = grace.as_secs(), "draining");
    state.drain(grace).await;
    tracing::info!("stopped");
    telemetry.shutdown();
    Ok(())
}
