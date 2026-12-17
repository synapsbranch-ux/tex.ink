//! Notifications, their per-member preferences, and system banners.
//! New ones are announced on [`USER_EVENTS_CHANNEL`] so open tabs update.

use serde::Serialize;
use serde_json::Value;
use sqlx::PgPool;
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{DbError, DbResult};

/// `{"user_id": "..." | null, "event": {...}}`; a null user means everyone.
pub const USER_EVENTS_CHANNEL: &str = "texink_user_events";
/// Unread counts stop here (shown as "99+").
pub const UNREAD_CAP: i64 = 100;
/// Notifications kept per member; older ones go when new ones arrive.
pub const KEEP: i64 = 500;

/// What a notification is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = NotificationKind)]
pub enum Kind {
    Invitation,
    Mention,
    Assigned,
    Suggestion,
    Transfer,
    Role,
    Billing,
    /// Printed-copy orders: paid, shipped, refunded.
    Print,
    /// Support answered the member's question.
    Support,
}

impl Kind {
    pub const ALL: [Kind; 9] = [
        Kind::Invitation,
        Kind::Mention,
        Kind::Assigned,
        Kind::Suggestion,
        Kind::Transfer,
        Kind::Role,
        Kind::Billing,
        Kind::Print,
        Kind::Support,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Invitation => "invitation",
            Kind::Mention => "mention",
            Kind::Assigned => "assigned",
            Kind::Suggestion => "suggestion",
            Kind::Transfer => "transfer",
            Kind::Role => "role",
            Kind::Billing => "billing",
            Kind::Print => "print",
            Kind::Support => "support",
        }
    }

    pub fn parse(value: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.as_str() == value)
    }

    /// (in app, email) when the member has not chosen.
    pub fn defaults(self) -> (bool, bool) {
        match self {
            Kind::Mention | Kind::Assigned | Kind::Transfer | Kind::Billing | Kind::Print => {
                (true, true)
            }
            // Support answers are always emailed by the support desk itself.
            Kind::Invitation | Kind::Suggestion | Kind::Role | Kind::Support => (true, false),
        }
    }
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Notification {
    pub id: Uuid,
    pub kind: Kind,
    pub project_id: Option<Uuid>,
    pub actor_id: Option<Uuid>,
    pub actor_name: Option<String>,
    pub title: String,
    pub body: String,
    /// A path in the web app.
    pub url: String,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub read_at: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
#[schema(as = NotificationPref)]
pub struct Pref {
    pub kind: Kind,
    pub in_app: bool,
    pub email: bool,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Banner {
    pub id: Uuid,
    pub message: String,
    /// `info`, `warning` or `critical`.
    pub level: String,
    pub link_url: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub starts_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub ends_at: Option<OffsetDateTime>,
}

/// A notification to create.
pub struct New<'a> {
    pub user_id: Uuid,
    pub kind: Kind,
    pub project_id: Option<Uuid>,
    pub actor_id: Option<Uuid>,
    pub title: &'a str,
    pub body: &'a str,
    pub url: &'a str,
}

/// One member's pending digest.
#[derive(Debug, Clone)]
pub struct Digest {
    pub user_id: Uuid,
    pub email: String,
    pub name: String,
    pub items: Vec<Notification>,
}

struct Row {
    id: Uuid,
    kind: String,
    project_id: Option<Uuid>,
    actor_id: Option<Uuid>,
    actor_name: Option<String>,
    title: String,
    body: String,
    url: String,
    created_at: OffsetDateTime,
    read_at: Option<OffsetDateTime>,
}

impl From<Row> for Notification {
    fn from(r: Row) -> Self {
        Notification {
            id: r.id,
            kind: Kind::parse(&r.kind).unwrap_or(Kind::Mention),
            project_id: r.project_id,
            actor_id: r.actor_id,
            actor_name: r.actor_name,
            title: r.title,
            body: r.body,
            url: r.url,
            created_at: r.created_at,
            read_at: r.read_at,
        }
    }
}

fn cut(text: &str, max: usize) -> String {
    let flat: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        flat
    } else {
        let mut out: String = flat.chars().take(max - 1).collect();
        out.push('…');
        out
    }
}

pub struct Notifications<'a> {
    pub(crate) pool: &'a PgPool,
}

