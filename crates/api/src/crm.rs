//! Customer relations: automatic lifecycle emails, campaign sending, the
//! hourly health score, and the emails' shared look.
//!
//! Marketing (campaigns, win-back) goes only to people who agreed to
//! product news; every email links to a page where people change their
//! choices without signing in.

use texink_db::crm::{LIFECYCLE_KINDS, score_health};
use uuid::Uuid;

use crate::ApiContext;
use crate::mail::{self, Email};

/// Emails sent per kind per run, and campaign emails per run.
const LIFECYCLE_BATCH: i64 = 100;
pub const CAMPAIGN_BATCH: i64 = 50;

/// What an email says, before personalizing.
pub struct Content<'a> {
    pub subject: &'a str,
    /// Paragraphs separated by blank lines; `{name}` is replaced.
    pub body: &'a str,
    pub button: &'a str,
    /// Path in the app (or a full https address) behind the button.
    pub path: &'a str,
}

/// Which footer an email gets.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// About the person's account: sent whatever their choices.
    Service,
    /// Product news: only with consent, with an unsubscribe link.
    Marketing,
}

/// The first name, or a friendly default.
fn first_name(display_name: &str) -> String {
    display_name
        .split_whitespace()
        .next()
        .filter(|n| !n.contains('@'))
        .map_or_else(|| "there".to_owned(), str::to_owned)
}

/// Where a button leads.
pub fn link(public_url: &str, path: &str) -> String {
    let path = path.trim();
    if path.starts_with("https://") {
        path.to_owned()
    } else if path.starts_with('/') {
        format!("{public_url}{path}")
    } else {
        format!("{public_url}/{path}")
    }
}

/// The page where someone changes their email choices from a link.
pub fn preferences_url(public_url: &str, token: &str) -> String {
    format!("{public_url}/email/preferences/{token}")
}

/// The one-click unsubscribe address for mail clients.
pub fn unsubscribe_url(public_url: &str, token: &str) -> String {
    format!("{public_url}/api/v1/email/unsubscribe/{token}")
}

/// Builds the email in plain text and HTML.
pub fn render(
    to: &str,
    display_name: &str,
    c: &Content<'_>,
    public_url: &str,
    kind: Kind,
    token: &str,
) -> Email {
    let name = first_name(display_name);
    let paragraphs: Vec<String> = c
        .body
        .replace("\r\n", "\n")
        .split("\n\n")
        .map(|p| p.trim().replace("{name}", &name))
        .filter(|p| !p.is_empty())
        .collect();
    let subject = c.subject.replace("{name}", &name);
    let prefs = preferences_url(public_url, token);
    let footer = match kind {
        Kind::Service => format!("Choose which emails TexInk sends you: {prefs}"),
        Kind::Marketing => format!(
            "You get this because you agreed to TexInk product news. Unsubscribe or change your choices: {prefs}"
        ),
    };
    let button = c.button.trim();
    let url = (!button.is_empty() && !c.path.trim().is_empty()).then(|| link(public_url, c.path));
    let mut text = paragraphs.join("\n\n");
    if let Some(url) = &url {
        text.push_str(&format!("\n\n{button}: {url}"));
    }
    text.push_str("\n\n--\n");
    text.push_str(&footer);
    text.push('\n');
    let mut html = String::from(
        "<!doctype html><html><body style=\"font-family:system-ui,sans-serif;color:#1f2937;\
         max-width:520px;margin:32px auto;padding:0 16px;line-height:1.5\">",
    );
    for p in &paragraphs {
        let lines: Vec<String> = p.lines().map(mail::escape).collect();
        html.push_str(&format!(
            "<p style=\"margin:0 0 16px\">{}</p>",
            lines.join("<br>")
        ));
    }
    if let Some(url) = &url {
        html.push_str(&format!(
            "<p style=\"margin:24px 0\"><a href=\"{}\" style=\"background:#4346B9;color:#fff;\
             padding:10px 18px;border-radius:6px;text-decoration:none;display:inline-block\">{}</a></p>",
            mail::escape(url),
            mail::escape(button)
        ));
    }
    let footer_html = match kind {
        Kind::Service => format!(
            "<a href=\"{}\" style=\"color:#6b7280\">Choose which emails TexInk sends you</a>",
            mail::escape(&prefs)
        ),
        Kind::Marketing => format!(
            "You get this because you agreed to TexInk product news. \
             <a href=\"{}\" style=\"color:#6b7280\">Unsubscribe</a>",
            mail::escape(&prefs)
        ),
    };
    html.push_str(&format!(
        "<p style=\"color:#6b7280;font-size:13px;margin-top:32px\">{footer_html}</p></body></html>"
    ));
    Email {
        to: to.to_owned(),
        subject,
        text,
        html,
    }
}

