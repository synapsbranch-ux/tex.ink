//! Notifications from API handlers, and the fan-out of user events to the
//! open `/me/events` streams of this server.
//!
//! A notification never fails the request that caused it: errors are logged.

use std::sync::Arc;

use texink_db::notifications::{Kind, New};
use tokio::sync::broadcast;
use uuid::Uuid;

use crate::ApiContext;

/// One event for one member's tabs, or for everyone (`user_id: None`).
#[derive(Debug, Clone)]
pub struct UserEvent {
    pub user_id: Option<Uuid>,
    /// Serialized JSON with a `type` field.
    pub json: Arc<str>,
}

/// The user events of this server. Cheap to clone.
#[derive(Clone)]
pub struct UserEvents {
    tx: broadcast::Sender<UserEvent>,
}

impl Default for UserEvents {
    fn default() -> Self {
        Self::new()
    }
}

impl UserEvents {
    pub fn new() -> Self {
        let (tx, _) = broadcast::channel(1024);
        Self { tx }
    }

    pub fn send(&self, event: UserEvent) {
        let _ = self.tx.send(event);
    }

    pub fn subscribe(&self) -> broadcast::Receiver<UserEvent> {
        self.tx.subscribe()
    }
}

/// What a handler says happened.
pub struct Notice<'a> {
    pub to: Uuid,
    pub kind: Kind,
    pub project_id: Option<Uuid>,
    pub actor_id: Uuid,
    pub title: String,
    pub body: &'a str,
    pub url: String,
}

/// Creates the notification unless it would tell people about their own
/// action. Never fails.
pub async fn send(ctx: &ApiContext, notice: Notice<'_>) {
    if notice.to == notice.actor_id {
        return;
    }
    let result = ctx
        .db
        .notifications()
        .create(New {
            user_id: notice.to,
            kind: notice.kind,
            project_id: notice.project_id,
            actor_id: Some(notice.actor_id),
            title: &notice.title,
            body: notice.body,
            url: &notice.url,
        })
        .await;
    if let Err(error) = result {
        tracing::warn!(%error, kind = notice.kind.as_str(), "could not create a notification");
    }
}

/// Tells each mentioned member (other than the author).
pub async fn mentions(
    ctx: &ApiContext,
    mentioned: &[Uuid],
    actor: (Uuid, &str),
    project: (Uuid, &str),
    place: &str,
    body: &str,
    url: &str,
) {
    for to in mentioned {
        send(
            ctx,
            Notice {
                to: *to,
                kind: Kind::Mention,
                project_id: Some(project.0),
                actor_id: actor.0,
                title: format!("{} mentioned you in {place} of “{}”", actor.1, project.1),
                body,
                url: url.to_owned(),
            },
        )
        .await;
    }
}

/// Members whose digests one pass handles at most.
const DIGEST_USERS: i64 = 200;
/// Notifications listed in one email; the rest are counted.
const DIGEST_ITEMS: usize = 10;

/// Sends the email digests that are due. Returns how many emails went out.
/// A failed email puts its notifications back for the next pass.
pub async fn send_digests(
    db: &texink_db::Db,
    mailer: &crate::mail::Mailer,
    public_url: &str,
    delay_secs: u64,
) -> Result<usize, texink_db::DbError> {
    let repo = db.notifications();
    let digests = repo
        .take_digests(i64::try_from(delay_secs).unwrap_or(600), DIGEST_USERS)
        .await?;
    let mut sent = 0;
    for digest in digests {
        let n = digest.items.len();
        let subject = match digest.items.as_slice() {
            [one] => one.title.clone(),
            _ => format!("{n} new notifications on TexInk"),
        };
        let mut lines: Vec<String> = vec![format!("Hello {},", digest.name)];
        for item in digest.items.iter().take(DIGEST_ITEMS) {
            if item.body.is_empty() {
                lines.push(item.title.clone());
            } else {
                lines.push(format!("{}: “{}”", item.title, item.body));
            }
        }
        if n > DIGEST_ITEMS {
            lines.push(format!("And {} more.", n - DIGEST_ITEMS));
        }
        lines.push("You can choose which emails you get under Account, Notifications.".into());
        let target = match digest.items.as_slice() {
            [one] if !one.url.is_empty() => one.url.clone(),
            _ => "/projects".into(),
        };
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        let email = crate::mail::simple(
            &digest.email,
            &subject,
            &refs,
            "Open TexInk",
            &format!("{public_url}{target}"),
        );
        match mailer.send(email).await {
            Ok(()) => sent += 1,
            Err(error) => {
                tracing::warn!(%error, "could not send a notification digest");
                let ids: Vec<Uuid> = digest.items.iter().map(|i| i.id).collect();
                repo.digest_failed(&ids).await?;
            }
        }
    }
    Ok(sent)
}
