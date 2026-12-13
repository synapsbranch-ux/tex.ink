//! Stripe: Checkout sessions for one-off payments, refunds, and verified
//! webhooks. Calls use Stripe's form-encoded REST API with the secret key.

use std::time::Duration;

use hmac::{Hmac, KeyInit, Mac};
use serde::Deserialize;
use sha2::Sha256;
use subtle::ConstantTimeEq;

/// Webhooks older than this are refused (replay protection).
pub const WEBHOOK_TOLERANCE_SECS: i64 = 300;

#[derive(Debug, thiserror::Error)]
pub enum StripeError {
    #[error("Stripe answered {status}: {message}")]
    Status { status: u16, message: String },
    #[error("Stripe could not be reached: {0}")]
    Network(String),
    #[error("Stripe sent an unexpected answer: {0}")]
    Decode(String),
}

pub type StripeResult<T> = Result<T, StripeError>;

#[derive(Clone)]
pub struct Stripe {
    http: reqwest::Client,
    secret_key: String,
    api_url: String,
}

impl std::fmt::Debug for Stripe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Stripe")
            .field("api_url", &self.api_url)
            .finish_non_exhaustive()
    }
}

/// A one-off payment for one item.
#[derive(Debug, Clone)]
pub struct Checkout<'a> {
    /// Amount in the currency's smallest unit (cents).
    pub amount: i64,
    pub currency: &'a str,
    pub name: &'a str,
    pub description: &'a str,
    pub success_url: &'a str,
    pub cancel_url: &'a str,
    pub customer_email: Option<&'a str>,
    /// Our own id, echoed back on the session.
    pub reference: &'a str,
    /// Extra key/values stored on the session.
    pub metadata: &'a [(&'a str, &'a str)],
}

#[derive(Debug, Clone, Deserialize)]
pub struct Session {
    pub id: String,
    pub url: Option<String>,
    #[serde(default)]
    pub payment_intent: Option<String>,
    #[serde(default)]
    pub payment_status: Option<String>,
}

#[derive(Deserialize)]
struct ErrorBody {
    error: ErrorDetail,
}

#[derive(Deserialize)]
struct ErrorDetail {
    #[serde(default)]
    message: String,
}

/// A verified webhook event.
#[derive(Debug, Clone, Deserialize)]
pub struct Event {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub data: EventData,
}

#[derive(Debug, Clone, Deserialize)]
pub struct EventData {
    pub object: serde_json::Value,
}

