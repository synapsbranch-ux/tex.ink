//! Customer support: conversations (tickets) with their messages, notes
//! operators keep on customers, and read-only "view as" sessions.

use serde::Serialize;
use sqlx::PgPool;
use texink_contracts::new_id;
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::DbResult;
use crate::admin::Page;

/// How long a list preview of the last message is.
const PREVIEW_CHARS: i32 = 160;

/// A conversation in the console's lists.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SupportTicket {
    pub id: Uuid,
    pub number: i64,
    pub user_id: Option<Uuid>,
    pub email: String,
    pub name: Option<String>,
    pub subject: String,
    /// `open` (waiting on us), `pending` (waiting on the customer), `closed`.
    pub status: String,
    /// `low`, `normal`, `high` or `urgent`.
    pub priority: String,
    /// `app` or `email`.
    pub channel: String,
    /// `question`, `bug`, `feature` (a feature request) or `billing`.
    pub category: String,
    pub assignee_id: Option<Uuid>,
    pub assignee_email: Option<String>,
    pub messages: i64,
    /// The last message that is not an internal note, shortened.
    pub preview: String,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub last_customer_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub last_admin_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub closed_at: Option<OffsetDateTime>,
}

/// One message of a conversation.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SupportMessage {
    pub id: Uuid,
    /// `customer`, `admin` or `internal` (operators only).
    pub kind: String,
    pub author_id: Option<Uuid>,
    pub author_name: Option<String>,
    pub body: String,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
}

/// A conversation as its customer sees it.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct MyTicket {
    pub id: Uuid,
    pub number: i64,
    pub subject: String,
    /// `open`, `pending` (we answered) or `closed`.
    pub status: String,
    /// We answered and the customer has not read it yet.
    pub unread: bool,
    pub preview: String,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: OffsetDateTime,
}

/// Counts for the console's inbox tabs and the Today page.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SupportCounts {
    pub open: i64,
    pub pending: i64,
    pub closed: i64,
    pub unassigned: i64,
    pub mine: i64,
    /// When the longest-waiting open conversation last heard from its
    /// customer.
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub oldest_waiting: Option<OffsetDateTime>,
}

/// A note an operator keeps on a customer.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct CustomerNote {
    pub id: Uuid,
    pub user_id: Option<Uuid>,
    pub workspace_id: Option<Uuid>,
    pub author_id: Option<Uuid>,
    pub author_email: Option<String>,
    pub body: String,
    pub pinned: bool,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub updated_at: OffsetDateTime,
}

/// A read-only session an operator opened as a customer.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ViewSession {
    pub id: Uuid,
    pub admin_id: Uuid,
    pub admin_email: Option<String>,
    pub user_id: Uuid,
    pub reason: String,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub expires_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub ended_at: Option<OffsetDateTime>,
}

/// A live view session found by its token.
#[derive(Debug, Clone)]
pub struct LiveView {
    pub id: Uuid,
    pub admin_id: Uuid,
    pub user_id: Uuid,
    pub expires_at: OffsetDateTime,
}

pub struct NewTicket<'a> {
    pub user_id: Option<Uuid>,
    pub email: &'a str,
    pub name: Option<&'a str>,
    pub subject: &'a str,
    pub channel: &'a str,
    /// `question`, `bug`, `feature` or `billing`.
    pub category: &'a str,
    pub context: serde_json::Value,
    pub body: &'a str,
    /// The inbound email, for email conversations.
    pub email_id: Option<&'a str>,
}

/// Filters for the console's inbox.
#[derive(Debug, Clone, Default)]
pub struct TicketFilter {
    /// `open`, `pending`, `closed`; `None` for all.
    pub status: Option<String>,
    pub q: Option<String>,
    /// Only this operator's conversations.
    pub assignee: Option<Uuid>,
    /// Only conversations nobody took.
    pub unassigned: bool,
    pub user_id: Option<Uuid>,
    /// Only this category (`feature` for feature requests).
    pub category: Option<String>,
}

