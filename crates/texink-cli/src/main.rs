//! `texink-cli`: operator tasks. Migrations, seeding, the v1 import and
//! backups join here as their work items land.

use std::path::PathBuf;

use anyhow::Context;
use clap::{Parser, Subcommand};
use texink_config::Config;
use texink_db::Db;
use texink_db::users::IdentityClaims;

#[derive(Debug, Parser)]
#[command(name = "texink-cli", version, about = "TexInk operator tasks")]
struct Args {
    /// Path of the configuration file.
    #[arg(
        long,
        env = "TEXINK_CONFIG",
        default_value = "texink.toml",
        global = true
    )]
    config: PathBuf,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Apply pending database migrations.
    Migrate,
    /// List applied and pending migrations.
    MigrateStatus,
    /// Create development accounts. Refused in production mode.
    Seed,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let config = Config::load(Some(&args.config)).context("loading configuration")?;
    let telemetry = texink_telemetry::init_logging(&config.telemetry, "texink-cli")?;
    let db = Db::connect(&config.database)
        .await
        .context("connecting to PostgreSQL")?;

    match args.command {
        Command::Migrate => {
            db.migrate().await?;
            println!("migrations applied");
        }
        Command::MigrateStatus => {
            let applied: Vec<i64> = sqlx_applied(&db)
                .await
                .context("reading applied migrations")?;
            for migration in texink_db::MIGRATOR.iter() {
                let state = if applied.contains(&migration.version) {
                    "applied"
                } else {
                    "pending"
                };
                println!(
                    "{:>16}  {state:<8} {}",
                    migration.version, migration.description
                );
            }
        }
        Command::Seed => {
            if config.mode == texink_config::Mode::Production {
                anyhow::bail!("seed creates development accounts and is refused in production");
            }
            db.migrate().await?;
            for (subject, name) in [("dev-alice", "Alice Martin"), ("dev-bob", "Bob Durand")] {
                let user = db
                    .users()
                    .upsert_from_claims(&IdentityClaims {
                        subject: subject.into(),
                        email: format!("{subject}@texink.test"),
                        email_verified: true,
                        display_name: name.into(),
                        avatar_url: None,
                        issued_at: None,
                    })
                    .await?;
                println!("seeded {name} ({})", user.id);
            }
        }
    }
    telemetry.shutdown();
    Ok(())
}

async fn sqlx_applied(db: &Db) -> Result<Vec<i64>, texink_db::DbError> {
    db.applied_migrations().await
}
