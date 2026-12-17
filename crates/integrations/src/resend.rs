//! Resend inbound email: verifying its webhooks (Svix signatures) and
//! reading a received email's body, which webhooks leave out.

use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

/// How far a webhook's timestamp may be from now, in seconds.
const TOLERANCE_SECS: i64 = 300;

#[derive(Debug, thiserror::Error)]
pub enum ResendError {
    #[error("Resend could not be reached: {0}")]
    Network(String),
    #[error("Resend sent an unexpected answer: {0}")]
    Decode(String),
}

/// Checks a Svix-signed webhook: `secret` is the endpoint's `whsec_...`
/// signing secret; `id`, `timestamp` and `signatures` come from the
/// `svix-id`, `svix-timestamp` and `svix-signature` headers.
pub fn verify_webhook(
    secret: &str,
    id: &str,
    timestamp: &str,
    signatures: &str,
    body: &[u8],
    now: i64,
) -> bool {
    let Ok(ts) = timestamp.trim().parse::<i64>() else {
        return false;
    };
    if (now - ts).abs() > TOLERANCE_SECS {
        return false;
    }
    let key = secret.trim();
    let key = key.strip_prefix("whsec_").unwrap_or(key);
    let Ok(key) = STANDARD.decode(key) else {
        return false;
    };
    let signed = |sig: &[u8]| {
        let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(&key) else {
            return false;
        };
        mac.update(id.as_bytes());
        mac.update(b".");
        mac.update(timestamp.trim().as_bytes());
        mac.update(b".");
        mac.update(body);
        // verify_slice compares in constant time.
        mac.verify_slice(sig).is_ok()
    };
    signatures.split_whitespace().any(|s| {
        s.strip_prefix("v1,")
            .and_then(|sig| STANDARD.decode(sig).ok())
            .is_some_and(|sig| signed(&sig))
    })
}

/// A received email, as the receiving API returns it.
#[derive(Debug, Clone, Default)]
pub struct ReceivedEmail {
    /// Bare sender address.
    pub from: String,
    /// The display name from the `From:` header, when there is one.
    pub from_name: Option<String>,
    pub subject: String,
    pub text: String,
    pub html: String,
    pub message_id: Option<String>,
}

/// Reads one received email.
pub async fn received_email(
    api_url: &str,
    api_key: &str,
    email_id: &str,
) -> Result<ReceivedEmail, ResendError> {
    if email_id.is_empty()
        || !email_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return Err(ResendError::Decode("bad email id".into()));
    }
    let http = reqwest::Client::builder()
        .user_agent("TexInk")
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| ResendError::Network(e.to_string()))?;
    let url = format!(
        "{}/emails/receiving/{email_id}",
        api_url.trim_end_matches('/')
    );
    let v: serde_json::Value = http
        .get(url)
        .bearer_auth(api_key)
        .send()
        .await
        .map_err(|e| ResendError::Network(e.to_string()))?
        .error_for_status()
        .map_err(|e| ResendError::Network(e.to_string()))?
        .json()
        .await
        .map_err(|e| ResendError::Decode(e.to_string()))?;
    let text = |k: &str| v[k].as_str().unwrap_or_default().to_owned();
    let header_from = v["headers"]["from"]
        .as_str()
        .or_else(|| v["headers"]["From"].as_str())
        .unwrap_or_default();
    let (name, address) = split_mailbox(header_from);
    let from = match v["from"].as_str() {
        Some(f) if !f.is_empty() => split_mailbox(f).1,
        _ => address,
    };
    Ok(ReceivedEmail {
        from,
        from_name: name,
        subject: text("subject"),
        text: text("text"),
        html: text("html"),
        message_id: v["message_id"].as_str().map(str::to_owned),
    })
}

/// `Ada Lovelace <ada@example.org>` → (`Ada Lovelace`, `ada@example.org`).
pub fn split_mailbox(value: &str) -> (Option<String>, String) {
    let value = value.trim();
    match (value.rfind('<'), value.rfind('>')) {
        (Some(open), Some(close)) if open < close => {
            let name = value[..open].trim().trim_matches('"').trim();
            (
                (!name.is_empty()).then(|| name.to_owned()),
                value[open + 1..close].trim().to_owned(),
            )
        }
        _ => (None, value.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sign(secret: &str, id: &str, ts: &str, body: &[u8]) -> String {
        let key = STANDARD
            .decode(secret.trim_start_matches("whsec_"))
            .unwrap_or_default();
        let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(&key) else {
            return String::new();
        };
        mac.update(format!("{id}.{ts}.").as_bytes());
        mac.update(body);
        format!("v1,{}", STANDARD.encode(mac.finalize().into_bytes()))
    }

    #[test]
    fn webhooks_are_verified() {
        let secret = format!(
            "whsec_{}",
            STANDARD.encode(b"0123456789abcdef0123456789abcdef")
        );
        let body = br#"{"type":"email.received"}"#;
        let sig = sign(&secret, "msg_1", "1000", body);
        assert!(verify_webhook(
            &secret,
            "msg_1",
            "1000",
            &format!("v1,AAAA {sig}"),
            body,
            1100
        ));
        assert!(!verify_webhook(&secret, "msg_1", "1000", &sig, body, 2000));
        assert!(!verify_webhook(&secret, "msg_2", "1000", &sig, body, 1000));
        assert!(!verify_webhook(&secret, "msg_1", "1000", &sig, b"{}", 1000));
        assert!(!verify_webhook(
            "whsec_other",
            "msg_1",
            "1000",
            &sig,
            body,
            1000
        ));
    }

    #[test]
    fn mailboxes_split() {
        assert_eq!(
            split_mailbox("\"Ada L\" <ada@example.org>"),
            (Some("Ada L".into()), "ada@example.org".into())
        );
        assert_eq!(
            split_mailbox("ada@example.org"),
            (None, "ada@example.org".into())
        );
    }
}