/// Changes to a conversation; `None` leaves a field alone.
#[derive(Debug, Clone, Default)]
pub struct TicketChange {
    pub status: Option<String>,
    pub priority: Option<String>,
    /// `Some(None)` takes the conversation off whoever had it.
    pub assignee: Option<Option<Uuid>>,
    pub category: Option<String>,
}

pub struct Support<'a> {
    pub(crate) pool: &'a PgPool,
}

impl Support<'_> {
    // --- conversations ------------------------------------------------------------

    /// Opens a conversation with its first message. Returns its id and
    /// number, or `None` when this inbound email was already filed.
    pub async fn create_ticket(&self, t: NewTicket<'_>) -> DbResult<Option<(Uuid, i64)>> {
        let mut tx = self.pool.begin().await?;
        if let Some(email_id) = t.email_id {
            let seen = sqlx::query_scalar!(
                r#"SELECT EXISTS (SELECT 1 FROM support_messages WHERE email_id = $1) AS "seen!""#,
                email_id
            )
            .fetch_one(&mut *tx)
            .await?;
            if seen {
                return Ok(None);
            }
        }
        let id = new_id();
        let number = sqlx::query_scalar!(
            "INSERT INTO support_tickets (id, user_id, email, name, subject, channel, context, category)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
             RETURNING number",
            id,
            t.user_id,
            t.email,
            t.name,
            t.subject,
            t.channel,
            t.context,
            t.category
        )
        .fetch_one(&mut *tx)
        .await?;
        sqlx::query!(
            "INSERT INTO support_messages (id, ticket_id, kind, author_id, body, email_id)
             VALUES ($1, $2, 'customer', $3, $4, $5)",
            new_id(),
            id,
            t.user_id,
            t.body,
            t.email_id
        )
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(Some((id, number)))
    }

    /// Adds a message and moves the conversation along: a customer message
    /// reopens it, an answer waits on the customer (or `status` when
    /// given), a note changes nothing. `None` when the inbound email was
    /// already filed.
    pub async fn add_message(
        &self,
        ticket: Uuid,
        kind: &str,
        author_id: Option<Uuid>,
        body: &str,
        email_id: Option<&str>,
        status: Option<&str>,
    ) -> DbResult<Option<Uuid>> {
        let mut tx = self.pool.begin().await?;
        let id = new_id();
        let inserted = sqlx::query!(
            "INSERT INTO support_messages (id, ticket_id, kind, author_id, body, email_id)
             VALUES ($1, $2, $3, $4, $5, $6)
             ON CONFLICT (email_id) DO NOTHING",
            id,
            ticket,
            kind,
            author_id,
            body,
            email_id
        )
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if inserted == 0 {
            return Ok(None);
        }
        match kind {
            "customer" => {
                sqlx::query!(
                    "UPDATE support_tickets
                     SET status = 'open', closed_at = NULL, last_customer_at = now(),
                         updated_at = now()
                     WHERE id = $1",
                    ticket
                )
                .execute(&mut *tx)
                .await?;
            }
            "admin" => {
                let status = status.unwrap_or("pending");
                sqlx::query!(
                    "UPDATE support_tickets
                     SET status = $2,
                         closed_at = CASE WHEN $2 = 'closed' THEN now() END,
                         last_admin_at = now(), customer_unread = true, updated_at = now()
                     WHERE id = $1",
                    ticket,
                    status
                )
                .execute(&mut *tx)
                .await?;
            }
            _ => {
                sqlx::query!(
                    "UPDATE support_tickets SET updated_at = now() WHERE id = $1",
                    ticket
                )
                .execute(&mut *tx)
                .await?;
            }
        }
        tx.commit().await?;
        Ok(Some(id))
    }

    /// Changes status, priority or assignee. False when there is no such
    /// conversation.
    pub async fn change_ticket(&self, id: Uuid, c: &TicketChange) -> DbResult<bool> {
        let set_assignee = c.assignee.is_some();
        let assignee = c.assignee.flatten();
        let done = sqlx::query!(
            "UPDATE support_tickets SET
                status = COALESCE($2, status),
                closed_at = CASE
                    WHEN $2 = 'closed' THEN COALESCE(closed_at, now())
                    WHEN $2 IS NULL THEN closed_at
                    ELSE NULL END,
                priority = COALESCE($3, priority),
                assignee_id = CASE WHEN $4 THEN $5 ELSE assignee_id END,
                category = COALESCE($6, category),
                updated_at = now()
             WHERE id = $1",
            id,
            c.status,
            c.priority,
            set_assignee,
            assignee,
            c.category
        )
        .execute(self.pool)
        .await?
        .rows_affected();
        Ok(done > 0)
    }

    pub async fn list(
        &self,
        f: &TicketFilter,
        limit: i64,
        offset: i64,
    ) -> DbResult<Page<SupportTicket>> {
        let q =
            f.q.as_deref()
                .map(str::trim)
                .filter(|q| !q.is_empty())
                .map(|q| format!("%{}%", q.replace('%', "\\%").replace('_', "\\_")));
        let number =
            f.q.as_deref()
                .and_then(|q| q.trim().trim_start_matches('#').parse::<i64>().ok());
        let rows = sqlx::query!(
            r#"SELECT t.id, t.number, t.user_id, t.email, t.name, t.subject, t.status, t.priority,
                      t.channel, t.category, t.assignee_id, a.email AS "assignee_email?",
                      t.created_at, t.updated_at, t.last_customer_at, t.last_admin_at, t.closed_at,
                      (SELECT count(*) FROM support_messages m
                        WHERE m.ticket_id = t.id AND m.kind <> 'internal') AS "messages!",
                      COALESCE((SELECT left(m.body, $7) FROM support_messages m
                        WHERE m.ticket_id = t.id AND m.kind <> 'internal'
                        ORDER BY m.created_at DESC LIMIT 1), '') AS "preview!",
                      count(*) OVER () AS "total!"
               FROM support_tickets t
               LEFT JOIN users a ON a.id = t.assignee_id
               WHERE ($1::text IS NULL OR t.status = $1)
                 AND ($2::text IS NULL OR t.subject ILIKE $2 OR t.email ILIKE $2
                      OR t.name ILIKE $2 OR t.number = $8
                      OR EXISTS (SELECT 1 FROM support_messages m
                                 WHERE m.ticket_id = t.id AND m.body ILIKE $2))
                 AND ($3::uuid IS NULL OR t.assignee_id = $3)
                 AND (NOT $4 OR t.assignee_id IS NULL)
                 AND ($5::uuid IS NULL OR t.user_id = $5)
                 AND ($10::text IS NULL OR t.category = $10)
               ORDER BY
                 CASE t.priority WHEN 'urgent' THEN 0 WHEN 'high' THEN 1 ELSE 2 END
                   * CASE WHEN t.status = 'open' THEN 1 ELSE 0 END,
                 CASE WHEN t.status = 'open' THEN t.last_customer_at END ASC NULLS LAST,
                 t.updated_at DESC
               LIMIT $6 OFFSET $9"#,
            f.status,
            q,
            f.assignee,
            f.unassigned,
            f.user_id,
            limit,
            PREVIEW_CHARS,
            number,
            offset,
            f.category
        )
        .fetch_all(self.pool)
        .await?;
        let total = rows.first().map_or(0, |r| r.total);
        let items = rows
            .into_iter()
            .map(|r| SupportTicket {
                id: r.id,
                number: r.number,
                user_id: r.user_id,
                email: r.email,
                name: r.name,
                subject: r.subject,
                status: r.status,
                priority: r.priority,
                channel: r.channel,
                category: r.category,
                assignee_id: r.assignee_id,
                assignee_email: r.assignee_email,
                messages: r.messages,
                preview: r.preview,
                created_at: r.created_at,
                updated_at: r.updated_at,
                last_customer_at: r.last_customer_at,
                last_admin_at: r.last_admin_at,
                closed_at: r.closed_at,
            })
            .collect();
        Ok(Page { total, items })
    }

    /// One conversation, with where the customer was when they asked.
    pub async fn ticket(&self, id: Uuid) -> DbResult<Option<(SupportTicket, serde_json::Value)>> {
        let row = sqlx::query!(
            r#"SELECT t.id AS "id!", t.number AS "number!", t.user_id, t.email AS "email!", t.name,
                      t.subject AS "subject!", t.status AS "status!", t.priority AS "priority!",
                      t.channel AS "channel!", t.category AS "category!", t.assignee_id,
                      a.email AS "assignee_email?", t.context AS "context!",
                      t.created_at AS "created_at!", t.updated_at AS "updated_at!",
                      t.last_customer_at AS "last_customer_at!", t.last_admin_at, t.closed_at,
                      (SELECT count(*) FROM support_messages m
                        WHERE m.ticket_id = t.id AND m.kind <> 'internal') AS "messages!"
               FROM support_tickets t
               LEFT JOIN users a ON a.id = t.assignee_id
               WHERE t.id = $1"#,
            id
        )
        .fetch_optional(self.pool)
        .await?;
        Ok(row.map(|r| {
            (
                SupportTicket {
                    id: r.id,
                    number: r.number,
                    user_id: r.user_id,
                    email: r.email,
                    name: r.name,
                    subject: r.subject,
                    status: r.status,
                    priority: r.priority,
                    channel: r.channel,
                    category: r.category,
                    assignee_id: r.assignee_id,
                    assignee_email: r.assignee_email,
                    messages: r.messages,
                    preview: String::new(),
                    created_at: r.created_at,
                    updated_at: r.updated_at,
                    last_customer_at: r.last_customer_at,
                    last_admin_at: r.last_admin_at,
                    closed_at: r.closed_at,
                },
                r.context,
            )
        }))
    }

    /// The conversation with this number, for an email reply that quotes
    /// it: (id, customer email).
    pub async fn by_number(&self, number: i64) -> DbResult<Option<(Uuid, String)>> {
        Ok(sqlx::query!(
            "SELECT id, email FROM support_tickets WHERE number = $1",
            number
        )
        .fetch_optional(self.pool)
        .await?
        .map(|r| (r.id, r.email)))
    }

    /// Messages in order; internal notes only when asked.
    pub async fn messages(&self, ticket: Uuid, internal: bool) -> DbResult<Vec<SupportMessage>> {
        let rows = sqlx::query!(
            r#"SELECT m.id, m.kind, m.author_id, m.body, m.created_at,
                      COALESCE(NULLIF(u.display_name, ''), u.email) AS "author_name?"
               FROM support_messages m
               LEFT JOIN users u ON u.id = m.author_id
               WHERE m.ticket_id = $1 AND ($2 OR m.kind <> 'internal')
               ORDER BY m.created_at, m.id"#,
            ticket,
            internal
        )
        .fetch_all(self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| SupportMessage {
                id: r.id,
                kind: r.kind,
                author_id: r.author_id,
                author_name: r.author_name,
                body: r.body,
                created_at: r.created_at,
            })
            .collect())
    }

    pub async fn counts(&self, me: Uuid) -> DbResult<SupportCounts> {
        let r = sqlx::query!(
            r#"SELECT
                 count(*) FILTER (WHERE status = 'open') AS "open!",
                 count(*) FILTER (WHERE status = 'pending') AS "pending!",
                 count(*) FILTER (WHERE status = 'closed') AS "closed!",
                 count(*) FILTER (WHERE status = 'open' AND assignee_id IS NULL) AS "unassigned!",
                 count(*) FILTER (WHERE status <> 'closed' AND assignee_id = $1) AS "mine!",
                 min(last_customer_at) FILTER (WHERE status = 'open') AS oldest_waiting
               FROM support_tickets"#,
            me
        )
        .fetch_one(self.pool)
        .await?;
        Ok(SupportCounts {
            open: r.open,
            pending: r.pending,
            closed: r.closed,
            unassigned: r.unassigned,
            mine: r.mine,
            oldest_waiting: r.oldest_waiting,
        })
    }

    /// Conversations this person opened in the last day (a flood guard).
    pub async fn opened_today(&self, user: Uuid) -> DbResult<i64> {
        Ok(sqlx::query_scalar!(
            r#"SELECT count(*) AS "n!" FROM support_tickets
               WHERE user_id = $1 AND created_at > now() - interval '1 day'"#,
            user
        )
        .fetch_one(self.pool)
        .await?)
    }

    // --- the customer's side --------------------------------------------------------

    pub async fn mine(&self, user: Uuid) -> DbResult<Vec<MyTicket>> {
        let rows = sqlx::query!(
            r#"SELECT t.id, t.number, t.subject, t.status, t.customer_unread, t.created_at,
                      t.updated_at,
                      COALESCE((SELECT left(m.body, $2) FROM support_messages m
                        WHERE m.ticket_id = t.id AND m.kind <> 'internal'
                        ORDER BY m.created_at DESC LIMIT 1), '') AS "preview!"
               FROM support_tickets t
               WHERE t.user_id = $1
               ORDER BY t.updated_at DESC
               LIMIT 200"#,
            user,
            PREVIEW_CHARS
        )
        .fetch_all(self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| MyTicket {
                id: r.id,
                number: r.number,
                subject: r.subject,
                status: r.status,
                unread: r.customer_unread,
                preview: r.preview,
                created_at: r.created_at,
                updated_at: r.updated_at,
            })
            .collect())
    }

    /// One of this person's conversations.
    pub async fn my_ticket(&self, user: Uuid, id: Uuid) -> DbResult<Option<MyTicket>> {
        Ok(self.mine(user).await?.into_iter().find(|t| t.id == id))
    }

    pub async fn mark_read(&self, user: Uuid, id: Uuid) -> DbResult<()> {
        sqlx::query!(
            "UPDATE support_tickets SET customer_unread = false WHERE id = $1 AND user_id = $2",
            id,
            user
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Answers this person has not read yet.
    pub async fn unread(&self, user: Uuid) -> DbResult<i64> {
        Ok(sqlx::query_scalar!(
            r#"SELECT count(*) AS "n!" FROM support_tickets WHERE user_id = $1 AND customer_unread"#,
            user
        )
        .fetch_one(self.pool)
        .await?)
    }

    // --- notes on customers -----------------------------------------------------------

    pub async fn notes(
        &self,
        user: Option<Uuid>,
        workspace: Option<Uuid>,
    ) -> DbResult<Vec<CustomerNote>> {
        let rows = sqlx::query!(
            r#"SELECT n.id, n.user_id, n.workspace_id, n.author_id, a.email AS "author_email?",
                      n.body, n.pinned, n.created_at, n.updated_at
               FROM customer_notes n
               LEFT JOIN users a ON a.id = n.author_id
               WHERE ($1::uuid IS NOT NULL AND n.user_id = $1)
                  OR ($2::uuid IS NOT NULL AND n.workspace_id = $2)
               ORDER BY n.pinned DESC, n.created_at DESC
               LIMIT 500"#,
            user,
            workspace
        )
        .fetch_all(self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| CustomerNote {
                id: r.id,
                user_id: r.user_id,
                workspace_id: r.workspace_id,
                author_id: r.author_id,
                author_email: r.author_email,
                body: r.body,
                pinned: r.pinned,
                created_at: r.created_at,
                updated_at: r.updated_at,
            })
            .collect())
    }

    pub async fn add_note(
        &self,
        user: Option<Uuid>,
        workspace: Option<Uuid>,
        author: Uuid,
        body: &str,
        pinned: bool,
    ) -> DbResult<Uuid> {
        let id = new_id();
        sqlx::query!(
            "INSERT INTO customer_notes (id, user_id, workspace_id, author_id, body, pinned)
             VALUES ($1, $2, $3, $4, $5, $6)",
            id,
            user,
            workspace,
            author,
            body,
            pinned
        )
        .execute(self.pool)
        .await?;
        Ok(id)
    }

    /// The note's subject, for the audit log: (user, workspace).
    pub async fn note_subject(&self, id: Uuid) -> DbResult<Option<(Option<Uuid>, Option<Uuid>)>> {
        Ok(sqlx::query!(
            "SELECT user_id, workspace_id FROM customer_notes WHERE id = $1",
            id
        )
        .fetch_optional(self.pool)
        .await?
        .map(|r| (r.user_id, r.workspace_id)))
    }

    pub async fn change_note(
        &self,
        id: Uuid,
        body: Option<&str>,
        pinned: Option<bool>,
    ) -> DbResult<bool> {
        Ok(sqlx::query!(
            "UPDATE customer_notes
             SET body = COALESCE($2, body), pinned = COALESCE($3, pinned), updated_at = now()
             WHERE id = $1",
            id,
            body,
            pinned
        )
        .execute(self.pool)
        .await?
        .rows_affected()
            > 0)
    }

    pub async fn delete_note(&self, id: Uuid) -> DbResult<bool> {
        Ok(sqlx::query!("DELETE FROM customer_notes WHERE id = $1", id)
            .execute(self.pool)
            .await?
            .rows_affected()
            > 0)
    }

    // --- view as ------------------------------------------------------------------------

    pub async fn start_view(
        &self,
        admin: Uuid,
        user: Uuid,
        token_hash: &[u8],
        reason: &str,
        expires_at: OffsetDateTime,
    ) -> DbResult<Uuid> {
        let id = new_id();
        sqlx::query!(
            "INSERT INTO admin_view_sessions (id, admin_id, user_id, token_hash, reason, expires_at)
             VALUES ($1, $2, $3, $4, $5, $6)",
            id,
            admin,
            user,
            token_hash,
            reason,
            expires_at
        )
        .execute(self.pool)
        .await?;
        Ok(id)
    }

    /// The session for this token while it lasts.
    pub async fn live_view(&self, token_hash: &[u8]) -> DbResult<Option<LiveView>> {
        Ok(sqlx::query!(
            "SELECT id, admin_id, user_id, expires_at FROM admin_view_sessions
             WHERE token_hash = $1 AND ended_at IS NULL AND expires_at > now()",
            token_hash
        )
        .fetch_optional(self.pool)
        .await?
        .map(|r| LiveView {
            id: r.id,
            admin_id: r.admin_id,
            user_id: r.user_id,
            expires_at: r.expires_at,
        }))
    }

    pub async fn end_view(&self, id: Uuid) -> DbResult<()> {
        sqlx::query!(
            "UPDATE admin_view_sessions SET ended_at = now() WHERE id = $1 AND ended_at IS NULL",
            id
        )
        .execute(self.pool)
        .await?;
        Ok(())
    }

    /// Recent view sessions of one customer.
    pub async fn views_of(&self, user: Uuid) -> DbResult<Vec<ViewSession>> {
        let rows = sqlx::query!(
            r#"SELECT v.id, v.admin_id, a.email AS "admin_email?", v.user_id, v.reason,
                      v.created_at, v.expires_at, v.ended_at
               FROM admin_view_sessions v
               LEFT JOIN users a ON a.id = v.admin_id
               WHERE v.user_id = $1
               ORDER BY v.created_at DESC
               LIMIT 50"#,
            user
        )
        .fetch_all(self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|r| ViewSession {
                id: r.id,
                admin_id: r.admin_id,
                admin_email: r.admin_email,
                user_id: r.user_id,
                reason: r.reason,
                created_at: r.created_at,
                expires_at: r.expires_at,
                ended_at: r.ended_at,
            })
            .collect())
    }
}
