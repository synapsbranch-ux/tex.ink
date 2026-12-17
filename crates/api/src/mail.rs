//! Outgoing email: invitations now, notices later. Messages go out over
//! SMTP in production; development and tests write `.eml` files instead.
//! Message bodies may carry one-time links, so they are never logged.

use std::sync::Arc;
use std::time::Duration;

use lettre::message::header::{Header, HeaderName, HeaderValue};
use lettre::message::{Mailbox, MultiPart};
use lettre::transport::smtp::AsyncSmtpTransport;
use lettre::{AsyncFileTransport, AsyncTransport, Message, Tokio1Executor};
use texink_config::{MailConfig, MailTransport};

#[derive(Debug, thiserror::Error)]
pub enum MailError {
    #[error("mail is misconfigured: {0}")]
    Config(String),
    #[error("the address is not valid")]
    Address,
    #[error("the message could not be sent")]
    Send(String),
}

enum Transport {
    Smtp(AsyncSmtpTransport<Tokio1Executor>),
    /// The directory is made on the first send.
    File(AsyncFileTransport<Tokio1Executor>, std::path::PathBuf),
    /// Misconfigured: every send fails with this reason.
    Off(String),
}

/// Sends email. Cheap to clone.
#[derive(Clone)]
pub struct Mailer {
    inner: Arc<Inner>,
}

struct Inner {
    /// `None` only when the transport is off.
    from: Option<Mailbox>,
    transport: Transport,
}

/// One message, with a plain-text body and an HTML body.
pub struct Email {
    pub to: String,
    pub subject: String,
    pub text: String,
    pub html: String,
}

impl Mailer {
    /// A mailer for the configuration. A bad configuration is logged and
    /// gives a mailer whose sends fail, so the rest of the server runs.
    pub fn new(config: &MailConfig) -> Self {
        match Self::try_new(config) {
            Ok(mailer) => mailer,
            Err(error) => {
                tracing::error!(%error, "email is off");
                Self {
                    inner: Arc::new(Inner {
                        from: None,
                        transport: Transport::Off(error.to_string()),
                    }),
                }
            }
        }
    }

    pub fn try_new(config: &MailConfig) -> Result<Self, MailError> {
        let from: Mailbox = config
            .from
            .parse()
            .map_err(|_| MailError::Config("mail.from is not an address".into()))?;
        let transport = match config.transport {
            MailTransport::Smtp => {
                let smtp = AsyncSmtpTransport::<Tokio1Executor>::from_url(config.smtp_url.trim())
                    .map_err(|e| MailError::Config(format!("mail.smtp_url: {e}")))?
                    .timeout(Some(Duration::from_secs(config.timeout_secs.max(1))))
                    .build();
                Transport::Smtp(smtp)
            }
            MailTransport::File => Transport::File(
                AsyncFileTransport::new(&config.file_dir),
                config.file_dir.clone(),
            ),
        };
        Ok(Self {
            inner: Arc::new(Inner {
                from: Some(from),
                transport,
            }),
        })
    }

    /// Checks that `address` is a single plain email address.
    pub fn parse_address(address: &str) -> Result<String, MailError> {
        let address = address.trim();
        if address.is_empty() || address.len() > 254 || address.contains(['<', '>', ',', ' ']) {
            return Err(MailError::Address);
        }
        let parsed: lettre::Address = address.parse().map_err(|_| MailError::Address)?;
        if !parsed.domain().contains('.') && parsed.domain() != "localhost" {
            return Err(MailError::Address);
        }
        Ok(parsed.to_string())
    }

    pub async fn send(&self, email: Email) -> Result<(), MailError> {
        self.send_with(email, None, None).await
    }

    /// Sends with a Reply-To address, so answers reach someone (support).
    pub async fn send_with_reply_to(
        &self,
        email: Email,
        reply_to: Option<&str>,
    ) -> Result<(), MailError> {
        self.send_with(email, reply_to, None).await
    }

