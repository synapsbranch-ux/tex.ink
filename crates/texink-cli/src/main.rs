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
    /// The TeX Live package catalog used by package search and missing-package hints.
    #[command(subcommand)]
    Packages(PackagesCommand),
    /// Plans granted by hand (support, partners, tests).
    #[command(subcommand)]
    Plans(PlansCommand),
    /// Messages shown at the top of every open session (maintenance, incidents).
    #[command(subcommand)]
    Banners(BannersCommand),
}

#[derive(Debug, Subcommand)]
enum BannersCommand {
    /// Publishes a banner; open sessions show it at once.
    Publish {
        message: String,
        /// info, warning or critical.
        #[arg(long, default_value = "info")]
        level: String,
        /// A link for "Learn more", https:// or a path in the app.
        #[arg(long)]
        link: Option<String>,
        /// Hours until it ends; without it, it shows until cleared.
        #[arg(long)]
        hours: Option<i64>,
    },
    /// Lists the banners showing now.
    List,
    /// Ends every banner showing now.
    Clear,
}

#[derive(Debug, Subcommand)]
enum PlansCommand {
    /// Grants a plan to the personal workspace of the account with this
    /// email address.
    Grant {
        email: String,
        /// Plan code, such as `pro`.
        plan: String,
        #[arg(long, default_value = "support")]
        reason: String,
        /// Days until the grant ends; without it the grant does not end.
        #[arg(long)]
        days: Option<i64>,
    },
}

#[derive(Debug, Subcommand)]
enum PackagesCommand {
    /// Load the catalog from a `texlive.tlpdb` (plain or `.xz`), a file path or an
    /// https URL such as
    /// https://mirror.ctan.org/systems/texlive/tlnet/tlpkg/texlive.tlpdb.xz.
    /// Replaces the current catalog.
    Import {
        source: String,
        /// Refuse a database with fewer packages than this (guards against
        /// importing the wrong file). Tests lower it to load a small extract.
        #[arg(long, default_value_t = 1000)]
        min_packages: usize,
    },
    /// Show how many packages the catalog holds.
    Status,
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
        Command::Plans(PlansCommand::Grant {
            email,
            plan,
            reason,
            days,
        }) => {
            let users = db.users().by_email(&email).await?;
            let user = match users.as_slice() {
                [user] => user,
                [] => anyhow::bail!("no account uses {email}"),
                _ => anyhow::bail!("several accounts use {email}"),
            };
            anyhow::ensure!(
                db.plans().list_all().await?.iter().any(|p| p.plan == plan),
                "no plan named {plan}"
            );
            let workspace_id = db.users().personal_workspace(user.id).await?;
            let grant = db
                .billing()
                .grant(texink_db::billing::NewGrant {
                    workspace_id,
                    plan: &plan,
                    seats: 1,
                    reason: &reason,
                    granted_by: None,
                    ends_at: days
                        .map(|d| time::OffsetDateTime::now_utc() + time::Duration::days(d)),
                })
                .await?;
            println!("granted {plan} to {email} ({})", grant.id);
        }
        Command::Banners(BannersCommand::Publish {
            message,
            level,
            link,
            hours,
        }) => {
            let message = message.trim();
            anyhow::ensure!(
                !message.is_empty() && message.chars().count() <= 500,
                "a banner holds 1 to 500 characters"
            );
            if let Some(link) = &link {
                anyhow::ensure!(
                    link.starts_with("https://") || link.starts_with('/'),
                    "the link must start with https:// or /"
                );
            }
            let id = db
                .notifications()
                .publish_banner(
                    message,
                    &level,
                    link.as_deref(),
                    hours.map(|h| time::OffsetDateTime::now_utc() + time::Duration::hours(h)),
                    "texink-cli",
                )
                .await?;
            println!("banner {id} published");
        }
        Command::Banners(BannersCommand::List) => {
            for b in db.notifications().banners().await? {
                println!("{}  {:<8} {}", b.id, b.level, b.message);
            }
        }
        Command::Banners(BannersCommand::Clear) => {
            let n = db.notifications().clear_banners().await?;
            println!("{n} banner(s) ended");
        }
        Command::Packages(PackagesCommand::Import {
            source,
            min_packages,
        }) => {
            let bytes = read_source(&source).await?;
            let bytes = if bytes.starts_with(&[0xFD, b'7', b'z', b'X', b'Z', 0]) {
                let mut out = Vec::new();
                lzma_rs::xz_decompress(&mut bytes.as_slice(), &mut out)
                    .context("decompressing the .xz database")?;
                out
            } else {
                bytes
            };
            let packages = texink_texlive::parse_tlpdb(bytes.as_slice())?;
            anyhow::ensure!(
                packages.len() >= min_packages,
                "only {} packages found: is this a texlive.tlpdb?",
                packages.len()
            );
            let rows: Vec<_> = packages
                .iter()
                .map(|p| texink_db::tex_packages::NewTexPackage {
                    name: &p.name,
                    title: &p.title,
                    description: &p.description,
                    topics: &p.topics,
                    license: p.license.as_deref(),
                    version: p.version.as_deref(),
                    ctan: p.ctan.as_deref(),
                    provides: &p.provides,
                })
                .collect();
            let count = db.tex_packages().replace_all(&rows).await?;
            println!("imported {count} TeX Live packages");
        }
        Command::Packages(PackagesCommand::Status) => {
            println!(
                "{} TeX Live packages in the catalog",
                db.tex_packages().count().await?
            );
        }
    }
    telemetry.shutdown();
    Ok(())
}

/// Reads a local file or downloads an https URL.
async fn read_source(source: &str) -> anyhow::Result<Vec<u8>> {
    if source.starts_with("https://") {
        let response = reqwest::get(source).await?.error_for_status()?;
        return Ok(response.bytes().await?.to_vec());
    }
    std::fs::read(source).with_context(|| format!("reading {source}"))
}

async fn sqlx_applied(db: &Db) -> Result<Vec<i64>, texink_db::DbError> {
    db.applied_migrations().await
}
