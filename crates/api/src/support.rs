//! Customer support desk: emails to customers when an operator answers,
//! a heads-up to the team when a conversation starts, and inbound email
//! (a Resend webhook) turned into conversations and replies.

use texink_config::SupportConfig;
use texink_db::notifications::Kind;
use texink_db::support::NewTicket;
use uuid::Uuid;

use crate::ApiContext;
use crate::mail::{self, Email};
use crate::notify::{self, Notice};

/// Longest message body kept, in characters.
pub const MAX_BODY: usize = 20_000;
/// Longest subject kept, in characters.
pub const MAX_SUBJECT: usize = 200;

/// The support settings handlers need.
#[derive(Debug, Clone, Default)]
pub struct SupportSettings {
    pub address: String,
    pub inbound_secret: String,
    pub resend_api_key: String,
    pub resend_api_url: String,
    pub notify_email: String,
}

impl SupportSettings {
    pub fn from_config(c: &SupportConfig) -> Self {
        Self {
            address: c.address.trim().to_owned(),
            inbound_secret: c.inbound_secret.trim().to_owned(),
            resend_api_key: c.resend_api_key.trim().to_owned(),
            resend_api_url: c.resend_api_url.trim().to_owned(),
            notify_email: c.notify_email.trim().to_owned(),
        }
    }

    pub fn inbound_enabled(&self) -> bool {
        !self.inbound_secret.is_empty()
    }

    fn reply_to(&self) -> Option<&str> {
        (!self.address.is_empty()).then_some(self.address.as_str())
    }
}

/// Cuts text to `max` characters.
pub fn clip(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// The subject a conversation's emails carry; replies keep the number.
pub fn email_subject(subject: &str, number: i64) -> String {
    let subject = subject.trim();
    let subject = subject
        .strip_prefix("Re: ")
        .or_else(|| subject.strip_prefix("RE: "))
        .unwrap_or(subject);
    format!("Re: {subject} [#{number}]")
}

/// The conversation number a subject quotes, as in `Re: Help [#42]`.
pub fn number_in(subject: &str) -> Option<i64> {
    let start = subject.rfind("[#")?;
    let rest = &subject[start + 2..];
    let end = rest.find(']')?;
    rest[..end].trim().parse().ok()
}

/// The new part of an emailed reply: the quoted history most mail
/// programs add below it is dropped.
pub fn strip_quoted(text: &str) -> String {
    let mut kept = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        let starts_quote = t.starts_with('>')
            || t.starts_with("-----Original Message-----")
            || t.starts_with("________________")
            || ((t.starts_with("On ") && t.ends_with("wrote:"))
                || (t.starts_with("Le ") && (t.ends_with("a écrit :") || t.ends_with("a écrit:"))));
        if starts_quote {
            break;
        }
        kept.push(line);
    }
    let out = kept.join("\n");
    let out = out.trim();
    if out.is_empty() {
        text.trim().to_owned()
    } else {
        out.to_owned()
    }
}