    /// Sends with an optional Reply-To and an optional one-click
    /// unsubscribe address (RFC 8058), for emails people opted into.
    pub async fn send_with(
        &self,
        email: Email,
        reply_to: Option<&str>,
        unsubscribe_url: Option<&str>,
    ) -> Result<(), MailError> {
        let reply_to: Option<Mailbox> = match reply_to.map(str::trim).filter(|r| !r.is_empty()) {
            Some(r) => Some(
                Self::parse_address(r)?
                    .parse()
                    .map_err(|_| MailError::Address)?,
            ),
            None => None,
        };
        let to: Mailbox = Self::parse_address(&email.to)?
            .parse()
            .map_err(|_| MailError::Address)?;
        let from = match (&self.inner.from, &self.inner.transport) {
            (Some(from), Transport::Smtp(_) | Transport::File(..)) => from.clone(),
            (_, transport) => {
                let reason = match transport {
                    Transport::Off(reason) => reason.clone(),
                    _ => "no sender".into(),
                };
                tracing::warn!(%reason, "an email was not sent: email is off");
                return Err(MailError::Config(reason));
            }
        };
        let mut builder = Message::builder().from(from).to(to);
        if let Some(reply_to) = reply_to {
            builder = builder.reply_to(reply_to);
        }
        if let Some(url) = unsubscribe_url {
            builder = builder
                .header(ListUnsubscribe(format!("<{url}>")))
                .header(ListUnsubscribePost);
        }
        let message = builder
            .subject(email.subject)
            .multipart(MultiPart::alternative_plain_html(email.text, email.html))
            .map_err(|e| MailError::Send(e.to_string()))?;
        let result = match &self.inner.transport {
            Transport::Smtp(smtp) => smtp.send(message).await.map(|_| ()).map_err(|e| {
                // The error names the server's answer, never the message.
                MailError::Send(e.to_string())
            }),
            Transport::File(file, dir) => match tokio::fs::create_dir_all(dir).await {
                Ok(()) => file
                    .send(message)
                    .await
                    .map(|_| ())
                    .map_err(|e| MailError::Send(e.to_string())),
                Err(e) => Err(MailError::Send(format!("mail.file_dir: {e}"))),
            },
            Transport::Off(reason) => Err(MailError::Config(reason.clone())),
        };
        if let Err(error) = &result {
            tracing::warn!(%error, "an email could not be sent");
        }
        result
    }
}

/// `List-Unsubscribe: <url>`.
#[derive(Clone)]
struct ListUnsubscribe(String);

impl Header for ListUnsubscribe {
    fn name() -> HeaderName {
        HeaderName::new_from_ascii_str("List-Unsubscribe")
    }

    fn parse(s: &str) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        Ok(Self(s.to_owned()))
    }

    fn display(&self) -> HeaderValue {
        HeaderValue::new(Self::name(), self.0.clone())
    }
}

/// `List-Unsubscribe-Post: List-Unsubscribe=One-Click`.
#[derive(Clone)]
struct ListUnsubscribePost;

impl Header for ListUnsubscribePost {
    fn name() -> HeaderName {
        HeaderName::new_from_ascii_str("List-Unsubscribe-Post")
    }

    fn parse(_: &str) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        Ok(Self)
    }

    fn display(&self) -> HeaderValue {
        HeaderValue::new(Self::name(), "List-Unsubscribe=One-Click".into())
    }
}

/// Escapes text for an HTML body.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// A short email with one paragraph and one button, in plain text and HTML.
/// `lines` are plain text and are escaped for HTML.
pub fn simple(to: &str, subject: &str, lines: &[&str], button: &str, url: &str) -> Email {
    let mut text = lines.join("\n\n");
    text.push_str("\n\n");
    text.push_str(button);
    text.push_str(": ");
    text.push_str(url);
    text.push_str("\n\nIf you did not expect this email, you can ignore it.\n");
    let paragraphs: String = lines
        .iter()
        .map(|l| format!("<p style=\"margin:0 0 16px\">{}</p>", escape(l)))
        .collect();
    let html = format!(
        "<!doctype html><html><body style=\"font-family:system-ui,sans-serif;color:#1f2937;\
         max-width:520px;margin:32px auto;padding:0 16px;line-height:1.5\">{paragraphs}\
         <p style=\"margin:24px 0\"><a href=\"{url}\" style=\"background:#1e3a8a;color:#fff;\
         padding:10px 18px;border-radius:6px;text-decoration:none;display:inline-block\">{button}</a></p>\
         <p style=\"color:#6b7280;font-size:13px\">If you did not expect this email, you can ignore it.</p>\
         </body></html>",
        url = escape(url),
        button = escape(button),
    );
    Email {
        to: to.to_owned(),
        subject: subject.to_owned(),
        text,
        html,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn addresses_are_checked() {
        assert_eq!(
            Mailer::parse_address(" Ada@Example.org ").unwrap(),
            "Ada@Example.org"
        );
        for bad in [
            "",
            "ada",
            "ada@",
            "Ada <ada@example.org>",
            "a@b.org, c@d.org",
            "ada@example",
        ] {
            assert!(Mailer::parse_address(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn html_is_escaped() {
        let mail = simple(
            "a@example.org",
            "Hi",
            &["<b>Project</b> & co"],
            "Open",
            "https://x.org/?a=1&b=2",
        );
        assert!(mail.html.contains("&lt;b&gt;Project&lt;/b&gt; &amp; co"));
        assert!(mail.html.contains("https://x.org/?a=1&amp;b=2"));
        assert!(mail.text.contains("Open: https://x.org/?a=1&b=2"));
    }
}
