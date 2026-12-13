//! AI for TexInk: who may use it and who pays, the OpenRouter client, quick
//! actions, and billing of every call against the workspace's credits.

pub mod agent;
pub mod figure;
pub mod models;
pub mod openrouter;
pub mod quick;

use std::time::Duration;

use serde::Serialize;
use texink_config::AiConfig;
use texink_contracts::{ApiError, ErrorCode};
use texink_db::Db;
use texink_db::ai::{CreditBalance, NewUsage, Payer};
use texink_integrations::crypto::TokenCipher;
use time::OffsetDateTime;
use tokio::sync::mpsc;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::openrouter::{ChatRequest, OpenRouter, OpenRouterError, StreamEvent};
use crate::quick::QuickRequest;

const QUICK_TIMEOUT: Duration = Duration::from_secs(120);
const FIGURE_TIMEOUT: Duration = Duration::from_secs(120);
const IMAGE_TIMEOUT: Duration = Duration::from_secs(180);
/// Operation name of generated images in the usage records.
pub const IMAGE_OPERATION: &str = "image";

/// Why AI cannot be used right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Unavailable {
    /// The server has no OpenRouter key.
    NotConfigured,
    /// The user turned AI off in their preferences.
    DisabledByUser,
    /// A team admin turned AI off for the team.
    DisabledByTeam,
    /// No credits left this month.
    NoCredits,
}

impl Unavailable {
    fn error(self) -> ApiError {
        match self {
            Self::NotConfigured => {
                ApiError::new(ErrorCode::Unavailable, "AI is not set up on this server")
            }
            Self::DisabledByUser => ApiError::limit(
                ErrorCode::Forbidden,
                "ai_disabled",
                "AI is turned off in your preferences",
            ),
            Self::DisabledByTeam => ApiError::limit(
                ErrorCode::Forbidden,
                "ai_disabled_by_team",
                "AI is turned off for this team",
            ),
            Self::NoCredits => ApiError::limit(
                ErrorCode::InsufficientCredits,
                "ai_credits",
                "no AI credits left this month",
            ),
        }
    }
}

/// What the editor needs to show the AI controls.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct AiStatus {
    /// AI can be used now.
    pub available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<Unavailable>,
    /// The credits are a team's shared pool.
    pub team_pool: bool,
    pub credits: CreditBalance,
    /// Calls are paid with the member's own OpenRouter key, not credits.
    pub own_key: bool,
}

/// A member's own key, as their account page shows it (never the key itself).
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct OwnKey {
    /// Only `openrouter` for now.
    pub provider: String,
    /// The key's last characters: `…3f9a`.
    pub hint: String,
    /// Used for the member's AI calls; off falls back to credits.
    pub enabled: bool,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub verified_at: Option<OffsetDateTime>,
    /// Why OpenRouter last refused it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub last_used_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
    /// What OpenRouter reported at the last check, when asked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit_usd: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub usage_usd: Option<f64>,
}

/// The account page's AI key section.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct OwnKeyStatus {
    /// Saving a key is possible on this server.
    pub supported: bool,
    /// The server provides AI through credits as well.
    pub server_ai: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<OwnKey>,
}

/// A caller cleared to use AI, and the workspace that pays.
#[derive(Debug, Clone)]
pub struct Access {
    pub user_id: Uuid,
    pub payer: Payer,
    /// The member's own key pays instead of the workspace's credits.
    pub own: Option<OpenRouter>,
    /// The plan's monthly allowance, in millicredits.
    pub monthly: i64,
    /// Images the paying workspace may generate each month.
    pub images_monthly: i64,
    /// The models this member's calls use.
    pub models: models::ModelSet,
}

/// An event of a streaming quick action.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum QuickEvent {
    /// More of the answer.
    Delta { text: String },
    /// The answer is complete and paid for.
    Done {
        /// The whole answer (for edits: the replacement text, without code fences).
        text: String,
        millicredits: i64,
        credits: CreditBalance,
    },
    /// The call failed; anything already produced was still billed.
    Error { code: String, message: String },
}

#[derive(Clone)]
pub struct AiService {
    db: Db,
    client: OpenRouter,
    config: AiConfig,
    /// Encrypts members' own keys; without it they cannot be saved.
    cipher: Option<TokenCipher>,
}

/// The longest key accepted (OpenRouter keys are about 70 characters).
const MAX_KEY_LEN: usize = 200;