impl Stripe {
    pub fn new(secret_key: &str, api_url: &str) -> StripeResult<Self> {
        let http = reqwest::Client::builder()
            .user_agent("TexInk")
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(60))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| StripeError::Network(e.to_string()))?;
        Ok(Self {
            http,
            secret_key: secret_key.to_owned(),
            api_url: api_url.trim_end_matches('/').to_owned(),
        })
    }

    async fn post<T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        form: &[(String, String)],
        idempotency_key: Option<&str>,
    ) -> StripeResult<T> {
        let mut request = self
            .http
            .post(format!("{}{path}", self.api_url))
            .basic_auth(&self.secret_key, Some(""))
            .form(form);
        if let Some(key) = idempotency_key {
            request = request.header("Idempotency-Key", key);
        }
        let response = request
            .send()
            .await
            .map_err(|e| StripeError::Network(e.to_string()))?;
        let status = response.status();
        if !status.is_success() {
            let message = response
                .json::<ErrorBody>()
                .await
                .map(|b| b.error.message)
                .unwrap_or_default();
            return Err(StripeError::Status {
                status: status.as_u16(),
                message,
            });
        }
        response
            .json()
            .await
            .map_err(|e| StripeError::Decode(e.to_string()))
    }

    /// Opens a hosted Checkout page for a one-off payment.
    pub async fn create_checkout(&self, c: &Checkout<'_>) -> StripeResult<Session> {
        let mut form: Vec<(String, String)> = vec![
            ("mode".into(), "payment".into()),
            ("success_url".into(), c.success_url.into()),
            ("cancel_url".into(), c.cancel_url.into()),
            ("client_reference_id".into(), c.reference.into()),
            ("line_items[0][quantity]".into(), "1".into()),
            (
                "line_items[0][price_data][currency]".into(),
                c.currency.to_ascii_lowercase(),
            ),
            (
                "line_items[0][price_data][unit_amount]".into(),
                c.amount.to_string(),
            ),
            (
                "line_items[0][price_data][product_data][name]".into(),
                c.name.into(),
            ),
            (
                "line_items[0][price_data][product_data][description]".into(),
                c.description.into(),
            ),
        ];
        if let Some(email) = c.customer_email {
            form.push(("customer_email".into(), email.into()));
        }
        for (k, v) in c.metadata {
            form.push((format!("metadata[{k}]"), (*v).into()));
            form.push((format!("payment_intent_data[metadata][{k}]"), (*v).into()));
        }
        self.post(
            "/v1/checkout/sessions",
            &form,
            Some(&format!("checkout-{}", c.reference)),
        )
        .await
    }

    /// Ends an unpaid Checkout session so it can no longer be paid.
    pub async fn expire_checkout(&self, session: &str) -> StripeResult<()> {
        let _: serde_json::Value = self
            .post(
                &format!("/v1/checkout/sessions/{session}/expire"),
                &[],
                None,
            )
            .await?;
        Ok(())
    }

    /// Refunds a payment in full.
    pub async fn refund(&self, payment_intent: &str, reference: &str) -> StripeResult<String> {
        #[derive(Deserialize)]
        struct Refund {
            id: String,
        }
        let refund: Refund = self
            .post(
                "/v1/refunds",
                &[("payment_intent".into(), payment_intent.into())],
                Some(&format!("refund-{reference}")),
            )
            .await?;
        Ok(refund.id)
    }
}

/// Checks a `Stripe-Signature` header (`t=…,v1=…`) over the raw body and
/// returns the event. `now` is the current Unix time.
pub fn verify_webhook(secret: &str, body: &[u8], header: &str, now: i64) -> Option<Event> {
    let mut timestamp = None;
    let mut signatures = Vec::new();
    for part in header.split(',') {
        match part.trim().split_once('=') {
            Some(("t", v)) => timestamp = v.parse::<i64>().ok(),
            Some(("v1", v)) => signatures.push(v.to_owned()),
            _ => {}
        }
    }
    let timestamp = timestamp?;
    if (now - timestamp).abs() > WEBHOOK_TOLERANCE_SECS || secret.is_empty() {
        return None;
    }
    let expected = sign(secret, timestamp, body);
    let ok = signatures
        .iter()
        .any(|s| s.as_bytes().ct_eq(expected.as_bytes()).into());
    if !ok {
        return None;
    }
    serde_json::from_slice(body).ok()
}

/// The `v1` signature Stripe would send (for tests and fakes).
pub fn sign(secret: &str, timestamp: i64, body: &[u8]) -> String {
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(secret.as_bytes()) else {
        return String::new();
    };
    mac.update(timestamp.to_string().as_bytes());
    mac.update(b".");
    mac.update(body);
    hex::encode(mac.finalize().into_bytes())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    #[test]
    fn webhook_signatures() {
        let body = br#"{"id":"evt_1","type":"checkout.session.completed","data":{"object":{"id":"cs_1"}}}"#;
        let header = format!("t=1000,v1={}", sign("whsec_x", 1000, body));
        let event = verify_webhook("whsec_x", body, &header, 1100).unwrap();
        assert_eq!(event.kind, "checkout.session.completed");
        assert!(verify_webhook("whsec_y", body, &header, 1100).is_none());
        assert!(
            verify_webhook("whsec_x", body, &header, 2000).is_none(),
            "too old"
        );
        assert!(verify_webhook("whsec_x", b"{}", &header, 1100).is_none());
    }
}
