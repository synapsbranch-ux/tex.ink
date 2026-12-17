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
    /// Unix time the event happened.
    #[serde(default)]
    pub created: i64,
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

    /// The key is a test-mode key: links go to Stripe's test dashboard.
    pub fn test_mode(&self) -> bool {
        self.secret_key.starts_with("sk_test") || self.secret_key.starts_with("rk_test")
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
        self.refund_amount(payment_intent, None, reference).await
    }

    /// Refunds `amount` (smallest currency unit) of a payment, or all of it.
    pub async fn refund_amount(
        &self,
        payment_intent: &str,
        amount: Option<i64>,
        reference: &str,
    ) -> StripeResult<String> {
        #[derive(Deserialize)]
        struct Refund {
            id: String,
        }
        let mut form = vec![("payment_intent".to_owned(), payment_intent.to_owned())];
        if let Some(amount) = amount {
            form.push(("amount".into(), amount.to_string()));
        }
        let refund: Refund = self
            .post("/v1/refunds", &form, Some(&format!("refund-{reference}")))
            .await?;
        Ok(refund.id)
    }
}

/// What a subscription Checkout charges: a configured Stripe price, or an
/// inline price built from the plan table.
#[derive(Debug, Clone)]
pub enum PlanPrice<'a> {
    Id(&'a str),
    Inline {
        amount: i64,
        currency: &'a str,
        /// `month` or `year`.
        interval: &'a str,
        name: &'a str,
    },
}

#[derive(Debug, Clone)]
pub struct SubscriptionCheckout<'a> {
    pub price: PlanPrice<'a>,
    pub quantity: i32,
    /// Reuse the workspace's Stripe customer when it has one.
    pub customer: Option<&'a str>,
    pub customer_email: Option<&'a str>,
    pub success_url: &'a str,
    pub cancel_url: &'a str,
    /// Idempotency reference (one per checkout attempt).
    pub reference: &'a str,
    /// Copied to the session and to the subscription it creates.
    pub metadata: &'a [(&'a str, &'a str)],
}

impl Stripe {
    /// Starts a Checkout session that creates a subscription.
    pub async fn create_subscription_checkout(
        &self,
        c: &SubscriptionCheckout<'_>,
    ) -> StripeResult<Session> {
        let mut form: Vec<(String, String)> = vec![
            ("mode".into(), "subscription".into()),
            ("success_url".into(), c.success_url.into()),
            ("cancel_url".into(), c.cancel_url.into()),
            ("client_reference_id".into(), c.reference.into()),
            ("line_items[0][quantity]".into(), c.quantity.to_string()),
        ];
        match &c.price {
            PlanPrice::Id(id) => form.push(("line_items[0][price]".into(), (*id).into())),
            PlanPrice::Inline {
                amount,
                currency,
                interval,
                name,
            } => {
                let p = "line_items[0][price_data]";
                form.extend([
                    (format!("{p}[currency]"), currency.to_ascii_lowercase()),
                    (format!("{p}[unit_amount]"), amount.to_string()),
                    (format!("{p}[recurring][interval]"), (*interval).into()),
                    (format!("{p}[product_data][name]"), (*name).into()),
                ]);
            }
        }
        match (c.customer, c.customer_email) {
            (Some(customer), _) => form.push(("customer".into(), customer.into())),
            (None, Some(email)) => form.push(("customer_email".into(), email.into())),
            (None, None) => {}
        }
        for (k, v) in c.metadata {
            form.push((format!("metadata[{k}]"), (*v).into()));
            form.push((format!("subscription_data[metadata][{k}]"), (*v).into()));
        }
        self.post(
            "/v1/checkout/sessions",
            &form,
            Some(&format!("subscribe-{}", c.reference)),
        )
        .await
    }