/// Footer kind of each automatic email.
pub fn lifecycle_kind(kind: &str) -> Kind {
    if kind == "winback" {
        Kind::Marketing
    } else {
        Kind::Service
    }
}

/// Sends the automatic emails that are due. Returns how many went.
pub async fn run_lifecycle(ctx: &ApiContext) -> Result<usize, texink_db::DbError> {
    if !ctx.crm.lifecycle_emails {
        return Ok(0);
    }
    let crm = ctx.db.crm();
    let mut sent = 0;
    for template in crm.templates().await? {
        if !template.enabled || !LIFECYCLE_KINDS.contains(&template.kind.as_str()) {
            continue;
        }
        for target in crm
            .lifecycle_targets(&template.kind, LIFECYCLE_BATCH)
            .await?
        {
            if !crm
                .claim_send(target.user_id, &template.kind, &target.reference)
                .await?
            {
                continue;
            }
            let prefs = crm.preferences(target.user_id).await?;
            let kind = lifecycle_kind(&template.kind);
            let email = render(
                &target.email,
                &target.display_name,
                &Content {
                    subject: &template.subject,
                    body: &template.body,
                    button: &template.button,
                    path: &template.path,
                },
                &ctx.public_url,
                kind,
                &prefs.unsubscribe_token,
            );
            let unsubscribe = (kind == Kind::Marketing)
                .then(|| unsubscribe_url(&ctx.public_url, &prefs.unsubscribe_token));
            let reply_to = support_address(ctx);
            match ctx
                .mailer
                .send_with(email, reply_to.as_deref(), unsubscribe.as_deref())
                .await
            {
                Ok(()) => sent += 1,
                Err(error) => {
                    tracing::warn!(%error, kind = %template.kind, "a lifecycle email failed");
                    crm.release_send(target.user_id, &template.kind, &target.reference)
                        .await?;
                    // Mail is down: try again on the next run.
                    return Ok(sent);
                }
            }
        }
    }
    Ok(sent)
}

/// Answers to automatic emails reach the support inbox when it is set.
fn support_address(ctx: &ApiContext) -> Option<String> {
    let a = ctx.support.address.trim();
    (!a.is_empty()).then(|| a.to_owned())
}

/// Sends the next queued campaign emails. Returns how many went.
pub async fn send_campaigns(ctx: &ApiContext, batch: i64) -> Result<usize, texink_db::DbError> {
    let crm = ctx.db.crm();
    let mut sent = 0;
    for q in crm.queued_sends(batch).await? {
        // Consent is checked again at the moment of sending.
        let Some(token) = q.unsubscribe_token.as_deref().filter(|_| q.product_news) else {
            crm.mark_campaign_send(q.campaign_id, q.user_id, "skipped", None)
                .await?;
            continue;
        };
        let email = render(
            &q.email,
            &q.display_name,
            &Content {
                subject: &q.subject,
                body: &q.body,
                button: &q.button,
                path: &q.path,
            },
            &ctx.public_url,
            Kind::Marketing,
            token,
        );
        let unsubscribe = unsubscribe_url(&ctx.public_url, token);
        let reply_to = support_address(ctx);
        match ctx
            .mailer
            .send_with(email, reply_to.as_deref(), Some(&unsubscribe))
            .await
        {
            Ok(()) => {
                crm.mark_campaign_send(q.campaign_id, q.user_id, "sent", None)
                    .await?;
                sent += 1;
            }
            Err(mail::MailError::Address) => {
                crm.mark_campaign_send(q.campaign_id, q.user_id, "failed", Some("bad address"))
                    .await?;
            }
            Err(error) => {
                tracing::warn!(%error, "a campaign email failed; retrying on the next run");
                return Ok(sent);
            }
        }
    }
    crm.finish_campaigns().await?;
    Ok(sent)
}

