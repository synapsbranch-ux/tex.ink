//! AI for TexInk: who may use it and who pays, the OpenRouter client, quick
//! actions, and billing of every call against the workspace's credits.

pub mod agent;
pub mod openrouter;
pub mod quick;

use std::time::Duration;

use serde::Serialize;
use texink_config::AiConfig;
use texink_contracts::{ApiError, ErrorCode};
use texink_db::Db;
use texink_db::ai::{CreditBalance, NewUsage, Payer};
use tokio::sync::mpsc;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::openrouter::{ChatRequest, OpenRouter, OpenRouterError, StreamEvent};
use crate::quick::QuickRequest;

const QUICK_TIMEOUT: Duration = Duration::from_secs(120);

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
}

/// A caller cleared to use AI, and the workspace that pays.
#[derive(Debug, Clone, Copy)]
pub struct Access {
    pub user_id: Uuid,
    pub payer: Payer,
    /// The plan's monthly allowance, in millicredits.
    pub monthly: i64,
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
}

impl AiService {
    pub fn new(db: Db, config: &AiConfig, public_url: &str) -> Self {
        Self {
            db,
            client: OpenRouter::new(
                &config.openrouter_base_url,
                &config.openrouter_api_key,
                public_url,
            ),
            config: config.clone(),
        }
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
        let (payer, monthly) = self.payer(user_id, project_workspace).await?;
        let credits = self.db.ai().balance(payer.workspace_id, monthly).await?;
        let reason = self.blocker(user_id, payer, &credits).await?;
        Ok(AiStatus {
            available: reason.is_none(),
            reason,
            team_pool: payer.team,
            credits,
        })
    }

    /// Clears a call, or refuses with the reason.
    pub async fn authorize(
        &self,
        user_id: Uuid,
        project_workspace: Uuid,
    ) -> Result<Access, ApiError> {
        let (payer, monthly) = self.payer(user_id, project_workspace).await?;
        let credits = self.db.ai().balance(payer.workspace_id, monthly).await?;
        if let Some(reason) = self.blocker(user_id, payer, &credits).await? {
            return Err(reason.error());
        }
        Ok(Access {
            user_id,
            payer,
            monthly,
        })
    }

    async fn payer(
        &self,
        user_id: Uuid,
        project_workspace: Uuid,
    ) -> Result<(Payer, i64), ApiError> {
        let payer = self.db.ai().payer(user_id, project_workspace).await?;
        let entitlements =
            texink_entitlements::resolve_for_workspace(&self.db, payer.workspace_id).await?;
        Ok((payer, entitlements.ai_credits_monthly.saturating_mul(1000)))
    }

    async fn blocker(
        &self,
        user_id: Uuid,
        payer: Payer,
        credits: &CreditBalance,
    ) -> Result<Option<Unavailable>, ApiError> {
        Ok(if !self.client.configured() {
            Some(Unavailable::NotConfigured)
        } else if !self.db.preferences().get(user_id).await?.ai_enabled {
            Some(Unavailable::DisabledByUser)
        } else if !payer.ai_enabled {
            Some(Unavailable::DisabledByTeam)
        } else if credits.remaining_millicredits <= 0 {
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
            model: self.config.small_model.clone(),
            messages,
            tools: Vec::new(),
            max_tokens: Some(request.action.max_tokens()),
            temperature: Some(0.3),
            stream: true,
        };
        let mut upstream = self
            .client
            .stream(chat, QUICK_TIMEOUT)
            .await
            .map_err(provider_error)?;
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
        };
        let credits = self.db.ai().record_usage(&record, access.monthly).await?;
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