    /// A Customer Portal session: change plan, update the card, see
    /// invoices, cancel. Returns its URL.
    pub async fn create_portal(&self, customer: &str, return_url: &str) -> StripeResult<String> {
        #[derive(Deserialize)]
        struct Portal {
            url: String,
        }
        let portal: Portal = self
            .post(
                "/v1/billing_portal/sessions",
                &[
                    ("customer".into(), customer.into()),
                    ("return_url".into(), return_url.into()),
                ],
                None,
            )
            .await?;
        Ok(portal.url)
    }

    /// Sets the seat count of a subscription's only item, prorated.
    pub async fn set_quantity(
        &self,
        subscription: &str,
        item: &str,
        quantity: i32,
    ) -> StripeResult<serde_json::Value> {
        self.post(
            &format!("/v1/subscriptions/{subscription}"),
            &[
                ("items[0][id]".into(), item.into()),
                ("items[0][quantity]".into(), quantity.to_string()),
                ("proration_behavior".into(), "create_prorations".into()),
            ],
            Some(&format!("seats-{subscription}-{quantity}")),
        )
        .await
    }

    /// Reads a subscription.
    pub async fn subscription(&self, id: &str) -> StripeResult<serde_json::Value> {
        self.get(&format!("/v1/subscriptions/{id}"), &[]).await
    }

    /// A GET on the API, with query parameters.
    pub async fn get(
        &self,
        path: &str,
        query: &[(String, String)],
    ) -> StripeResult<serde_json::Value> {
        self.send(
            self.http
                .get(format!("{}{path}", self.api_url))
                .query(query),
        )
        .await
    }

    async fn send(&self, request: reqwest::RequestBuilder) -> StripeResult<serde_json::Value> {
        let response = request
            .basic_auth(&self.secret_key, Some(""))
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

    /// Every object of a list endpoint (`/v1/charges`, …), page by page,
    /// oldest pages last. Stops after `max` objects.
    pub async fn list_all(
        &self,
        path: &str,
        params: &[(String, String)],
        max: usize,
    ) -> StripeResult<Vec<serde_json::Value>> {
        let mut out = Vec::new();
        let mut after: Option<String> = None;
        loop {
            let mut query = params.to_vec();
            query.push(("limit".into(), "100".into()));
            if let Some(a) = &after {
                query.push(("starting_after".into(), a.clone()));
            }
            let page = self.get(path, &query).await?;
            let data = page["data"].as_array().cloned().unwrap_or_default();
            after = data
                .last()
                .and_then(|o| o["id"].as_str())
                .map(str::to_owned);
            let more = page["has_more"].as_bool().unwrap_or(false);
            out.extend(data);
            if !more || after.is_none() || out.len() >= max {
                break;
            }
        }
        Ok(out)
    }

    /// Changes a subscription (form fields as Stripe names them).
    pub async fn update_subscription(
        &self,
        id: &str,
        form: &[(String, String)],
        idempotency_key: Option<&str>,
    ) -> StripeResult<serde_json::Value> {
        self.post(&format!("/v1/subscriptions/{id}"), form, idempotency_key)
            .await
    }

    /// Ends a subscription now.
    pub async fn cancel_subscription_now(&self, id: &str) -> StripeResult<serde_json::Value> {
        self.send(
            self.http
                .delete(format!("{}/v1/subscriptions/{id}", self.api_url)),
        )
        .await
    }

    /// Refunds a charge, in full or `amount` of it.
    pub async fn refund_charge(
        &self,
        charge: &str,
        amount: Option<i64>,
        reason: Option<&str>,
        reference: &str,
    ) -> StripeResult<serde_json::Value> {
        let mut form = vec![("charge".to_owned(), charge.to_owned())];
        if let Some(a) = amount {
            form.push(("amount".into(), a.to_string()));
        }
        if let Some(r) = reason {
            form.push(("reason".into(), r.into()));
        }
        form.push(("metadata[texink_reference]".into(), reference.into()));
        self.post("/v1/refunds", &form, Some(&format!("refund-{reference}")))
            .await
    }

    /// Tries to collect an open invoice now.
    pub async fn pay_invoice(&self, id: &str) -> StripeResult<serde_json::Value> {
        self.post(&format!("/v1/invoices/{id}/pay"), &[], None)
            .await
    }
}

/// The parts of a Stripe subscription object TexInk keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubscriptionState {
    pub id: String,
    pub customer: String,
    /// Stripe's status (`active`, `past_due`, `canceled`, …).
    pub status: String,
    pub price_id: Option<String>,
    /// `month` or `year`.
    pub interval: String,
    pub item_id: Option<String>,
    pub quantity: i32,
    /// Unix time.
    pub current_period_end: i64,
    pub cancel_at_period_end: bool,
    pub metadata: std::collections::BTreeMap<String, String>,
}

