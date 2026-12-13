//! Which models a member's calls use: their own choice from the offered
//! list (or any OpenRouter model with their own key), else the default.

use serde::{Deserialize, Serialize};
use texink_config::{AiConfig, ModelChoice, ModelKind};
use texink_contracts::{ApiError, ErrorCode};
use texink_db::ai::ModelPrefs;
use utoipa::ToSchema;

/// The models one call uses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct ModelSet {
    /// The assistant, the agent and figure code.
    pub agent: String,
    /// Quick edits from the AI menu.
    pub quick: String,
    /// Generated images.
    pub image: String,
}

/// A member's choices; `null` means the default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ModelChoices {
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub quick: Option<String>,
    #[serde(default)]
    pub image: Option<String>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ModelOption {
    pub id: String,
    pub label: String,
    /// The maker, for the logo (`anthropic`, `openai`, `google`, ...).
    pub provider: String,
    /// `text` or `image`.
    pub kind: String,
    pub note: String,
    /// Relative price, 1 (cheapest) to 4.
    pub cost: u8,
}

/// What the account page shows.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ModelSettings {
    pub options: Vec<ModelOption>,
    pub defaults: ModelSet,
    pub chosen: ModelChoices,
    /// What calls use now.
    pub effective: ModelSet,
    /// The member's own key is on, so any OpenRouter model may be named.
    pub custom_allowed: bool,
}

#[derive(Clone, Copy)]
enum Slot {
    Agent,
    Quick,
    Image,
}

impl Slot {
    fn kind(self) -> ModelKind {
        match self {
            Self::Image => ModelKind::Image,
            _ => ModelKind::Text,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Agent => "assistant",
            Self::Quick => "quick edits",
            Self::Image => "images",
        }
    }
}

pub(crate) fn defaults(config: &AiConfig) -> ModelSet {
    ModelSet {
        agent: config.large_model.clone(),
        quick: config.small_model.clone(),
        image: config.image_model.clone(),
    }
}

fn default_for(config: &AiConfig, slot: Slot) -> &str {
    match slot {
        Slot::Agent => &config.large_model,
        Slot::Quick => &config.small_model,
        Slot::Image => &config.image_model,
    }
}

fn offered(config: &AiConfig, slot: Slot, id: &str) -> bool {
    id == default_for(config, slot)
        || config
            .models
            .iter()
            .any(|m: &ModelChoice| m.id == id && m.kind == slot.kind())
}

/// An OpenRouter model id: `maker/name`, optionally with a `:variant`.
fn well_formed(id: &str) -> bool {
    let mut parts = id.splitn(2, '/');
    let (Some(maker), Some(name)) = (parts.next(), parts.next()) else {
        return false;
    };
    let ok = |s: &str, extra: &[u8]| {
        !s.is_empty()
            && s.bytes().all(|b| {
                b.is_ascii_lowercase()
                    || b.is_ascii_digit()
                    || b"-_.".contains(&b)
                    || extra.contains(&b)
            })
    };
    id.len() <= 120 && ok(maker, b"") && ok(name, b":")
}

fn allowed(config: &AiConfig, slot: Slot, id: &str, own_key: bool) -> bool {
    offered(config, slot, id) || (own_key && well_formed(id))
}

fn pick(config: &AiConfig, slot: Slot, chosen: Option<&String>, own_key: bool) -> String {
    match chosen {
        Some(id) if allowed(config, slot, id, own_key) => id.clone(),
        _ => default_for(config, slot).to_owned(),
    }
}

/// The models a member's calls use now.
pub(crate) fn effective(config: &AiConfig, prefs: &ModelPrefs, own_key: bool) -> ModelSet {
    ModelSet {
        agent: pick(config, Slot::Agent, prefs.agent.as_ref(), own_key),
        quick: pick(config, Slot::Quick, prefs.quick.as_ref(), own_key),
        image: pick(config, Slot::Image, prefs.image.as_ref(), own_key),
    }
}

/// Checks new choices; a choice equal to the default is stored as none.
pub(crate) fn validate(
    config: &AiConfig,
    choices: &ModelChoices,
    own_key: bool,
) -> Result<ModelPrefs, ApiError> {
    let check = |slot: Slot, value: &Option<String>| -> Result<Option<String>, ApiError> {
        let Some(id) = value.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
            return Ok(None);
        };
        if id == default_for(config, slot) {
            return Ok(None);
        }
        if allowed(config, slot, id, own_key) {
            return Ok(Some(id.to_owned()));
        }
        let message = if own_key {
            format!("“{id}” is not an OpenRouter model id (like maker/model)")
        } else {
            format!(
                "choose one of the listed models for {}, or add your own OpenRouter key to use any model",
                slot.name()
            )
        };
        Err(ApiError::limit(ErrorCode::BadRequest, "model", message))
    };
    Ok(ModelPrefs {
        agent: check(Slot::Agent, &choices.agent)?,
        quick: check(Slot::Quick, &choices.quick)?,
        image: check(Slot::Image, &choices.image)?,
    })
}

pub(crate) fn options(config: &AiConfig) -> Vec<ModelOption> {
    config
        .models
        .iter()
        .map(|m| ModelOption {
            id: m.id.clone(),
            label: m.label.clone(),
            provider: m.provider.clone(),
            kind: match m.kind {
                ModelKind::Text => "text".into(),
                ModelKind::Image => "image".into(),
            },
            note: m.note.clone(),
            cost: m.cost.clamp(1, 4),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_follow_the_list_or_the_own_key() {
        let config = AiConfig::default();
        let prefs = ModelPrefs {
            agent: Some("anthropic/claude-sonnet-5.5".into()),
            quick: Some("someone/unlisted-model".into()),
            image: Some("anthropic/claude-sonnet-5.5".into()),
        };
        let set = effective(&config, &prefs, false);
        assert_eq!(set.agent, "anthropic/claude-sonnet-5.5");
        assert_eq!(set.quick, config.small_model);
        // A text model cannot draw images.
        assert_eq!(set.image, config.image_model);
        let set = effective(&config, &prefs, true);
        assert_eq!(set.quick, "someone/unlisted-model");

        assert!(well_formed("openai/gpt-6.3-astra:batch"));
        assert!(!well_formed("openai"));
        assert!(!well_formed("../etc/passwd"));
        assert!(!well_formed("Open AI/x"));

        let bad = ModelChoices {
            quick: Some("someone/unlisted-model".into()),
            ..Default::default()
        };
        assert!(validate(&config, &bad, false).is_err());
        assert_eq!(
            validate(&config, &bad, true).unwrap().quick.as_deref(),
            Some("someone/unlisted-model")
        );
        let same = ModelChoices {
            agent: Some(config.large_model.clone()),
            ..Default::default()
        };
        assert_eq!(validate(&config, &same, false).unwrap().agent, None);
    }
}