impl AiService {
    pub fn new(db: Db, config: &AiConfig, public_url: &str, cipher: Option<TokenCipher>) -> Self {
        Self {
            db,
            client: OpenRouter::new(
                &config.openrouter_base_url,
                &config.openrouter_api_key,
                public_url,
            ),
            config: config.clone(),
            cipher,
        }
    }

    /// The client that pays for this caller's calls.
    pub fn client_for<'a>(&'a self, access: &'a Access) -> &'a OpenRouter {
        access.own.as_ref().unwrap_or(&self.client)
    }

    fn key_context(user_id: Uuid) -> String {
        format!("ai-key:openrouter:{user_id}")
    }

    /// A client with the member's own key, when it is saved and turned on.
    /// A key that no longer decrypts (the server secret changed) counts as none.
    async fn own_client(&self, user_id: Uuid) -> Result<Option<OpenRouter>, ApiError> {
        let Some(cipher) = &self.cipher else {
            return Ok(None);
        };
        let Some(stored) = self.db.ai().own_key(user_id).await? else {
            return Ok(None);
        };
        if !stored.enabled {
            return Ok(None);
        }
        match cipher.decrypt(&Self::key_context(user_id), &stored.ciphertext) {
            Ok(bytes) => Ok(String::from_utf8(bytes)
                .ok()
                .map(|key| self.client.with_key(&key))),
            Err(_) => {
                tracing::warn!("a saved AI key no longer decrypts; ignoring it");
                Ok(None)
            }
        }
    }

    /// The models offered, the defaults and the member's choices.
    pub async fn model_settings(&self, user_id: Uuid) -> Result<models::ModelSettings, ApiError> {
        let prefs = self.db.ai().model_prefs(user_id).await?;
        let own = self.own_client(user_id).await?.is_some();
        Ok(models::ModelSettings {
            options: models::options(&self.config),
            defaults: models::defaults(&self.config),
            chosen: models::ModelChoices {
                agent: prefs.agent.clone(),
                quick: prefs.quick.clone(),
                image: prefs.image.clone(),
            },
            effective: models::effective(&self.config, &prefs, own),
            custom_allowed: own,
        })
    }

    /// Saves the member's model choices.
    pub async fn save_models(
        &self,
        user_id: Uuid,
        choices: &models::ModelChoices,
    ) -> Result<models::ModelSettings, ApiError> {
        let own = self.own_client(user_id).await?.is_some();
        let prefs = models::validate(&self.config, choices, own)?;
        self.db.ai().set_model_prefs(user_id, &prefs).await?;
        self.model_settings(user_id).await
    }

    /// The member's own key, as the account page shows it.
    pub async fn own_key_status(&self, user_id: Uuid) -> Result<OwnKeyStatus, ApiError> {
        let key = self.db.ai().own_key(user_id).await?.map(|k| OwnKey {
            provider: k.provider,
            hint: k.hint,
            enabled: k.enabled,
            verified_at: k.verified_at,
            last_error: k.last_error,
            last_used_at: k.last_used_at,
            created_at: k.created_at,
            limit_usd: None,
            usage_usd: None,
        });
        Ok(OwnKeyStatus {
            supported: self.cipher.is_some(),
            server_ai: self.client.configured(),
            key,
        })
    }