impl SubscriptionState {
    /// Reads a subscription object (from a webhook or the API). Handles
    /// both the older layout (period end on the subscription) and the newer
    /// one (on each item).
    pub fn from_object(o: &serde_json::Value) -> Option<Self> {
        let item = &o["items"]["data"][0];
        let period_end = o["current_period_end"]
            .as_i64()
            .or_else(|| item["current_period_end"].as_i64())?;
        Some(Self {
            id: o["id"].as_str()?.to_owned(),
            customer: match &o["customer"] {
                serde_json::Value::String(s) => s.clone(),
                other => other["id"].as_str()?.to_owned(),
            },
            status: o["status"].as_str()?.to_owned(),
            price_id: item["price"]["id"].as_str().map(str::to_owned),
            interval: item["price"]["recurring"]["interval"]
                .as_str()
                .unwrap_or("month")
                .to_owned(),
            item_id: item["id"].as_str().map(str::to_owned),
            quantity: item["quantity"]
                .as_i64()
                .and_then(|q| i32::try_from(q).ok())
                .unwrap_or(1)
                .max(1),
            current_period_end: period_end,
            cancel_at_period_end: o["cancel_at_period_end"].as_bool().unwrap_or(false),
            metadata: o["metadata"]
                .as_object()
                .map(|m| {
                    m.iter()
                        .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                        .collect()
                })
                .unwrap_or_default(),
        })
    }
}

/// The subscription an invoice belongs to, in either API layout.
pub fn invoice_subscription(invoice: &serde_json::Value) -> Option<&str> {
    invoice["subscription"]
        .as_str()
        .or_else(|| invoice["parent"]["subscription_details"]["subscription"].as_str())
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
    fn subscription_objects_in_both_layouts() {
        let old = serde_json::json!({
            "id": "sub_1", "customer": "cus_1", "status": "active",
            "current_period_end": 1_800_000_000, "cancel_at_period_end": true,
            "metadata": {"texink_plan": "pro"},
            "items": {"data": [{"id": "si_1", "quantity": 3,
                "price": {"id": "price_1", "recurring": {"interval": "year"}}}]}
        });
        let s = SubscriptionState::from_object(&old).unwrap();
        assert_eq!(s.quantity, 3);
        assert_eq!(s.interval, "year");
        assert!(s.cancel_at_period_end);
        assert_eq!(s.metadata["texink_plan"], "pro");
        let new = serde_json::json!({
            "id": "sub_2", "customer": {"id": "cus_2"}, "status": "past_due",
            "items": {"data": [{"id": "si_2", "current_period_end": 1_900_000_000,
                "price": {"id": "price_2", "recurring": {"interval": "month"}}}]}
        });
        let s = SubscriptionState::from_object(&new).unwrap();
        assert_eq!(s.customer, "cus_2");
        assert_eq!(s.current_period_end, 1_900_000_000);
        assert_eq!(s.quantity, 1);
        assert_eq!(
            invoice_subscription(
                &serde_json::json!({"parent": {"subscription_details": {"subscription": "sub_2"}}})
            ),
            Some("sub_2")
        );
    }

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
