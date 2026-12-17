//! TexInk configuration: one `texink.toml` file plus `TEXINK_*` environment
//! variables. Nested keys use a double underscore in the environment, so
//! `TEXINK_DATABASE__URL` sets `database.url`. Every key is documented in
//! `docs/config.md`.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use figment::Figment;
use figment::providers::{Env, Format, Serialized, Toml};
use serde::{Deserialize, Serialize};

/// Whether the process runs for development or production.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Development,
    Production,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub mode: Mode,
    pub server: ServerConfig,
    pub database: DatabaseConfig,
    pub storage: StorageConfig,
    pub auth: AuthConfig,
    pub compile: CompileConfig,
    pub ai: AiConfig,
    pub billing: BillingConfig,
    pub github: GitHubConfig,
    pub zotero: ZoteroConfig,
    pub print: PrintConfig,
    pub mail: MailConfig,
    pub support: SupportConfig,
    pub crm: CrmConfig,
    pub security: SecurityConfig,
    pub backup: BackupConfig,
    pub telemetry: TelemetryConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ServerConfig {
    /// Address the HTTP server listens on.
    pub bind: SocketAddr,
    /// Public origin of the installation, such as `https://tex.ink`.
    pub public_url: String,
    /// URL other servers use to reach this one directly, such as
    /// `http://10.0.0.5:8080`. Collaboration sockets are relayed here when
    /// this server owns a live document. Empty means `http://<bind>`.
    pub internal_url: Option<String>,
    /// Directory holding the built web app, served at `/`. Empty disables it.
    pub web_dir: Option<PathBuf>,
    /// Directory holding the built admin console, served at `/admin`.
    /// Empty disables it.
    pub admin_dir: Option<PathBuf>,
    /// Seconds a request may take before it is cancelled.
    pub request_timeout_secs: u64,
    /// Seconds to wait for open work to finish on shutdown.
    pub shutdown_grace_secs: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DatabaseConfig {
    pub url: String,
    pub max_connections: u32,
    pub acquire_timeout_secs: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum StorageBackend {
    Local,
    S3,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StorageConfig {
    pub backend: StorageBackend,
    /// Root directory for the local backend.
    pub local_path: PathBuf,
    pub s3: S3Config,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct S3Config {
    pub bucket: String,
    pub region: String,
    /// Custom endpoint for S3-compatible services (MinIO, R2, SeaweedFS).
    pub endpoint: Option<String>,
    pub access_key_id: String,
    pub secret_access_key: String,
    /// Use path-style URLs, needed by most self-hosted S3 services.
    pub force_path_style: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AuthConfig {
    /// Zitadel issuer URL, such as `https://auth.tex.ink`.
    pub issuer: String,
    /// Accepted `aud` values of access tokens (the Zitadel project id).
    pub audiences: Vec<String>,
    /// OIDC client id of the web app (a public PKCE client).
    pub web_client_id: String,
    /// Seconds the signing keys are cached before refresh.
    pub jwks_cache_secs: u64,
    /// Personal access token of a Zitadel service user allowed to create
    /// organizations. When set, every new team gets its own organization.
    pub management_token: String,
    /// Zitadel API address for management calls; empty means `issuer`.
    pub management_url: String,
    /// DNS-over-HTTPS resolver (JSON API) that checks the TXT records
    /// teams add to verify their email domains.
    pub dns_resolver_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct CompileConfig {
    /// Shared key that compile workers present when they dial in.
    pub worker_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AiConfig {
    pub openrouter_api_key: String,
    pub openrouter_base_url: String,
    /// Model for short operations.
    pub small_model: String,
    /// Model for the editing agent.
    pub large_model: String,
    /// Model for generated images.
    pub image_model: String,
    /// Models members may choose instead of the defaults above. With their
    /// own OpenRouter key they may also name any other model.
    pub models: Vec<ModelChoice>,
}

/// One model offered in the account's AI settings.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ModelChoice {
    /// OpenRouter model id, such as `anthropic/claude-sonnet-5.5`.
    pub id: String,
    pub label: String,
    /// Who makes it, for the logo: the part of the id before the slash.
    pub provider: String,
    pub kind: ModelKind,
    /// One short line shown under the name.
    #[serde(default)]
    pub note: String,
    /// Relative price, 1 (cheapest) to 4.
    #[serde(default = "default_cost")]
    pub cost: u8,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ModelKind {
    /// Writes text: the assistant, quick edits and figure code.
    Text,
    /// Draws images.
    Image,
}

fn default_cost() -> u8 {
    2
}

fn choice(id: &str, label: &str, kind: ModelKind, note: &str, cost: u8) -> ModelChoice {
    ModelChoice {
        id: id.into(),
        label: label.into(),
        provider: id.split('/').next().unwrap_or_default().into(),
        kind,
        note: note.into(),
        cost,
    }
}

/// The models offered when the configuration lists none (OpenRouter ids
/// checked against its model list in December 2026).
pub fn default_models() -> Vec<ModelChoice> {
    use ModelKind::{Image, Text};
    vec![
        choice(
            "anthropic/claude-opus-5.5",
            "Claude Opus 5.5",
            Text,
            "Best for long LaTeX edits and the agent",
            3,
        ),
        choice(
            "anthropic/claude-sonnet-5.5",
            "Claude Sonnet 5.5",
            Text,
            "Strong and quicker",
            2,
        ),
        choice(
            "anthropic/claude-haiku-5.5",
            "Claude Haiku 5.5",
            Text,
            "Fast and cheap, good for quick edits",
            1,
        ),
        choice(
            "anthropic/claude-fable-5.2",
            "Claude Fable 5.2",
            Text,
            "Most capable Claude",
            4,
        ),
        choice(
            "openai/gpt-6.3-astra",
            "GPT-6.3 Astra",
            Text,
            "OpenAI's latest",
            4,
        ),
        choice(
            "google/gemini-4-hydrogen",
            "Gemini 4 Hydrogen",
            Text,
            "Google, balanced",
            2,
        ),
        choice(
            "google/gemini-4-carbon",
            "Gemini 4 Carbon",
            Text,
            "Google, strongest",
            3,
        ),
        choice("x-ai/grok-4.7", "Grok 4.7", Text, "xAI", 2),
        choice(
            "mistralai/mistral-large-4-0",
            "Mistral Large 4",
            Text,
            "Mistral, made in Europe",
            1,
        ),
        choice(
            "deepseek/deepseek-v4.1-flash",
            "DeepSeek V4.1 Flash",
            Text,
            "Very cheap",
            1,
        ),
        choice("qwen/qwen4-max", "Qwen4 Max", Text, "Alibaba", 2),
        choice(
            "moonshotai/kimi-k3.1-pro",
            "Kimi K3.1 Pro",
            Text,
            "Moonshot AI",
            2,
        ),
        choice("z-ai/glm-5.4", "GLM 5.4", Text, "Z.ai", 2),
        choice(
            "google/gemini-3.1-flash-image",
            "Nano Banana 2",
            Image,
            "Google, fast and cheap",
            1,
        ),
        choice(
            "google/gemini-3-pro-image",
            "Nano Banana Pro",
            Image,
            "Google, best detail and text in images",
            3,
        ),
        choice(
            "google/gemini-nano-banana-3",
            "Nano Banana 3",
            Image,
            "Google's newest",
            2,
        ),
        choice(
            "openai/gpt-5.4-image-2",
            "GPT-5.4 Image 2",
            Image,
            "OpenAI",
            4,
        ),
        choice(
            "google/gemini-2.5-flash-image",
            "Nano Banana",
            Image,
            "Google, the original",
            1,
        ),
    ]
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BillingConfig {
    pub stripe_secret_key: String,
    pub stripe_webhook_secret: String,
    /// Stripe API base. Change only for tests.
    pub stripe_api_url: String,
    /// Stripe price ids by `<plan>_<monthly|annual>` (e.g. `pro_monthly`).
    /// Plans without one are charged an inline price from the plan table;
    /// switching plans in the Customer Portal needs real prices.
    pub prices: std::collections::BTreeMap<String, String>,
    /// Currency of inline prices.
    pub currency: String,
    /// Days a subscription keeps its rights after a failed payment.
    pub grace_days: u32,
    /// Most lifetime licences sold (0 closes the lifetime offer).
    pub lifetime_cap: u32,
    /// Days during which a lifetime licence can be refunded in full.
    pub lifetime_refund_days: u32,
}

impl Default for BillingConfig {
    fn default() -> Self {
        Self {
            stripe_secret_key: String::new(),
            stripe_webhook_secret: String::new(),
            stripe_api_url: "https://api.stripe.com".into(),
            prices: std::collections::BTreeMap::new(),
            currency: "usd".into(),
            grace_days: 7,
            lifetime_cap: 600,
            lifetime_refund_days: 60,
        }
    }
}

impl BillingConfig {
    pub fn enabled(&self) -> bool {
        !self.stripe_secret_key.trim().is_empty()
    }
}

/// Printed copies through Lulu's Print API. Empty `client_key` turns
/// printing off.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PrintConfig {
    pub client_key: String,
    pub client_secret: String,
    /// `https://api.lulu.com`, or `https://api.sandbox.lulu.com` to test.
    pub api_url: String,
    /// Percent added to Lulu's price (printing, shipping and tax).
    pub markup_percent: u32,
    /// Currency of Lulu's prices for this account, and of the charge.
    pub currency: String,
}

impl PrintConfig {
    pub fn enabled(&self) -> bool {
        !self.client_key.trim().is_empty()
    }
}

impl Default for PrintConfig {
    fn default() -> Self {
        Self {
            client_key: String::new(),
            client_secret: String::new(),
            api_url: "https://api.lulu.com".into(),
            markup_percent: 20,
            currency: "usd".into(),
        }
    }
}

/// The TexInk GitHub App. Empty `client_id` turns GitHub sync off.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GitHubConfig {
    /// The App's URL name, as in `github.com/apps/<slug>`.
    pub app_slug: String,
    /// OAuth client id of the App (starts with `Iv`).
    pub client_id: String,
    pub client_secret: String,
    /// Secret that signs the App's webhooks.
    pub webhook_secret: String,
    /// REST API base. Change only for GitHub Enterprise or tests.
    pub api_url: String,
    /// Web base for sign-in and App pages.
    pub web_url: String,
}

impl GitHubConfig {
    pub fn enabled(&self) -> bool {
        !self.client_id.trim().is_empty()
    }
}

impl Default for GitHubConfig {
    fn default() -> Self {
        Self {
            app_slug: String::new(),
            client_id: String::new(),
            client_secret: String::new(),
            webhook_secret: String::new(),
            api_url: "https://api.github.com".into(),
            web_url: "https://github.com".into(),
        }
    }
}

/// The TexInk application registered on zotero.org (OAuth 1.0a). Empty
/// `client_key` turns Zotero off.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ZoteroConfig {
    pub client_key: String,
    pub client_secret: String,
    /// Web API base. Change only for tests.
    pub api_url: String,
    /// OAuth base. Change only for tests.
    pub web_url: String,
    /// Seconds between scheduled refreshes of a linked project.
    pub refresh_secs: u64,
}

impl ZoteroConfig {
    pub fn enabled(&self) -> bool {
        !self.client_key.trim().is_empty()
    }
}

impl Default for ZoteroConfig {
    fn default() -> Self {
        Self {
            client_key: String::new(),
            client_secret: String::new(),
            api_url: "https://api.zotero.org".into(),
            web_url: "https://www.zotero.org".into(),
            refresh_secs: 3600,
        }
    }
}

/// Customer support: the address customers write to, and the inbound
/// email webhook (Resend) that turns their emails into conversations.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SupportConfig {
    /// Where customers write, such as `support@example.org`. Replies from
    /// the console are sent with this Reply-To. Empty: the mail sender.
    pub address: String,
    /// Signing secret (`whsec_...`) of the Resend webhook for received
    /// emails. Empty turns inbound email off.
    pub inbound_secret: String,
    /// Resend API key, to read the body of a received email.
    pub resend_api_key: String,
    /// Resend API base. Change only for tests.
    pub resend_api_url: String,
    /// Told by email of each new conversation. Empty: nobody.
    pub notify_email: String,
}

impl Default for SupportConfig {
    fn default() -> Self {
        Self {
            address: String::new(),
            inbound_secret: String::new(),
            resend_api_key: String::new(),
            resend_api_url: "https://api.resend.com".into(),
            notify_email: String::new(),
        }
    }
}

/// Customer relations: what to offer people about to cancel.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CrmConfig {
    /// Stripe coupon offered to people who cancel because of the price.
    /// Empty: no discount offer.
    pub retention_coupon: String,
    /// How the discount reads in the app, such as "30% off your next 3
    /// months".
    pub retention_offer: String,
    /// Months a subscription can be paused instead of canceled; 0 turns
    /// the pause offer off.
    pub pause_months: u32,
    /// Send the automatic lifecycle emails (welcome, trial ending, …).
    pub lifecycle_emails: bool,
}

impl Default for CrmConfig {
    fn default() -> Self {
        Self {
            retention_coupon: String::new(),
            retention_offer: String::new(),
            pause_months: 2,
            lifecycle_emails: true,
        }
    }
}

/// How TexInk sends email (invitations, notices).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum MailTransport {
    /// An SMTP server (`mail.smtp_url`).
    Smtp,
    /// Writes each message as an `.eml` file in `mail.file_dir`
    /// (development and tests).
    #[default]
    File,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MailConfig {
    pub transport: MailTransport,
    /// `smtps://user:password@host:465` or
    /// `smtp://user:password@host:587?tls=required`.
    pub smtp_url: String,
    /// Sender, such as `TexInk <no-reply@example.org>`.
    pub from: String,
    pub file_dir: PathBuf,
    /// Seconds before an SMTP attempt gives up.
    pub timeout_secs: u64,
    /// Seconds a notification waits before it goes out in an email digest,
    /// so several mentions become one email and ones read in the app none.
    pub digest_delay_secs: u64,
}

impl Default for MailConfig {
    fn default() -> Self {
        Self {
            transport: MailTransport::File,
            smtp_url: String::new(),
            from: "TexInk <no-reply@localhost>".into(),
            file_dir: PathBuf::from(".data/mail"),
            timeout_secs: 10,
            digest_delay_secs: 600,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
pub struct SecurityConfig {
    /// Base64 key (32 bytes) that encrypts integration tokens at rest.
    pub encryption_key: String,
}

/// Database backups made by `texink-cli backup`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BackupConfig {
    /// Where backups go. Use a different bucket (ideally another account or
    /// region) than `storage`, so one mistake cannot remove both.
    pub storage: StorageConfig,
    /// Base64 key (32 bytes) that encrypts backups. Keep a copy outside the
    /// installation: without it, backups cannot be restored.
    pub key: String,
    /// Backups older than this are removed after each new backup.
    pub keep_days: u32,
    /// The `pg_dump` and `pg_restore` programs (version at least the server's).
    pub pg_dump: PathBuf,
    pub pg_restore: PathBuf,
}

impl Default for BackupConfig {
    fn default() -> Self {
        Self {
            storage: StorageConfig {
                local_path: PathBuf::from(".data/backups"),
                ..StorageConfig::default()
            },
            key: String::new(),
            keep_days: 30,
            pg_dump: PathBuf::from("pg_dump"),
            pg_restore: PathBuf::from("pg_restore"),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum LogFormat {
    #[default]
    Pretty,
    Json,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TelemetryConfig {
    /// `tracing` filter directive, such as `info,texink=debug`.
    pub log_filter: String,
    pub log_format: LogFormat,
    /// OTLP endpoint for traces. Empty disables trace export.
    pub otlp_endpoint: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            mode: Mode::Development,
            server: ServerConfig::default(),
            database: DatabaseConfig::default(),
            storage: StorageConfig::default(),
            auth: AuthConfig::default(),
            compile: CompileConfig::default(),
            ai: AiConfig::default(),
            billing: BillingConfig::default(),
            github: GitHubConfig::default(),
            zotero: ZoteroConfig::default(),
            print: PrintConfig::default(),
            mail: MailConfig::default(),
            support: SupportConfig::default(),
            crm: CrmConfig::default(),
            security: SecurityConfig::default(),
            backup: BackupConfig::default(),
            telemetry: TelemetryConfig::default(),
        }
    }
}

impl ServerConfig {
    /// The URL other servers use to reach this one.
    pub fn internal_url(&self) -> String {
        match &self.internal_url {
            Some(url) if !url.trim().is_empty() => url.trim().trim_end_matches('/').to_owned(),
            _ => format!("http://{}", self.bind),
        }
    }
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            bind: SocketAddr::from(([127, 0, 0, 1], 8080)),
            public_url: "http://localhost:8080".into(),
            internal_url: None,
            web_dir: None,
            admin_dir: None,
            request_timeout_secs: 30,
            shutdown_grace_secs: 20,
        }
    }
}

impl Default for DatabaseConfig {
    fn default() -> Self {
        Self {
            url: "postgres://texink:texink@localhost:5432/texink".into(),
            max_connections: 20,
            acquire_timeout_secs: 5,
        }
    }
}

impl Default for StorageConfig {
    fn default() -> Self {
        Self {
            backend: StorageBackend::Local,
            local_path: PathBuf::from(".data/blobs"),
            s3: S3Config::default(),
        }
    }
}

impl Default for AuthConfig {
    fn default() -> Self {
        Self {
            issuer: "http://localhost:8081".into(),
            audiences: Vec::new(),
            web_client_id: String::new(),
            jwks_cache_secs: 600,
            management_token: String::new(),
            management_url: String::new(),
            dns_resolver_url: "https://cloudflare-dns.com/dns-query".into(),
        }
    }
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            openrouter_api_key: String::new(),
            openrouter_base_url: "https://openrouter.ai/api/v1".into(),
            small_model: "anthropic/claude-haiku-5.5".into(),
            large_model: "anthropic/claude-opus-5.5".into(),
            image_model: "google/gemini-3.1-flash-image".into(),
            models: default_models(),
        }
    }
}

impl Default for TelemetryConfig {
    fn default() -> Self {
        Self {
            log_filter: "info".into(),
            log_format: LogFormat::Pretty,
            otlp_endpoint: None,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("invalid configuration: {0}")]
    Parse(#[from] Box<figment::Error>),
    #[error("production mode requires these settings: {}", .0.join(", "))]
    MissingSecrets(Vec<&'static str>),
    #[error("invalid setting {key}: {reason}")]
    Invalid { key: &'static str, reason: String },
}

/// `TEXINK_*` variables read by the command line, not configuration keys.
const CLI_VARIABLES: &[&str] = &["config", "migrate"];

impl Config {
    /// Loads defaults, then the TOML file if it exists, then `TEXINK_*`
    /// environment variables, and validates the result.
    pub fn load(path: Option<&Path>) -> Result<Self, ConfigError> {
        let path = path
            .map(Path::to_path_buf)
            .unwrap_or_else(|| "texink.toml".into());
        Self::from_figment(
            Figment::from(Serialized::defaults(Config::default()))
                .merge(Toml::file(path))
                .merge(Env::prefixed("TEXINK_").ignore(CLI_VARIABLES).split("__")),
        )
    }

    fn from_figment(figment: Figment) -> Result<Self, ConfigError> {
        let config: Config = figment.extract().map_err(Box::new)?;
        config.validate()?;
        Ok(config)
    }

    /// Checks invariants, and in production mode refuses missing secrets.
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.database.max_connections == 0 {
            return Err(ConfigError::Invalid {
                key: "database.max_connections",
                reason: "must be at least 1".into(),
            });
        }
        if self.storage.backend == StorageBackend::S3 && self.storage.s3.bucket.is_empty() {
            return Err(ConfigError::Invalid {
                key: "storage.s3.bucket",
                reason: "required when storage.backend is s3".into(),
            });
        }
        if self.mode == Mode::Production {
            let mut missing = Vec::new();
            let checks: [(&'static str, &str); 7] = [
                ("auth.issuer", &self.auth.issuer),
                ("compile.worker_key", &self.compile.worker_key),
                ("ai.openrouter_api_key", &self.ai.openrouter_api_key),
                ("billing.stripe_secret_key", &self.billing.stripe_secret_key),
                (
                    "billing.stripe_webhook_secret",
                    &self.billing.stripe_webhook_secret,
                ),
                ("security.encryption_key", &self.security.encryption_key),
                ("database.url", &self.database.url),
            ];
            if self.mail.transport != MailTransport::Smtp {
                missing.push("mail.transport = \"smtp\"");
            } else if self.mail.smtp_url.trim().is_empty() {
                missing.push("mail.smtp_url");
            }
            for (key, value) in checks {
                if value.trim().is_empty() {
                    missing.push(key);
                }
            }
            if self.auth.audiences.is_empty() {
                missing.push("auth.audiences");
            }
            if self.auth.web_client_id.trim().is_empty() {
                missing.push("auth.web_client_id");
            }
            if self.storage.backend == StorageBackend::S3
                && (self.storage.s3.access_key_id.is_empty()
                    || self.storage.s3.secret_access_key.is_empty())
            {
                missing.push("storage.s3 credentials");
            }
            if self.github.enabled() {
                for (key, value) in [
                    ("github.app_slug", &self.github.app_slug),
                    ("github.client_secret", &self.github.client_secret),
                    ("github.webhook_secret", &self.github.webhook_secret),
                ] {
                    if value.trim().is_empty() {
                        missing.push(key);
                    }
                }
            }
            if self.print.enabled() && self.print.client_secret.trim().is_empty() {
                missing.push("print.client_secret");
            }
            if self.zotero.enabled() && self.zotero.client_secret.trim().is_empty() {
                missing.push("zotero.client_secret");
            }
            if !missing.is_empty() {
                return Err(ConfigError::MissingSecrets(missing));
            }
            if self.compile.worker_key.len() < 32 {
                return Err(ConfigError::Invalid {
                    key: "compile.worker_key",
                    reason: "must be at least 32 characters in production".into(),
                });
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::result_large_err)]
mod tests {
    use super::*;
    use figment::Jail;

    #[test]
    fn defaults_are_valid_in_development() {
        Config::default().validate().unwrap();
    }

    #[test]
    fn env_overrides_file() {
        Jail::expect_with(|jail| {
            jail.create_file(
                "texink.toml",
                "[database]\nurl = \"postgres://file\"\nmax_connections = 5\n",
            )?;
            jail.set_env("TEXINK_DATABASE__URL", "postgres://env");
            jail.set_env("TEXINK_CONFIG", "texink.toml");
            jail.set_env("TEXINK_MIGRATE", "true");
            let config = Config::load(None).map_err(|e| e.to_string())?;
            assert_eq!(config.database.url, "postgres://env");
            assert_eq!(config.database.max_connections, 5);
            Ok(())
        });
    }

    #[test]
    fn production_refuses_missing_secrets() {
        let config = Config {
            mode: Mode::Production,
            ..Config::default()
        };
        match config.validate() {
            Err(ConfigError::MissingSecrets(keys)) => {
                assert!(keys.contains(&"compile.worker_key"));
                assert!(keys.contains(&"billing.stripe_secret_key"));
                assert!(keys.contains(&"auth.audiences"));
                assert!(keys.contains(&"auth.web_client_id"));
                assert!(keys.contains(&"mail.transport = \"smtp\""));
            }
            other => panic!("expected missing secrets, got {other:?}"),
        }
    }

    #[test]
    fn unknown_keys_are_rejected() {
        Jail::expect_with(|jail| {
            jail.create_file("texink.toml", "[server]\nbindd = \"0.0.0.0:1\"\n")?;
            assert!(Config::load(None).is_err());
            Ok(())
        });
    }
}
