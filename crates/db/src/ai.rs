//! AI credits: the balance of each workspace, usage records and bonus grants.
//!
//! Amounts are millicredits (1 credit = 0.01 USD, so 1 millicredit is
//! 0.00001 USD). A workspace spends its plan's monthly allowance first, then
//! its bonus credits. The allowance resets at the start of each UTC month;
//! bonus credits carry over.

use serde::Serialize;
use sqlx::PgPool;
use time::{Date, OffsetDateTime, Time};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::DbResult;

/// Who pays for a call, and whether AI is allowed there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Payer {
    pub workspace_id: Uuid,
    /// A team pool rather than the user's personal workspace.
    pub team: bool,
    /// The workspace's AI switch (a team admin may turn it off).
    pub ai_enabled: bool,
}

/// A workspace's credits for the current month.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
pub struct CreditBalance {
    /// The plan's monthly allowance.
    pub monthly_millicredits: i64,
    /// Spent from the allowance this month.
    pub used_millicredits: i64,
    /// Bonus credits left (may be slightly negative after the last call).
    pub bonus_millicredits: i64,
    /// What is left to spend: allowance left plus bonus.
    pub remaining_millicredits: i64,
    /// When the monthly allowance resets.
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub resets_at: OffsetDateTime,
}

/// One model call to record and pay for.
#[derive(Debug, Clone)]
pub struct NewUsage<'a> {
    pub workspace_id: Uuid,
    pub user_id: Uuid,
    pub project_id: Option<Uuid>,
    pub operation: &'a str,
    pub model: &'a str,
    pub prompt_tokens: i32,
    pub completion_tokens: i32,
    pub cost_micro_usd: i64,
    /// Paid with the member's own key: recorded, never debited.
    pub own_key: bool,
}

/// A member's own AI key, still encrypted.
#[derive(Debug, Clone)]
pub struct StoredKey {
    pub provider: String,
    pub ciphertext: Vec<u8>,
    pub hint: String,
    pub enabled: bool,
    pub verified_at: Option<OffsetDateTime>,
    pub last_error: Option<String>,
    pub last_used_at: Option<OffsetDateTime>,
    pub created_at: OffsetDateTime,
}

/// Millicredits for a provider cost, rounded up so no call is free.
pub fn millicredits_for(cost_micro_usd: i64) -> i64 {
    // 1 millicredit = 10 micro-USD.
    (cost_micro_usd.max(0) + 9) / 10
}

/// Start of the UTC month containing `now`.
pub fn month_start(now: OffsetDateTime) -> OffsetDateTime {
    let now = now.to_offset(time::UtcOffset::UTC);
    let date = Date::from_calendar_date(now.year(), now.month(), 1).unwrap_or(now.date());
    date.with_time(Time::MIDNIGHT).assume_utc()
}

/// Start of the next UTC month.
pub fn next_month_start(now: OffsetDateTime) -> OffsetDateTime {
    let start = month_start(now);
    let (year, month) = match start.month() {
        time::Month::December => (start.year() + 1, time::Month::January),
        m => (start.year(), m.next()),
    };
    Date::from_calendar_date(year, month, 1)
        .unwrap_or(start.date())
        .with_time(Time::MIDNIGHT)
        .assume_utc()
}

fn balance_of(
    monthly: i64,
    period_start: OffsetDateTime,
    used: i64,
    bonus: i64,
    now: OffsetDateTime,
) -> CreditBalance {
    // A row from an earlier month has a fresh allowance.
    let used = if period_start < month_start(now) {
        0
    } else {
        used
    };
    CreditBalance {
        monthly_millicredits: monthly,
        used_millicredits: used,
        bonus_millicredits: bonus,
        remaining_millicredits: (monthly - used).max(0) + bonus,
        resets_at: next_month_start(now),
    }
}

pub struct Ai<'a> {
    pub(crate) pool: &'a PgPool,
}