/// Plain text from an HTML body, for emails sent without a text part.
pub fn html_to_text(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    let mut tag = String::new();
    for c in html.chars() {
        match c {
            '<' => {
                in_tag = true;
                tag.clear();
            }
            '>' if in_tag => {
                in_tag = false;
                let name = tag.trim_start_matches('/').to_ascii_lowercase();
                if name.starts_with("br") || name.starts_with('p') || name.starts_with("div") {
                    out.push('\n');
                }
            }
            c if in_tag => tag.push(c),
            c => out.push(c),
        }
    }
    out.replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

/// Emails an operator's answer to the customer, with the conversation
/// number in the subject so their reply comes back to it.
pub async fn email_answer(
    ctx: &ApiContext,
    to: &str,
    subject: &str,
    number: i64,
    ticket: Uuid,
    has_account: bool,
    body: &str,
) {
    let mut text = body.trim().to_owned();
    text.push_str("\n\n-- \nTexInk support\n");
    let link = format!("{}/account/support/{ticket}", ctx.public_url);
    if has_account {
        text.push_str(&format!(
            "\nReply to this email, or see the conversation: {link}\n"
        ));
    } else {
        text.push_str("\nReply to this email to answer.\n");
    }
    let paragraphs: String = body
        .trim()
        .split("\n\n")
        .map(|p| {
            format!(
                "<p style=\"margin:0 0 16px;white-space:pre-wrap\">{}</p>",
                mail::escape(p)
            )
        })
        .collect();
    let footer = if has_account {
        format!(
            "Reply to this email, or <a href=\"{}\">see the conversation</a>.",
            mail::escape(&link)
        )
    } else {
        "Reply to this email to answer.".to_owned()
    };
    let html = format!(
        "<!doctype html><html><body style=\"font-family:system-ui,sans-serif;color:#1f2937;\
         max-width:560px;margin:32px auto;padding:0 16px;line-height:1.5\">{paragraphs}\
         <p style=\"margin:24px 0 4px;color:#374151\">TexInk support</p>\
         <p style=\"color:#6b7280;font-size:13px;margin:0\">{footer}</p></body></html>"
    );
    let email = Email {
        to: to.to_owned(),
        subject: email_subject(subject, number),
        text,
        html,
    };
    let _ = ctx
        .mailer
        .send_with_reply_to(email, ctx.support.reply_to())
        .await;
}

/// Tells the customer in the app that support answered.
pub async fn notify_answer(
    ctx: &ApiContext,
    user: Uuid,
    admin: Uuid,
    ticket: Uuid,
    subject: &str,
    body: &str,
) {
    notify::send(
        ctx,
        Notice {
            to: user,
            kind: Kind::Support,
            project_id: None,
            actor_id: admin,
            title: format!("Support answered: {}", clip(subject, 80)),
            body: &clip(body, 200),
            url: format!("/account/support/{ticket}"),
        },
    )
    .await;
}

/// Tells the team a conversation started or a customer wrote again.
pub async fn notify_team(ctx: &ApiContext, number: i64, subject: &str, from: &str, body: &str) {
    if ctx.support.notify_email.is_empty() {
        return;
    }
    let lines = [
        format!(
            "{from} wrote in conversation #{number}: {}",
            clip(subject, 120)
        ),
        clip(body, 600),
    ];
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let email = mail::simple(
        &ctx.support.notify_email,
        &format!("[Support #{number}] {}", clip(subject, 120)),
        &lines,
        "Open the inbox",
        &format!("{}/admin/support", ctx.public_url),
    );
    let _ = ctx.mailer.send(email).await;
}

#[derive(Debug, thiserror::Error)]
pub enum InboundError {
    #[error(transparent)]
    Db(#[from] texink_db::DbError),
    #[error(transparent)]
    Resend(#[from] texink_integrations::resend::ResendError),
}

/// Files one received email: a reply to the conversation its subject
/// names (when it comes from that conversation's customer), otherwise a
/// new conversation. Delivering the same email twice files it once.
pub async fn receive(ctx: &ApiContext, email_id: &str) -> Result<(), InboundError> {
    let s = &ctx.support;
    let email =
        texink_integrations::resend::received_email(&s.resend_api_url, &s.resend_api_key, email_id)
            .await?;
    let from = email.from.trim().to_ascii_lowercase();
    if from.is_empty() || mail::Mailer::parse_address(&from).is_err() {
        tracing::info!("ignored an inbound email without a usable sender");
        return Ok(());
    }
    // Our own notices bounce back sometimes; never answer ourselves.
    if !s.address.is_empty() && from.eq_ignore_ascii_case(&s.address) {
        return Ok(());
    }
    let raw = if email.text.trim().is_empty() {
        html_to_text(&email.html)
    } else {
        email.text.clone()
    };
    let body = clip(&strip_quoted(&raw), MAX_BODY);
    let body = if body.trim().is_empty() {
        "(empty email)".to_owned()
    } else {
        body
    };
    let subject = clip(email.subject.trim(), MAX_SUBJECT);
    let subject = if subject.is_empty() {
        "(no subject)".to_owned()
    } else {
        subject
    };
    let support = ctx.db.support();
    if let Some(number) = number_in(&subject)
        && let Some((ticket, customer)) = support.by_number(number).await?
        && customer.eq_ignore_ascii_case(&from)
    {
        let user = account_of(ctx, &from).await?;
        if support
            .add_message(
                ticket,
                "customer",
                user.map(|u| u.id),
                &body,
                Some(email_id),
                None,
            )
            .await?
            .is_some()
        {
            notify_team(ctx, number, &subject, &from, &body).await;
        }
        return Ok(());
    }
    let user = account_of(ctx, &from).await?;
    let created = support
        .create_ticket(NewTicket {
            user_id: user.as_ref().map(|u| u.id),
            email: &from,
            name: email
                .from_name
                .as_deref()
                .or(user.as_ref().map(|u| u.display_name.as_str())),
            subject: &subject,
            channel: "email",
            category: "question",
            context: serde_json::json!({}),
            body: &body,
            email_id: Some(email_id),
        })
        .await?;
    if let Some((_, number)) = created {
        notify_team(ctx, number, &subject, &from, &body).await;
    }
    Ok(())
}

/// The account with this verified address, if any.
async fn account_of(
    ctx: &ApiContext,
    email: &str,
) -> Result<Option<texink_db::users::User>, texink_db::DbError> {
    Ok(ctx
        .db
        .users()
        .by_email(email)
        .await?
        .into_iter()
        .find(|u| u.email_verified))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subjects_carry_numbers() {
        assert_eq!(email_subject("Help", 42), "Re: Help [#42]");
        assert_eq!(email_subject("Re: Help", 42), "Re: Help [#42]");
        assert_eq!(number_in("Re: Re: Help [#42]"), Some(42));
        assert_eq!(number_in("Help with [#abc]"), None);
        assert_eq!(number_in("Help"), None);
    }

    #[test]
    fn quoted_history_is_dropped() {
        let reply =
            "Thanks, that worked!\n\nOn Tue, Dec 17, 2026 at 10:00 TexInk wrote:\n> Try again";
        assert_eq!(strip_quoted(reply), "Thanks, that worked!");
        let fr = "Merci\nLe mar. 17 déc. 2026, TexInk a écrit :\n> Essayez";
        assert_eq!(strip_quoted(fr), "Merci");
        assert_eq!(strip_quoted("> only quote"), "> only quote");
    }

    #[test]
    fn html_becomes_text() {
        assert_eq!(
            html_to_text("<p>Hello &amp; welcome</p><div>Line<br>two</div>").trim(),
            "Hello & welcome\n\nLine\ntwo"
        );
    }
}
