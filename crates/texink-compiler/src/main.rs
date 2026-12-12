//! `texink-compiler`: the compile worker binary.

use std::path::PathBuf;

use anyhow::Context;
use clap::Parser;
use texink_compiler::sandbox::{Limits, Preference, Sandbox};
use texink_compiler::worker::{Worker, WorkerConfig};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Parser)]
#[command(name = "texink-compiler", version, about = "TexInk compile worker")]
struct Args {
    /// Base URL of a TexInk server, such as `https://tex.ink`.
    #[arg(long, env = "TEXINK_COMPILER_SERVER_URL")]
    server_url: String,
    /// Worker key configured on the server (`compile.worker_keys`).
    #[arg(long, env = "TEXINK_COMPILER_KEY", hide_env_values = true)]
    key: String,
    /// Name shown in the admin console. Defaults to the host name.
    #[arg(long, env = "TEXINK_COMPILER_NAME")]
    name: Option<String>,
    /// Compiles run at the same time.
    #[arg(long, env = "TEXINK_COMPILER_SLOTS", default_value_t = 2)]
    slots: u32,
    /// Directory for per-project caches.
    #[arg(
        long,
        env = "TEXINK_COMPILER_CACHE_DIR",
        default_value = "/var/cache/texink"
    )]
    cache_dir: PathBuf,
    /// Sandbox tier.
    #[arg(
        long,
        env = "TEXINK_COMPILER_SANDBOX",
        value_enum,
        default_value = "auto"
    )]
    sandbox: Preference,
    /// Memory limit per compile, in MiB.
    #[arg(long, env = "TEXINK_COMPILER_MEMORY_MIB", default_value_t = 4096)]
    memory_mib: u64,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let telemetry = texink_telemetry::init_logging(
        &texink_config::TelemetryConfig::default(),
        "texink-compiler",
    )?;
    std::fs::create_dir_all(&args.cache_dir)
        .with_context(|| format!("creating {}", args.cache_dir.display()))?;
    let limits = Limits {
        memory_bytes: args.memory_mib << 20,
        ..Limits::default()
    };
    let sandbox = Sandbox::detect(args.sandbox, limits).await?;
    let name = args.name.unwrap_or_else(|| {
        std::fs::read_to_string("/etc/hostname")
            .map(|s| s.trim().to_owned())
            .unwrap_or_else(|_| "worker".into())
    });
    tracing::info!(tier = ?sandbox.tier(), slots = args.slots, %name, "texink-compiler starting");
    let http = reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(300))
        .build()?;
    let worker = Worker::new(WorkerConfig {
        server_url: args.server_url,
        key: args.key,
        name,
        slots: args.slots.max(1),
        cache_dir: args.cache_dir,
        sandbox,
        http,
    });
    let shutdown = CancellationToken::new();
    let signal = shutdown.clone();
    tokio::spawn(async move {
        wait_for_signal().await;
        signal.cancel();
    });
    worker.run(shutdown).await;
    tracing::info!("stopped");
    telemetry.shutdown();
    Ok(())
}

async fn wait_for_signal() {
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(_) => std::future::pending().await,
        }
    };
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        () = terminate => {}
    }
}
