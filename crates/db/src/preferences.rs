use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use uuid::Uuid;

use crate::DbResult;

/// A user's editor and appearance preferences. The database checks every
/// value against the allowed set.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
pub struct Preferences {
    /// One of `monospace`, `jetbrains-mono`, `fira-code`, `source-code-pro`,
    /// `ibm-plex-mono`.
    pub font_family: String,
    /// Pixels, 10 to 28.
    pub font_size: i16,
    /// 1.0 to 2.5.
    pub line_height: f32,
    /// `system`, `light` or `dark`.
    pub appearance: String,
    /// `default`, `solarized`, `one`, `github` or `dracula`.
    pub syntax_theme: String,
    /// `default`, `vim` or `emacs`.
    pub keymap: String,
    pub line_wrapping: bool,
    pub spellcheck: bool,
    /// `code` or `visual`.
    pub default_mode: String,
    /// AI features (assistant, quick actions, agent) for this account.
    #[serde(default = "enabled")]
    pub ai_enabled: bool,
}

fn enabled() -> bool {
    true
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            font_family: "monospace".into(),
            font_size: 14,
            line_height: 1.5,
            appearance: "system".into(),
            syntax_theme: "default".into(),
            keymap: "default".into(),
            line_wrapping: true,
            spellcheck: true,
            default_mode: "code".into(),
            ai_enabled: true,
        }
    }
}

impl Preferences {
    pub const FONT_FAMILIES: [&str; 5] = [
        "monospace",
        "jetbrains-mono",
        "fira-code",
        "source-code-pro",
        "ibm-plex-mono",
    ];
    pub const APPEARANCES: [&str; 3] = ["system", "light", "dark"];
    pub const SYNTAX_THEMES: [&str; 5] = ["default", "solarized", "one", "github", "dracula"];
    pub const KEYMAPS: [&str; 3] = ["default", "vim", "emacs"];
    pub const MODES: [&str; 2] = ["code", "visual"];

    /// Names the first field whose value is not allowed.
    pub fn invalid_field(&self) -> Option<&'static str> {
        if !Self::FONT_FAMILIES.contains(&self.font_family.as_str()) {
            Some("font_family")
        } else if !(10..=28).contains(&self.font_size) {
            Some("font_size")
        } else if !(1.0..=2.5).contains(&self.line_height) {
            Some("line_height")
        } else if !Self::APPEARANCES.contains(&self.appearance.as_str()) {
            Some("appearance")
        } else if !Self::SYNTAX_THEMES.contains(&self.syntax_theme.as_str()) {
            Some("syntax_theme")
        } else if !Self::KEYMAPS.contains(&self.keymap.as_str()) {
            Some("keymap")
        } else if !Self::MODES.contains(&self.default_mode.as_str()) {
            Some("default_mode")
        } else {
            None
        }
    }
}

pub struct PreferencesRepo<'a> {
    pub(crate) pool: &'a PgPool,
}

impl PreferencesRepo<'_> {
    /// The user's preferences, or the defaults when never saved.
    pub async fn get(&self, user_id: Uuid) -> DbResult<Preferences> {
        Ok(sqlx::query_as!(
            Preferences,
            r#"SELECT font_family, font_size, line_height, appearance, syntax_theme,
                      keymap, line_wrapping, spellcheck, default_mode, ai_enabled
               FROM user_preferences WHERE user_id = $1"#,
            user_id
        )
        .fetch_optional(self.pool)
        .await?
        .unwrap_or_default())
    }

    /// Saves every preference. Callers check [`Preferences::invalid_field`]
    /// first; the table's checks are the backstop.
    pub async fn put(&self, user_id: Uuid, p: &Preferences) -> DbResult<()> {
        sqlx::query!(
            r#"INSERT INTO user_preferences
                 (user_id, font_family, font_size, line_height, appearance, syntax_theme,
                  keymap, line_wrapping, spellcheck, default_mode, ai_enabled)
               VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
               ON CONFLICT (user_id) DO UPDATE SET
                 font_family = EXCLUDED.font_family, font_size = EXCLUDED.font_size,
                 line_height = EXCLUDED.line_height, appearance = EXCLUDED.appearance,
                 syntax_theme = EXCLUDED.syntax_theme, keymap = EXCLUDED.keymap,
                 line_wrapping = EXCLUDED.line_wrapping, spellcheck = EXCLUDED.spellcheck,
                 default_mode = EXCLUDED.default_mode, ai_enabled = EXCLUDED.ai_enabled,
                 updated_at = now()"#,
            user_id,
            p.font_family,
            p.font_size,
            p.line_height,
            p.appearance,
            p.syntax_theme,
            p.keymap,
            p.line_wrapping,
            p.spellcheck,
            p.default_mode,
            p.ai_enabled,
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// The user's personal dictionary, sorted.
    pub async fn dictionary(&self, user_id: Uuid) -> DbResult<Vec<String>> {
        Ok(sqlx::query_scalar!(
            "SELECT word FROM user_dictionary_words WHERE user_id = $1 ORDER BY word",
            user_id
        )
        .fetch_all(self.pool)
        .await?)
    }

    /// Adds a word unless the dictionary already holds `max` words. Returns
    /// false when it is full.
    pub async fn add_word(&self, user_id: Uuid, word: &str, max: i64) -> DbResult<bool> {
        let added = sqlx::query!(
            "INSERT INTO user_dictionary_words (user_id, word)
             SELECT $1, $2
             WHERE (SELECT count(*) FROM user_dictionary_words WHERE user_id = $1) < $3
             ON CONFLICT DO NOTHING",
            user_id,
            word,
            max
        )
        .execute(self.pool)
        .await?;
        if added.rows_affected() > 0 {
            return Ok(true);
        }
        // Already present counts as added.
        Ok(sqlx::query_scalar!(
            r#"SELECT EXISTS (SELECT 1 FROM user_dictionary_words WHERE user_id = $1 AND word = $2) AS "e!""#,
            user_id,
            word
        )
        .fetch_one(self.pool)
        .await?)
    }

    pub async fn remove_word(&self, user_id: Uuid, word: &str) -> DbResult<()> {
        sqlx::query!(
            "DELETE FROM user_dictionary_words WHERE user_id = $1 AND word = $2",
            user_id,
            word
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }
}