impl Notifications<'_> {
    /// Creates a notification as the member's preferences say (nothing when
    /// both are off) and announces it. Returns its id.
    pub async fn create(&self, new: New<'_>) -> DbResult<Option<Uuid>> {
        let pref = self.pref(new.user_id, new.kind).await?;
        if !pref.in_app && !pref.email {
            return Ok(None);
        }
        let id = Uuid::now_v7();
        let title = cut(new.title, 300);
        let body = cut(new.body, 1000);
        let url = if new.url.starts_with('/') && new.url.len() <= 500 {
            new.url
        } else {
            ""
        };
        let mut tx = self.pool.begin().await?;
        sqlx::query!(
            "INSERT INTO notifications
                 (id, user_id, kind, project_id, actor_id, title, body, url, in_app, email_state)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
            id,
            new.user_id,
            new.kind.as_str(),
            new.project_id,
            new.actor_id,
            title,
            body,
            url,
            pref.in_app,
            if pref.email { "pending" } else { "none" }
        )
        .execute(&mut *tx)
        .await?;
        // Keep the newest KEEP.
        sqlx::query!(
            "DELETE FROM notifications WHERE user_id = $1 AND id IN (
                 SELECT id FROM notifications WHERE user_id = $1
                 ORDER BY created_at DESC OFFSET $2)",
            new.user_id,
            KEEP
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        if pref.in_app {
            self.announce(
                Some(new.user_id),
                &serde_json::json!({ "type": "notification", "id": id }),
            )
            .await?;
        }
        Ok(Some(id))
    }

    /// Tells the member's open tabs (or everyone's, for `None`).
    pub async fn announce(&self, user_id: Option<Uuid>, event: &Value) -> DbResult<()> {
        let payload = serde_json::json!({ "user_id": user_id, "event": event }).to_string();
        sqlx::query!("SELECT pg_notify($1, $2)", USER_EVENTS_CHANNEL, payload)
            .execute(self.pool)
            .await?;
        Ok(())
    }

    /// Newest first, before `before` (an id from the previous page).
    pub async fn list(
        &self,
        user_id: Uuid,
        before: Option<Uuid>,
        limit: i64,
    ) -> DbResult<Vec<Notification>> {
        let rows = sqlx::query_as!(
            Row,
            r#"SELECT n.id, n.kind, n.project_id, n.actor_id, u.display_name AS "actor_name?",
                      n.title, n.body, n.url, n.created_at, n.read_at
               FROM notifications n LEFT JOIN users u ON u.id = n.actor_id
               WHERE n.user_id = $1 AND n.in_app
                 AND ($2::uuid IS NULL OR (n.created_at, n.id) <
                      (SELECT created_at, id FROM notifications WHERE id = $2 AND user_id = $1))
               ORDER BY n.created_at DESC, n.id DESC LIMIT $3"#,
            user_id,
            before,
            limit.clamp(1, 100)
        )
        .fetch_all(self.pool)
        .await?;
        Ok(rows.into_iter().map(Notification::from).collect())
    }

    pub async fn unread(&self, user_id: Uuid) -> DbResult<i64> {
        Ok(sqlx::query_scalar!(
            r#"SELECT count(*) AS "n!" FROM (
                   SELECT 1 FROM notifications
                   WHERE user_id = $1 AND in_app AND read_at IS NULL LIMIT $2) t"#,
            user_id,
            UNREAD_CAP
        )
        .fetch_one(self.pool)
        .await?)
    }

    /// Marks some (or, with `None`, all) of the member's notifications read.
    pub async fn mark_read(&self, user_id: Uuid, ids: Option<&[Uuid]>) -> DbResult<u64> {
        let done = match ids {
            Some(ids) => sqlx::query!(
                "UPDATE notifications SET read_at = now()
                 WHERE user_id = $1 AND id = ANY($2) AND read_at IS NULL",
                user_id,
                ids
            )
            .execute(self.pool)
            .await?
            .rows_affected(),
            None => sqlx::query!(
                "UPDATE notifications SET read_at = now() WHERE user_id = $1 AND read_at IS NULL",
                user_id
            )
            .execute(self.pool)
            .await?
            .rows_affected(),
        };
        if done > 0 {
            self.announce(
                Some(user_id),
                &serde_json::json!({ "type": "notification_read" }),
            )
            .await?;
        }
        Ok(done)
    }

    async fn pref(&self, user_id: Uuid, kind: Kind) -> DbResult<Pref> {
        let row = sqlx::query!(
            "SELECT in_app, email FROM notification_prefs WHERE user_id = $1 AND kind = $2",
            user_id,
            kind.as_str()
        )
        .fetch_optional(self.pool)
        .await?;
        let (in_app, email) = row.map_or(kind.defaults(), |r| (r.in_app, r.email));
        Ok(Pref {
            kind,
            in_app,
            email,
        })
    }

    pub async fn prefs(&self, user_id: Uuid) -> DbResult<Vec<Pref>> {
        let mut out = Vec::new();
        for kind in Kind::ALL {
            out.push(self.pref(user_id, kind).await?);
        }
        Ok(out)
    }

    pub async fn set_prefs(&self, user_id: Uuid, prefs: &[Pref]) -> DbResult<()> {
        let mut tx = self.pool.begin().await?;
        for p in prefs {
            sqlx::query!(
                "INSERT INTO notification_prefs (user_id, kind, in_app, email) VALUES ($1, $2, $3, $4)
                 ON CONFLICT (user_id, kind) DO UPDATE SET in_app = excluded.in_app, email = excluded.email",
                user_id,
                p.kind.as_str(),
                p.in_app,
                p.email
            )
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }

    /// Takes the digests that are due: unread notifications waiting for an
    /// email for at least `delay_secs`, per member with a verified address.
    /// Read ones are marked skipped; the returned ones are marked sent.
    pub async fn take_digests(&self, delay_secs: i64, max_users: i64) -> DbResult<Vec<Digest>> {
        let mut tx = self.pool.begin().await?;
        sqlx::query!(
            "UPDATE notifications SET email_state = 'skipped'
             WHERE email_state = 'pending' AND read_at IS NOT NULL"
        )
        .execute(&mut *tx)
        .await?;
        let users = sqlx::query!(
            r#"SELECT DISTINCT n.user_id, u.email, u.email_verified, u.display_name
               FROM notifications n JOIN users u ON u.id = n.user_id
               WHERE n.email_state = 'pending'
                 AND n.created_at < now() - make_interval(secs => $1::bigint::double precision)
               LIMIT $2"#,
            delay_secs,
            max_users
        )
        .fetch_all(&mut *tx)
        .await?;
        let mut out = Vec::new();
        for u in users {
            let rows = sqlx::query_as!(
                Row,
                r#"UPDATE notifications n SET email_state = 'sent'
                   FROM notifications n2 LEFT JOIN users a ON a.id = n2.actor_id
                   WHERE n.id = n2.id AND n.user_id = $1 AND n.email_state = 'pending'
                   RETURNING n.id, n.kind, n.project_id, n.actor_id, a.display_name AS "actor_name?",
                             n.title, n.body, n.url, n.created_at, n.read_at"#,
                u.user_id
            )
            .fetch_all(&mut *tx)
            .await?;
            if u.email_verified && !rows.is_empty() {
                let mut items: Vec<Notification> =
                    rows.into_iter().map(Notification::from).collect();
                items.sort_by_key(|n| n.created_at);
                out.push(Digest {
                    user_id: u.user_id,
                    email: u.email,
                    name: u.display_name,
                    items,
                });
            }
        }
        tx.commit().await?;
        Ok(out)
    }

    /// Puts digests back when the email could not be sent.
    pub async fn digest_failed(&self, ids: &[Uuid]) -> DbResult<()> {
        sqlx::query!(
            "UPDATE notifications SET email_state = 'pending' WHERE id = ANY($1)",
            ids
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Banners showing now.
    pub async fn banners(&self) -> DbResult<Vec<Banner>> {
        Ok(sqlx::query_as!(
            Banner,
            "SELECT id, message, level, link_url, starts_at, ends_at FROM system_banners
             WHERE starts_at <= now() AND (ends_at IS NULL OR ends_at > now())
             ORDER BY created_at DESC LIMIT 5"
        )
        .fetch_all(self.pool)
        .await?)
    }

    /// Publishes a banner and shows it in every open session.
    pub async fn publish_banner(
        &self,
        message: &str,
        level: &str,
        link_url: Option<&str>,
        ends_at: Option<OffsetDateTime>,
        created_by: &str,
    ) -> DbResult<Uuid> {
        if !matches!(level, "info" | "warning" | "critical") {
            return Err(DbError::Conflict("level is info, warning or critical"));
        }
        let id = Uuid::now_v7();
        sqlx::query!(
            "INSERT INTO system_banners (id, message, level, link_url, ends_at, created_by)
             VALUES ($1, $2, $3, $4, $5, $6)",
            id,
            message,
            level,
            link_url,
            ends_at,
            created_by
        )
        .execute(self.pool)
        .await?;
        self.announce(None, &serde_json::json!({ "type": "banner" }))
            .await?;
        Ok(id)
    }

    /// Ends every banner showing now.
    pub async fn clear_banners(&self) -> DbResult<u64> {
        let n = sqlx::query!(
            "UPDATE system_banners SET ends_at = now() WHERE ends_at IS NULL OR ends_at > now()"
        )
        .execute(self.pool)
        .await?
        .rows_affected();
        self.announce(None, &serde_json::json!({ "type": "banner" }))
            .await?;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cut_flattens_and_shortens() {
        assert_eq!(cut("a\n\n b", 10), "a b");
        assert_eq!(cut("abcdefghij", 5), "abcd…");
    }
}