/// Recomputes everyone's health score. Returns how many were scored.
pub async fn refresh_health(ctx: &ApiContext) -> Result<usize, texink_db::DbError> {
    let crm = ctx.db.crm();
    let inputs = crm.health_inputs().await?;
    for i in &inputs {
        let (score, level, factors) = score_health(i);
        crm.save_health(i.user_id, score, level, &factors).await?;
    }
    Ok(inputs.len())
}

/// Sends one email of a template to an operator, to check how it reads.
pub async fn send_test(
    ctx: &ApiContext,
    to: &str,
    display_name: &str,
    user: Uuid,
    content: &Content<'_>,
    kind: Kind,
) -> Result<(), mail::MailError> {
    let token = match ctx.db.crm().preferences(user).await {
        Ok(p) => p.unsubscribe_token,
        Err(_) => String::new(),
    };
    let mut email = render(to, display_name, content, &ctx.public_url, kind, &token);
    email.subject = format!("[Test] {}", email.subject);
    ctx.mailer.send(email).await
}

/// The offer for someone about to cancel for `reason`: `discount`,
/// `pause` or `none`.
pub fn offer_for(config: &texink_config::CrmConfig, reason: &str) -> &'static str {
    match reason {
        "too_expensive" if !config.retention_coupon.trim().is_empty() => "discount",
        "not_using" | "finished" | "technical" if config.pause_months > 0 => "pause",
        _ => "none",
    }
}

/// Stripe's cancellation feedback values for our reasons.
pub fn stripe_feedback(reason: &str) -> &'static str {
    match reason {
        "too_expensive" => "too_expensive",
        "missing_feature" => "missing_features",
        "switched" => "switched_service",
        "not_using" | "finished" => "unused",
        "technical" => "low_quality",
        _ => "other",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn content() -> Content<'static> {
        Content {
            subject: "Hello {name}",
            body: "Hi {name},\n\nLine one\nline two.\n\n<b>bold</b>",
            button: "Open",
            path: "/projects",
        }
    }

    #[test]
    fn emails_are_personal_and_escaped() {
        let e = render(
            "ada@example.org",
            "Ada Lovelace",
            &content(),
            "https://app.tex.ink",
            Kind::Service,
            "tok",
        );
        assert_eq!(e.subject, "Hello Ada");
        assert!(e.text.starts_with("Hi Ada,\n\nLine one\nline two."));
        assert!(e.text.contains("Open: https://app.tex.ink/projects"));
        assert!(e.text.contains("https://app.tex.ink/email/preferences/tok"));
        assert!(e.html.contains("Line one<br>line two."));
        assert!(e.html.contains("&lt;b&gt;bold&lt;/b&gt;"));
        assert!(!e.html.contains("Unsubscribe"));
    }

    #[test]
    fn marketing_says_why_and_how_to_leave() {
        let e = render(
            "ada@example.org",
            "ada@example.org",
            &content(),
            "https://app.tex.ink",
            Kind::Marketing,
            "tok",
        );
        assert_eq!(e.subject, "Hello there");
        assert!(e.html.contains("Unsubscribe"));
        assert!(e.text.contains("agreed to TexInk product news"));
    }

    #[test]
    fn offers_follow_the_reason_and_settings() {
        let mut c = texink_config::CrmConfig::default();
        assert_eq!(offer_for(&c, "too_expensive"), "none");
        assert_eq!(offer_for(&c, "not_using"), "pause");
        c.retention_coupon = "SAVE30".into();
        assert_eq!(offer_for(&c, "too_expensive"), "discount");
        c.pause_months = 0;
        assert_eq!(offer_for(&c, "not_using"), "none");
        assert_eq!(offer_for(&c, "switched"), "none");
    }

    #[test]
    fn links_stay_on_the_app_unless_https() {
        assert_eq!(link("https://a.b", "/x"), "https://a.b/x");
        assert_eq!(link("https://a.b", "x"), "https://a.b/x");
        assert_eq!(link("https://a.b", "https://c.d/e"), "https://c.d/e");
        assert_eq!(
            link("https://a.b", "javascript:alert(1)"),
            "https://a.b/javascript:alert(1)"
        );
    }
}