    /// Checks a key with OpenRouter, then saves it encrypted.
    pub async fn save_own_key(&self, user_id: Uuid, key: &str) -> Result<OwnKeyStatus, ApiError> {
        let Some(cipher) = &self.cipher else {
            return Err(ApiError::new(
                ErrorCode::Unavailable,
                "this server cannot store AI keys",
            ));
        };
        let key = key.trim();
        if key.len() < 16 || key.len() > MAX_KEY_LEN || !key.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(ApiError::limit(
                ErrorCode::BadRequest,
                "key",
                "paste the whole key, as OpenRouter shows it (it starts with sk-or-)",
            ));
        }
        let info = self.check(key).await?;
        let sealed = cipher
            .encrypt(&Self::key_context(user_id), key.as_bytes())
            .map_err(ApiError::internal)?;
        let hint: String = key
            .chars()
            .rev()
            .take(4)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        self.db
            .ai()
            .save_own_key(user_id, "openrouter", &sealed, &format!("…{hint}"))
            .await?;
        let mut status = self.own_key_status(user_id).await?;
        if let Some(k) = status.key.as_mut() {
            k.limit_usd = info.limit;
            k.usage_usd = info.usage;
        }
        Ok(status)
    }

    /// Asks OpenRouter again whether the saved key works, and records it.
    pub async fn test_own_key(&self, user_id: Uuid) -> Result<OwnKeyStatus, ApiError> {
        let stored = self.db.ai().own_key(user_id).await?;
        let (Some(cipher), Some(stored)) = (&self.cipher, stored) else {
            return Err(ApiError::new(ErrorCode::NotFound, "no AI key is saved"));
        };
        let key = cipher
            .decrypt(&Self::key_context(user_id), &stored.ciphertext)
            .ok()
            .and_then(|b| String::from_utf8(b).ok())
            .ok_or_else(|| {
                ApiError::limit(
                    ErrorCode::BadRequest,
                    "key",
                    "the saved key can no longer be read; save it again",
                )
            })?;
        let checked = self.check(&key).await;
        let refusal = match &checked {
            Err(ApiError::Client {
                code: ErrorCode::BadRequest,
                message,
                ..
            }) => Some(message.clone()),
            _ => None,
        };
        self.db
            .ai()
            .own_key_checked(user_id, refusal.as_deref())
            .await?;
        let mut status = self.own_key_status(user_id).await?;
        if let (Ok(info), Some(k)) = (checked, status.key.as_mut()) {
            k.limit_usd = info.limit;
            k.usage_usd = info.usage;
        }
        Ok(status)
    }

    async fn check(&self, key: &str) -> Result<openrouter::KeyInfo, ApiError> {
        match self.client.with_key(key).check_key().await {
            Ok(info) => Ok(info),
            Err(OpenRouterError::Status {
                status: 401 | 403, ..
            }) => Err(ApiError::limit(
                ErrorCode::BadRequest,
                "key",
                "OpenRouter does not accept this key; check that it is complete and not revoked",
            )),
            Err(error) => Err(provider_error(error)),
        }
    }

    pub async fn set_own_key_enabled(
        &self,
        user_id: Uuid,
        enabled: bool,
    ) -> Result<OwnKeyStatus, ApiError> {
        if !self.db.ai().set_own_key_enabled(user_id, enabled).await? {
            return Err(ApiError::new(ErrorCode::NotFound, "no AI key is saved"));
        }
        self.own_key_status(user_id).await
    }

    pub async fn delete_own_key(&self, user_id: Uuid) -> Result<(), ApiError> {
        self.db.ai().delete_own_key(user_id).await?;
        Ok(())
    }

    /// A failed call: with the member's own key, a refusal says so (and is
    /// remembered for the account page) instead of blaming the server.
    pub fn call_failed(&self, access: &Access, error: OpenRouterError) -> ApiError {
        if access.own.is_some()
            && let OpenRouterError::Status {
                status: status @ 401..=403,
                message,
            } = &error
        {
            let reason = if *status == 402 {
                "your OpenRouter key is out of credit".to_owned()
            } else {
                format!("OpenRouter refused your key: {message}")
            };
            let db = self.db.clone();
            let user = access.user_id;
            let note = reason.clone();
            tokio::spawn(async move {
                if let Err(error) = db.ai().own_key_checked(user, Some(&note)).await {
                    tracing::warn!(%error, "could not note the AI key refusal");
                }
            });
            return ApiError::limit(
                ErrorCode::Forbidden,
                "own_key_refused",
                format!("{reason}. Check it under Account, AI."),
            );
        }
        provider_error(error)
    }

    pub fn client(&self) -> &OpenRouter {
        &self.client
    }

    pub fn config(&self) -> &AiConfig {
        &self.config
    }

    /// AI availability and credits for `user_id` working in a project of
    /// `project_workspace`.
    pub async fn status(
        &self,
        user_id: Uuid,
        project_workspace: Uuid,
    ) -> Result<AiStatus, ApiError> {
        let (payer, monthly, _) = self.payer(user_id, project_workspace).await?;
        let credits = self.db.ai().balance(payer.workspace_id, monthly).await?;
        let own = self.own_client(user_id).await?.is_some();
        let reason = self.blocker(user_id, payer, &credits, own).await?;
        Ok(AiStatus {
            available: reason.is_none(),
            reason,
            team_pool: payer.team,
            credits,
            own_key: own,
        })
    }

    /// Clears a call, or refuses with the reason.
    pub async fn authorize(
        &self,
        user_id: Uuid,
        project_workspace: Uuid,
    ) -> Result<Access, ApiError> {
        let (payer, monthly, images_monthly) = self.payer(user_id, project_workspace).await?;
        let credits = self.db.ai().balance(payer.workspace_id, monthly).await?;
        let own = self.own_client(user_id).await?;
        if let Some(reason) = self
            .blocker(user_id, payer, &credits, own.is_some())
            .await?
        {
            return Err(reason.error());
        }
        let prefs = self.db.ai().model_prefs(user_id).await?;
        let models = models::effective(&self.config, &prefs, own.is_some());
        Ok(Access {
            user_id,
            payer,
            own,
            monthly,
            images_monthly,
            models,
        })
    }

    async fn payer(
        &self,
        user_id: Uuid,
        project_workspace: Uuid,
    ) -> Result<(Payer, i64, i64), ApiError> {
        let payer = self.db.ai().payer(user_id, project_workspace).await?;
        let entitlements =
            texink_entitlements::resolve_for_workspace(&self.db, payer.workspace_id).await?;
        Ok((
            payer,
            entitlements.ai_credits_monthly.saturating_mul(1000),
            entitlements.images_monthly,
        ))
    }

    async fn blocker(
        &self,
        user_id: Uuid,
        payer: Payer,
        credits: &CreditBalance,
        own_key: bool,
    ) -> Result<Option<Unavailable>, ApiError> {
        Ok(if !own_key && !self.client.configured() {
            Some(Unavailable::NotConfigured)
        } else if !self.db.preferences().get(user_id).await?.ai_enabled {
            Some(Unavailable::DisabledByUser)
        } else if !payer.ai_enabled {
            Some(Unavailable::DisabledByTeam)
        } else if !own_key && credits.remaining_millicredits <= 0 {
            Some(Unavailable::NoCredits)
        } else {
            None
        })
    }

    /// Runs a quick action with the small model. Events stream on the
    /// returned channel; the call is billed when it ends, even if the
    /// receiver is dropped first.
    pub async fn quick(
        &self,
        access: Access,
        project_id: Uuid,
        request: QuickRequest,
    ) -> Result<mpsc::Receiver<QuickEvent>, ApiError> {
        request.validate()?;
        // The random tail of a UUIDv7.
        let id = Uuid::now_v7().simple().to_string();
        let messages = quick::messages(&request, &id[20..]);
        let chat = ChatRequest {
            model: access.models.quick.clone(),
            messages,
            tools: Vec::new(),
            max_tokens: Some(request.action.max_tokens()),
            temperature: Some(0.3),
            stream: true,
        };
        let mut upstream = self
            .client_for(&access)
            .stream(chat, QUICK_TIMEOUT)
            .await
            .map_err(|e| self.call_failed(&access, e))?;
        let (tx, rx) = mpsc::channel(64);
        let this = self.clone();
        let operation = format!("quick:{}", request.action.name());
        let edits = request.action.edits();
        tokio::spawn(async move {
            while let Some(event) = upstream.recv().await {
                match event {
                    StreamEvent::Text(text) => {
                        let _ = tx.send(QuickEvent::Delta { text }).await;
                    }
                    StreamEvent::Finished(completion) => {
                        let billed = this
                            .bill(
                                &access,
                                Some(project_id),
                                &operation,
                                completion.model.as_deref(),
                                completion.usage,
                            )
                            .await;
                        let event = match (completion.error, billed) {
                            (Some(message), _) => QuickEvent::Error {
                                code: "provider_error".into(),
                                message: format!("the AI model stopped: {message}"),
                            },
                            (None, Err(e)) => {
                                tracing::error!(error = %e, "could not record AI usage");
                                QuickEvent::Error {
                                    code: "internal".into(),
                                    message: "could not record AI usage".into(),
                                }
                            }
                            (None, Ok((millicredits, credits))) => QuickEvent::Done {
                                text: if edits {
                                    quick::strip_fences(&completion.text)
                                } else {
                                    completion.text
                                },
                                millicredits,
                                credits,
                            },
                        };
                        let _ = tx.send(event).await;
                        break;
                    }
                }
            }
        });
        Ok(rx)
    }

    /// One call of the strong model for a figure (see [`figure`]). Billed
    /// even when it fails part way. Returns the answer and its cost.
    pub async fn figure_call(
        &self,
        access: &Access,
        project_id: Uuid,
        messages: Vec<openrouter::Message>,
    ) -> Result<(String, i64, CreditBalance), ApiError> {
        let chat = ChatRequest {
            model: access.models.agent.clone(),
            messages,
            tools: Vec::new(),
            max_tokens: Some(figure::MAX_TOKENS),
            temperature: Some(0.2),
            stream: true,
        };
        let mut upstream = self
            .client_for(access)
            .stream(chat, FIGURE_TIMEOUT)
            .await
            .map_err(|e| self.call_failed(access, e))?;
        while let Some(event) = upstream.recv().await {
            if let StreamEvent::Finished(completion) = event {
                let (millicredits, credits) = self
                    .bill(
                        access,
                        Some(project_id),
                        "figure",
                        completion.model.as_deref().or(Some(&access.models.agent)),
                        completion.usage,
                    )
                    .await?;
                if let Some(message) = completion.error {
                    return Err(ApiError::new(
                        ErrorCode::Unavailable,
                        format!("the AI model stopped: {message}"),
                    ));
                }
                return Ok((completion.text, millicredits, credits));
            }
        }
        Err(ApiError::new(
            ErrorCode::Unavailable,
            "the AI provider is not answering",
        ))
    }

    /// Images the paying workspace has left this month.
    /// With the member's own key there is no quota: `None`.
    pub async fn images_left(&self, access: &Access) -> Result<Option<i64>, ApiError> {
        if access.own.is_some() {
            return Ok(None);
        }
        let used = self
            .db
            .ai()
            .calls_this_month(access.payer.workspace_id, IMAGE_OPERATION)
            .await?;
        Ok(Some((access.images_monthly - used).max(0)))
    }

    /// Generates an image within the monthly quota, and bills it.
    pub async fn image(
        &self,
        access: &Access,
        project_id: Uuid,
        prompt: &str,
        aspect_ratio: &str,
        references: &[String],
    ) -> Result<(openrouter::Image, i64, CreditBalance), ApiError> {
        if self.images_left(access).await? == Some(0) {
            return Err(ApiError::limit(
                ErrorCode::LimitReached,
                "images_monthly",
                format!(
                    "you have generated the {} images your plan allows this month",
                    access.images_monthly
                ),
            ));
        }
        let image = self
            .client_for(access)
            .image(
                &access.models.image,
                prompt,
                aspect_ratio,
                references,
                IMAGE_TIMEOUT,
            )
            .await
            .map_err(|e| self.call_failed(access, e))?;
        let (millicredits, credits) = self
            .bill(
                access,
                Some(project_id),
                IMAGE_OPERATION,
                Some(&access.models.image),
                Some(image.usage),
            )
            .await?;
        Ok((image, millicredits, credits))
    }

    /// Records a finished call and debits its cost. A call without usage
    /// (the provider never said) is recorded at zero cost and logged.
    pub async fn bill(
        &self,
        access: &Access,
        project_id: Option<Uuid>,
        operation: &str,
        model: Option<&str>,
        usage: Option<openrouter::Usage>,
    ) -> Result<(i64, CreditBalance), texink_db::DbError> {
        let usage = usage.unwrap_or_else(|| {
            tracing::warn!(
                operation,
                "AI call finished without usage; recorded at zero cost"
            );
            openrouter::Usage::default()
        });
        let record = NewUsage {
            workspace_id: access.payer.workspace_id,
            user_id: access.user_id,
            project_id,
            operation,
            model: model.unwrap_or(&self.config.small_model),
            prompt_tokens: usage.prompt_tokens,
            completion_tokens: usage.completion_tokens,
            cost_micro_usd: usage.cost_micro_usd,
            own_key: access.own.is_some(),
        };
        let credits = self.db.ai().record_usage(&record, access.monthly).await?;
        if record.own_key {
            self.db.ai().own_key_used(access.user_id).await?;
            return Ok((0, credits));
        }
        Ok((
            texink_db::ai::millicredits_for(usage.cost_micro_usd),
            credits,
        ))
    }
}

fn provider_error(error: OpenRouterError) -> ApiError {
    match error {
        OpenRouterError::NotConfigured => Unavailable::NotConfigured.error(),
        OpenRouterError::Status { status: 429, .. } => ApiError::new(
            ErrorCode::RateLimited,
            "the AI provider is busy; try again in a moment",
        ),
        other => {
            tracing::warn!(error = %other, "AI provider call failed");
            ApiError::new(ErrorCode::Unavailable, "the AI provider is not answering")
        }
    }
}
