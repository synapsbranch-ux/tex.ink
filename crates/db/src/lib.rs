//! Database access. This is the only crate that holds SQL: every other
//! module reaches PostgreSQL through the repositories here.

pub mod admin;
pub mod ai;
pub mod billing;
pub mod chat;
pub mod collab;
pub mod comments;
pub mod compiles;
pub mod crm;
pub mod files;
pub mod finance;
pub mod github;
pub mod history;
pub mod institutions;
pub mod jobs;
pub mod lifetime;
pub mod notifications;
pub mod ops;
pub mod plans;
pub mod preferences;
pub mod print;
pub mod projects;
pub mod sharing;
pub mod support;
pub mod teams;
pub mod tex_packages;
pub mod tokens;
pub mod users;
pub mod zotero;

use std::time::Duration;

use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use texink_config::DatabaseConfig;
use texink_contracts::ApiError;

pub use sqlx::migrate::Migrator;

/// Migrations embedded in every binary.
pub static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("{0} not found")]
    NotFound(&'static str),
    #[error("an entry with this name already exists here")]
    NameTaken,
    #[error("conflict: {0}")]
    Conflict(&'static str),
    #[error(transparent)]
    Sqlx(#[from] sqlx::Error),
    #[error(transparent)]
    Migrate(#[from] sqlx::migrate::MigrateError),
}

impl From<DbError> for ApiError {
    fn from(error: DbError) -> Self {
        use texink_contracts::ErrorCode;
        match error {
            DbError::NotFound(what) => ApiError::not_found(what),
            DbError::Conflict(what) => ApiError::new(ErrorCode::Conflict, what),
            DbError::NameTaken => ApiError::new(
                ErrorCode::NameTaken,
                "an entry with this name already exists here",
            ),
            other => ApiError::internal(other),
        }
    }
}

pub type DbResult<T> = Result<T, DbError>;

/// The shared connection pool.
#[derive(Clone, Debug)]
pub struct Db {
    pool: PgPool,
}

impl Db {
    pub async fn connect(config: &DatabaseConfig) -> DbResult<Self> {
        let pool = PgPoolOptions::new()
            .max_connections(config.max_connections)
            .acquire_timeout(Duration::from_secs(config.acquire_timeout_secs))
            .connect(&config.url)
            .await?;
        Ok(Self { pool })
    }

    pub fn from_pool(pool: PgPool) -> Self {
        Self { pool }
    }

    pub fn pool(&self) -> &PgPool {
        &self.pool
    }

    pub async fn migrate(&self) -> DbResult<()> {
        MIGRATOR.run(&self.pool).await?;
        Ok(())
    }

    /// Versions of the migrations already applied. Empty before the first run.
    pub async fn applied_migrations(&self) -> DbResult<Vec<i64>> {
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM pg_tables WHERE tablename = '_sqlx_migrations')",
        )
        .fetch_one(&self.pool)
        .await?;
        if !exists {
            return Ok(Vec::new());
        }
        Ok(sqlx::query_scalar(
            "SELECT version FROM _sqlx_migrations WHERE success ORDER BY version",
        )
        .fetch_all(&self.pool)
        .await?)
    }

    /// Readiness probe: a round trip to the database.
    pub async fn ping(&self) -> DbResult<()> {
        sqlx::query("SELECT 1").execute(&self.pool).await?;
        Ok(())
    }

    pub fn admin(&self) -> admin::Admin<'_> {
        admin::Admin { pool: &self.pool }
    }

    pub fn chat(&self) -> chat::Chat<'_> {
        chat::Chat { pool: &self.pool }
    }

    pub fn notifications(&self) -> notifications::Notifications<'_> {
        notifications::Notifications { pool: &self.pool }
    }

    pub fn comments(&self) -> comments::Comments<'_> {
        comments::Comments { pool: &self.pool }
    }

    pub fn github(&self) -> github::GitHubRepo<'_> {
        github::GitHubRepo { pool: &self.pool }
    }

    pub fn print_orders(&self) -> print::PrintOrders<'_> {
        print::PrintOrders { pool: &self.pool }
    }

    pub fn zotero(&self) -> zotero::ZoteroRepo<'_> {
        zotero::ZoteroRepo { pool: &self.pool }
    }

    pub fn history(&self) -> history::History<'_> {
        history::History { pool: &self.pool }
    }

    pub fn ai(&self) -> ai::Ai<'_> {
        ai::Ai { pool: &self.pool }
    }

    pub fn users(&self) -> users::Users<'_> {
        users::Users { pool: &self.pool }
    }

    pub fn tex_packages(&self) -> tex_packages::TexPackages<'_> {
        tex_packages::TexPackages { pool: &self.pool }
    }

    pub fn preferences(&self) -> preferences::PreferencesRepo<'_> {
        preferences::PreferencesRepo { pool: &self.pool }
    }

    pub fn tokens(&self) -> tokens::Tokens<'_> {
        tokens::Tokens { pool: &self.pool }
    }

    pub fn billing(&self) -> billing::Billing<'_> {
        billing::Billing { pool: &self.pool }
    }

    pub fn finance(&self) -> finance::Finance<'_> {
        finance::Finance { pool: &self.pool }
    }

    pub fn ops(&self) -> ops::Ops<'_> {
        ops::Ops { pool: &self.pool }
    }

    pub fn crm(&self) -> crm::Crm<'_> {
        crm::Crm { pool: &self.pool }
    }

    pub fn support(&self) -> support::Support<'_> {
        support::Support { pool: &self.pool }
    }

    pub fn sharing(&self) -> sharing::Sharing<'_> {
        sharing::Sharing { pool: &self.pool }
    }

    pub fn projects(&self) -> projects::Projects<'_> {
        projects::Projects { pool: &self.pool }
    }

    pub fn institutions(&self) -> institutions::Institutions<'_> {
        institutions::Institutions { pool: &self.pool }
    }

    pub fn teams(&self) -> teams::Teams<'_> {
        teams::Teams { pool: &self.pool }
    }

    pub fn workspaces(&self) -> projects::Workspaces<'_> {
        projects::Workspaces { pool: &self.pool }
    }

    pub fn compiles(&self) -> compiles::Compiles<'_> {
        compiles::Compiles { pool: &self.pool }
    }

    pub fn collab(&self) -> collab::Collab<'_> {
        collab::Collab { pool: &self.pool }
    }

    pub fn jobs(&self) -> jobs::Jobs<'_> {
        jobs::Jobs { pool: &self.pool }
    }

    pub fn files(&self) -> files::Files<'_> {
        files::Files { pool: &self.pool }
    }

    pub fn lifetime(&self) -> lifetime::Lifetime<'_> {
        lifetime::Lifetime { pool: &self.pool }
    }

    pub fn plans(&self) -> plans::Plans<'_> {
        plans::Plans { pool: &self.pool }
    }
}