impl Ai<'_> {
    /// The workspace that pays when `user_id` uses AI in a project of
    /// `project_workspace`: that team's pool if the user is a member of the
    /// team, otherwise the user's own personal workspace.
    pub async fn payer(&self, user_id: Uuid, project_workspace: Uuid) -> DbResult<Payer> {
        let row = sqlx::query!(
            r#"SELECT w.id, (w.kind = 'team') AS "team!", w.ai_enabled
               FROM workspaces w
               WHERE (w.id = $2 AND w.kind = 'team'
                      AND EXISTS (SELECT 1 FROM workspace_members m
                                  WHERE m.workspace_id = w.id AND m.user_id = $1))
                  OR (w.owner_id = $1 AND w.kind = 'personal')
               ORDER BY (w.kind = 'team') DESC
               LIMIT 1"#,
            user_id,
            project_workspace
        )
        .fetch_optional(self.pool)
        .await?
        .ok_or(crate::DbError::NotFound("workspace"))?;
        Ok(Payer {
            workspace_id: row.id,
            team: row.team,
            ai_enabled: row.ai_enabled,
        })
    }

    pub async fn set_workspace_enabled(&self, workspace_id: Uuid, enabled: bool) -> DbResult<()> {
        sqlx::query!(
            "UPDATE workspaces SET ai_enabled = $2 WHERE id = $1",
            workspace_id,
            enabled
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Calls of `operation` the workspace made this UTC month (generated
    /// images count against a monthly quota).
    pub async fn calls_this_month(&self, workspace_id: Uuid, operation: &str) -> DbResult<i64> {
        let since = month_start(OffsetDateTime::now_utc());
        Ok(sqlx::query_scalar!(
            r#"SELECT count(*) AS "count!" FROM ai_usage
               WHERE workspace_id = $1 AND operation = $2 AND created_at >= $3 AND NOT own_key"#,
            workspace_id,
            operation,
            since
        )
        .fetch_one(self.pool)
        .await?)
    }

    /// The balance now, for a plan granting `monthly` millicredits.
    pub async fn balance(&self, workspace_id: Uuid, monthly: i64) -> DbResult<CreditBalance> {
        let now = OffsetDateTime::now_utc();
        let row = sqlx::query!(
            "SELECT period_start, used_millicredits, bonus_millicredits
             FROM ai_credit_balances WHERE workspace_id = $1",
            workspace_id
        )
        .fetch_optional(self.pool)
        .await?;
        Ok(match row {
            Some(r) => balance_of(
                monthly,
                r.period_start,
                r.used_millicredits,
                r.bonus_millicredits,
                now,
            ),
            None => balance_of(monthly, month_start(now), 0, 0, now),
        })
    }

    /// Records a call and debits its cost, in one transaction: the monthly
    /// allowance first, then bonus credits. Returns the new balance.
    pub async fn record_usage(
        &self,
        usage: &NewUsage<'_>,
        monthly: i64,
    ) -> DbResult<CreditBalance> {
        if usage.own_key {
            self.insert_usage(self.pool, usage, 0).await?;
            return self.balance(usage.workspace_id, monthly).await;
        }
        let now = OffsetDateTime::now_utc();
        let period = month_start(now);
        let cost = millicredits_for(usage.cost_micro_usd);
        let mut tx = self.pool.begin().await?;
        sqlx::query!(
            "INSERT INTO ai_credit_balances (workspace_id, period_start)
             VALUES ($1, $2) ON CONFLICT (workspace_id) DO NOTHING",
            usage.workspace_id,
            period
        )
        .execute(&mut *tx)
        .await?;
        let row = sqlx::query!(
            "SELECT period_start, used_millicredits, bonus_millicredits
             FROM ai_credit_balances WHERE workspace_id = $1 FOR UPDATE",
            usage.workspace_id
        )
        .fetch_one(&mut *tx)
        .await?;
        let used = if row.period_start < period {
            0
        } else {
            row.used_millicredits
        };
        let from_allowance = cost.min((monthly - used).max(0));
        let from_bonus = cost - from_allowance;
        let used = used + from_allowance;
        let bonus = row.bonus_millicredits - from_bonus;
        sqlx::query!(
            "UPDATE ai_credit_balances
             SET period_start = $2, used_millicredits = $3, bonus_millicredits = $4,
                 updated_at = now()
             WHERE workspace_id = $1",
            usage.workspace_id,
            period,
            used,
            bonus
        )
        .execute(&mut *tx)
        .await?;
        self.insert_usage(&mut *tx, usage, cost).await?;
        tx.commit().await?;
        Ok(balance_of(monthly, period, used, bonus, now))
    }

    async fn insert_usage<'e, E: sqlx::PgExecutor<'e>>(
        &self,
        executor: E,
        usage: &NewUsage<'_>,
        millicredits: i64,
    ) -> DbResult<()> {
        sqlx::query!(
            "INSERT INTO ai_usage (id, workspace_id, user_id, project_id, operation, model,
                                   prompt_tokens, completion_tokens, cost_micro_usd, millicredits,
                                   own_key)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
            Uuid::now_v7(),
            usage.workspace_id,
            usage.user_id,
            usage.project_id,
            usage.operation,
            usage.model,
            usage.prompt_tokens,
            usage.completion_tokens,
            usage.cost_micro_usd,
            millicredits,
            usage.own_key
        )
        .execute(executor)
        .await?;
        Ok(())
    }

    /// The member's own AI key, if they saved one.
    pub async fn own_key(&self, user_id: Uuid) -> DbResult<Option<StoredKey>> {
        Ok(sqlx::query_as!(
            StoredKey,
            r#"SELECT provider, key_ciphertext AS ciphertext, key_hint AS hint, enabled,
                      verified_at, last_error, last_used_at, created_at
               FROM user_ai_keys WHERE user_id = $1"#,
            user_id
        )
        .fetch_optional(self.pool)
        .await?)
    }

    /// Saves (or replaces) a key the provider just accepted; it starts on.
    pub async fn save_own_key(
        &self,
        user_id: Uuid,
        provider: &str,
        ciphertext: &[u8],
        hint: &str,
    ) -> DbResult<()> {
        sqlx::query!(
            "INSERT INTO user_ai_keys (user_id, provider, key_ciphertext, key_hint, verified_at)
             VALUES ($1, $2, $3, $4, now())
             ON CONFLICT (user_id) DO UPDATE
               SET provider = EXCLUDED.provider, key_ciphertext = EXCLUDED.key_ciphertext,
                   key_hint = EXCLUDED.key_hint, enabled = true, verified_at = now(),
                   last_error = NULL, updated_at = now()",
            user_id,
            provider,
            ciphertext,
            hint
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Turns the saved key on or off. False when there is none.
    pub async fn set_own_key_enabled(&self, user_id: Uuid, enabled: bool) -> DbResult<bool> {
        let done = sqlx::query!(
            "UPDATE user_ai_keys SET enabled = $2, updated_at = now() WHERE user_id = $1",
            user_id,
            enabled
        )
        .execute(self.pool)
        .await?;
        Ok(done.rows_affected() > 0)
    }

    /// Records the outcome of a check or a call: `None` means it worked.
    pub async fn own_key_checked(&self, user_id: Uuid, error: Option<&str>) -> DbResult<()> {
        sqlx::query!(
            "UPDATE user_ai_keys
             SET last_error = $2,
                 verified_at = CASE WHEN $2::text IS NULL THEN now() ELSE verified_at END
             WHERE user_id = $1",
            user_id,
            error
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Notes that the key paid for a call.
    pub async fn own_key_used(&self, user_id: Uuid) -> DbResult<()> {
        sqlx::query!(
            "UPDATE user_ai_keys SET last_used_at = now() WHERE user_id = $1",
            user_id
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    pub async fn delete_own_key(&self, user_id: Uuid) -> DbResult<bool> {
        let done = sqlx::query!("DELETE FROM user_ai_keys WHERE user_id = $1", user_id)
            .execute(self.pool)
            .await?;
        Ok(done.rows_affected() > 0)
    }

    /// Adds bonus credits (negative to take them back) and records the grant.
    pub async fn grant_bonus(
        &self,
        workspace_id: Uuid,
        millicredits: i64,
        granted_by: Option<Uuid>,
        reason: &str,
    ) -> DbResult<()> {
        let mut tx = self.pool.begin().await?;
        sqlx::query!(
            "INSERT INTO ai_credit_balances (workspace_id, period_start, bonus_millicredits)
             VALUES ($1, $2, $3)
             ON CONFLICT (workspace_id) DO UPDATE
               SET bonus_millicredits = ai_credit_balances.bonus_millicredits + EXCLUDED.bonus_millicredits,
                   updated_at = now()",
            workspace_id,
            month_start(OffsetDateTime::now_utc()),
            millicredits
        )
        .execute(&mut *tx)
        .await?;
        sqlx::query!(
            "INSERT INTO ai_credit_grants (id, workspace_id, granted_by, millicredits, reason)
             VALUES ($1, $2, $3, $4, $5)",
            Uuid::now_v7(),
            workspace_id,
            granted_by,
            millicredits,
            reason
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Millicredits spent by a workspace this month, per user, for usage pages.
    pub async fn spent_by_user(&self, workspace_id: Uuid) -> DbResult<Vec<(Option<Uuid>, i64)>> {
        let rows = sqlx::query!(
            r#"SELECT user_id, sum(millicredits)::bigint AS "spent!"
               FROM ai_usage WHERE workspace_id = $1 AND created_at >= $2
               GROUP BY user_id ORDER BY 2 DESC"#,
            workspace_id,
            month_start(OffsetDateTime::now_utc())
        )
        .fetch_all(self.pool)
        .await?;
        Ok(rows.into_iter().map(|r| (r.user_id, r.spent)).collect())
    }

    // --- assistant conversations ------------------------------------------------

    pub async fn create_conversation(
        &self,
        project_id: Uuid,
        user_id: Uuid,
        title: &str,
    ) -> DbResult<Conversation> {
        Ok(sqlx::query_as!(
            Conversation,
            "INSERT INTO ai_conversations (id, project_id, user_id, title)
             VALUES ($1, $2, $3, $4)
             RETURNING id, title, created_at, updated_at",
            Uuid::now_v7(),
            project_id,
            user_id,
            title
        )
        .fetch_one(self.pool)
        .await?)
    }

    /// A member's conversations in a project, most recent first.
    pub async fn conversations(
        &self,
        project_id: Uuid,
        user_id: Uuid,
    ) -> DbResult<Vec<Conversation>> {
        Ok(sqlx::query_as!(
            Conversation,
            "SELECT id, title, created_at, updated_at FROM ai_conversations
             WHERE project_id = $1 AND user_id = $2 ORDER BY updated_at DESC LIMIT 100",
            project_id,
            user_id
        )
        .fetch_all(self.pool)
        .await?)
    }

    /// One of the member's own conversations.
    pub async fn conversation(
        &self,
        project_id: Uuid,
        user_id: Uuid,
        id: Uuid,
    ) -> DbResult<Conversation> {
        sqlx::query_as!(
            Conversation,
            "SELECT id, title, created_at, updated_at FROM ai_conversations
             WHERE project_id = $1 AND user_id = $2 AND id = $3",
            project_id,
            user_id,
            id
        )
        .fetch_optional(self.pool)
        .await?
        .ok_or(crate::DbError::NotFound("conversation"))
    }

    pub async fn delete_conversation(
        &self,
        project_id: Uuid,
        user_id: Uuid,
        id: Uuid,
    ) -> DbResult<()> {
        let done = sqlx::query!(
            "DELETE FROM ai_conversations WHERE project_id = $1 AND user_id = $2 AND id = $3",
            project_id,
            user_id,
            id
        )
        .execute(self.pool)
        .await?;
        if done.rows_affected() == 0 {
            return Err(crate::DbError::NotFound("conversation"));
        }
        Ok(())
    }

    /// Messages of a conversation, oldest first (the last `limit`).
    pub async fn messages(&self, conversation_id: Uuid, limit: i64) -> DbResult<Vec<ChatMessage>> {
        let mut rows = sqlx::query_as!(
            ChatMessage,
            r#"SELECT id, role, content, steps, created_at,
                      (changes IS NOT NULL AND undone_at IS NULL) AS "undoable!",
                      (undone_at IS NOT NULL) AS "undone!"
               FROM ai_messages
               WHERE conversation_id = $1 ORDER BY created_at DESC, id DESC LIMIT $2"#,
            conversation_id,
            limit
        )
        .fetch_all(self.pool)
        .await?;
        rows.reverse();
        Ok(rows)
    }

    pub async fn add_message(
        &self,
        conversation_id: Uuid,
        role: &str,
        content: &str,
        steps: &serde_json::Value,
        changes: Option<&[TurnChange]>,
    ) -> DbResult<ChatMessage> {
        let changes = changes
            .filter(|c| !c.is_empty())
            .map(serde_json::to_value)
            .transpose()
            .map_err(|e| crate::DbError::Sqlx(sqlx::Error::Encode(Box::new(e))))?;
        let mut tx = self.pool.begin().await?;
        let message = sqlx::query_as!(
            ChatMessage,
            r#"INSERT INTO ai_messages (id, conversation_id, role, content, steps, changes)
               VALUES ($1, $2, $3, $4, $5, $6)
               RETURNING id, role, content, steps, created_at,
                         (changes IS NOT NULL) AS "undoable!", false AS "undone!""#,
            Uuid::now_v7(),
            conversation_id,
            role,
            content,
            steps,
            changes
        )
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query!(
            "UPDATE ai_conversations SET updated_at = now() WHERE id = $1",
            conversation_id
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(message)
    }

    /// The changes of a live turn of one's own conversation, when it can
    /// still be undone.
    pub async fn turn_changes(
        &self,
        conversation_id: Uuid,
        message_id: Uuid,
    ) -> DbResult<Vec<TurnChange>> {
        let row = sqlx::query_scalar!(
            "SELECT changes FROM ai_messages
             WHERE conversation_id = $1 AND id = $2 AND undone_at IS NULL",
            conversation_id,
            message_id
        )
        .fetch_optional(self.pool)
        .await?
        .flatten()
        .ok_or(crate::DbError::NotFound("changes to undo"))?;
        serde_json::from_value(row)
            .map_err(|e| crate::DbError::Sqlx(sqlx::Error::Decode(Box::new(e))))
    }

    /// Marks a live turn undone; false when it already was.
    pub async fn mark_undone(&self, message_id: Uuid) -> DbResult<bool> {
        let done = sqlx::query!(
            "UPDATE ai_messages SET undone_at = now() WHERE id = $1 AND undone_at IS NULL",
            message_id
        )
        .execute(self.pool)
        .await?;
        Ok(done.rows_affected() == 1)
    }
}

/// A conversation with the AI assistant.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Conversation {
    pub id: Uuid,
    pub title: String,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: OffsetDateTime,
}

/// One message of a conversation.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ChatMessage {
    pub id: Uuid,
    /// `user` or `assistant`.
    pub role: String,
    pub content: String,
    /// What the assistant did on the way to this answer.
    #[schema(value_type = Vec<Object>)]
    pub steps: serde_json::Value,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
    /// The turn wrote into the live documents and can still be undone.
    pub undoable: bool,
    /// The turn's changes were undone.
    pub undone: bool,
}

/// One document a live turn changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct TurnChange {
    pub file_id: Uuid,
    pub path: String,
    pub before: String,
    pub after: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    #[test]
    fn rounds_cost_up_to_millicredits() {
        assert_eq!(millicredits_for(0), 0);
        assert_eq!(millicredits_for(1), 1);
        assert_eq!(millicredits_for(10), 1);
        assert_eq!(millicredits_for(11), 2);
        // 0.01 USD is one credit.
        assert_eq!(millicredits_for(10_000), 1000);
    }

    #[test]
    fn months() {
        let now = datetime!(2026-12-12 17:00 UTC);
        assert_eq!(month_start(now), datetime!(2026-12-01 0:00 UTC));
        assert_eq!(next_month_start(now), datetime!(2027-01-01 0:00 UTC));
    }

    #[test]
    fn an_old_period_has_a_fresh_allowance() {
        let now = datetime!(2026-12-12 17:00 UTC);
        let b = balance_of(1000, datetime!(2026-11-01 0:00 UTC), 900, 50, now);
        assert_eq!(b.used_millicredits, 0);
        assert_eq!(b.remaining_millicredits, 1050);
        let b = balance_of(1000, datetime!(2026-12-01 0:00 UTC), 1000, -3, now);
        assert_eq!(b.remaining_millicredits, -3);
    }
}

/// A member's model choices; `None` means the server's default.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelPrefs {
    pub agent: Option<String>,
    pub quick: Option<String>,
    pub image: Option<String>,
}

impl Ai<'_> {
    pub async fn model_prefs(&self, user_id: Uuid) -> DbResult<ModelPrefs> {
        Ok(sqlx::query_as!(
            ModelPrefs,
            r#"SELECT agent_model AS agent, quick_model AS quick, image_model AS image
               FROM user_ai_models WHERE user_id = $1"#,
            user_id
        )
        .fetch_optional(self.pool)
        .await?
        .unwrap_or_default())
    }

    pub async fn set_model_prefs(&self, user_id: Uuid, prefs: &ModelPrefs) -> DbResult<()> {
        sqlx::query!(
            "INSERT INTO user_ai_models (user_id, agent_model, quick_model, image_model)
             VALUES ($1, $2, $3, $4)
             ON CONFLICT (user_id) DO UPDATE
             SET agent_model = excluded.agent_model, quick_model = excluded.quick_model,
                 image_model = excluded.image_model, updated_at = now()",
            user_id,
            prefs.agent,
            prefs.quick,
            prefs.image
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }
}
