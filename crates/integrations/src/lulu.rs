//! Lulu Print API client: prices, cover sizes, print jobs and their status,
//! and verified status webhooks. Lulu prints and ships the order; TexInk
//! pays Lulu from its own account and charges the customer through Stripe.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::Sha256;
use subtle::ConstantTimeEq;

#[derive(Debug, Clone)]
pub struct LuluSettings {
    pub client_key: String,
    pub client_secret: String,
    /// `https://api.lulu.com` or the sandbox.
    pub api_url: String,
}

#[derive(Debug, thiserror::Error)]
pub enum LuluError {
    #[error("Lulu answered {status}: {message}")]
    Status { status: u16, message: String },
    #[error("Lulu could not be reached: {0}")]
    Network(String),
    #[error("Lulu sent an unexpected answer: {0}")]
    Decode(String),
}

impl LuluError {
    pub fn status(&self) -> Option<u16> {
        match self {
            Self::Status { status, .. } => Some(*status),
            _ => None,
        }
    }
}

pub type LuluResult<T> = Result<T, LuluError>;

/// Where an order goes.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, utoipa::ToSchema)]
#[schema(as = ShippingAddress)]
#[serde(deny_unknown_fields)]
pub struct Address {
    pub name: String,
    pub street1: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub street2: Option<String>,
    pub city: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state_code: Option<String>,
    /// ISO 3166-1 alpha-2.
    pub country_code: String,
    pub postcode: String,
    pub phone_number: String,
    pub email: String,
}

/// Lulu's price for an order, in the account's currency.
#[derive(Debug, Clone)]
pub struct Cost {
    pub items_excl_tax: f64,
    pub shipping_excl_tax: f64,
    pub tax: f64,
    pub total_incl_tax: f64,
}

#[derive(Debug, Clone)]
pub struct Job {
    pub id: i64,
    /// CREATED, UNPAID, PAYMENT_IN_PROGRESS, PRODUCTION_DELAYED,
    /// PRODUCTION_READY, IN_PRODUCTION, SHIPPED, REJECTED, CANCELED, ERROR.
    pub status: String,
    pub message: Option<String>,
    pub tracking_urls: Vec<String>,
    pub carrier: Option<String>,
    pub arrival_min: Option<String>,
    pub arrival_max: Option<String>,
}

pub struct NewJob<'a> {
    pub external_id: &'a str,
    pub title: &'a str,
    pub pod_package_id: &'a str,
    pub quantity: u32,
    pub interior_url: &'a str,
    pub cover_url: &'a str,
    pub address: &'a Address,
    pub shipping_level: &'a str,
    pub contact_email: &'a str,
}

pub struct Lulu {
    http: reqwest::Client,
    settings: LuluSettings,
    token: Mutex<Option<(String, Instant)>>,
}

impl std::fmt::Debug for Lulu {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Lulu")
            .field("api_url", &self.settings.api_url)
            .finish_non_exhaustive()
    }
}

#[derive(Deserialize)]
struct TokenAnswer {
    access_token: String,
    #[serde(default)]
    expires_in: Option<u64>,
}

fn number(value: &serde_json::Value) -> f64 {
    match value {
        serde_json::Value::String(s) => s.parse().unwrap_or(0.0),
        serde_json::Value::Number(n) => n.as_f64().unwrap_or(0.0),
        _ => 0.0,
    }
}

fn job_from(value: &serde_json::Value) -> LuluResult<Job> {
    let id = value["id"]
        .as_i64()
        .ok_or_else(|| LuluError::Decode("print job without id".into()))?;
    let status = &value["status"];
    let item = &value["line_items"][0];
    let tracking_urls = item["tracking_urls"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|u| u.as_str())
                .filter(|u| u.starts_with("https://") || u.starts_with("http://"))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let text = |v: &serde_json::Value| v.as_str().filter(|s| !s.is_empty()).map(str::to_owned);
    Ok(Job {
        id,
        status: status["name"].as_str().unwrap_or("CREATED").to_owned(),
        message: status["messages"]["info"]
            .as_str()
            .or_else(|| status["message"].as_str())
            .map(|s| s.chars().take(500).collect()),
        tracking_urls,
        carrier: text(&item["carrier_name"]),
        arrival_min: text(&value["estimated_shipping_dates"]["arrival_min"]),
        arrival_max: text(&value["estimated_shipping_dates"]["arrival_max"]),
    })
}

impl Lulu {
    pub fn new(settings: LuluSettings) -> LuluResult<Self> {
        let http = reqwest::Client::builder()
            .user_agent("TexInk")
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(60))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| LuluError::Network(e.to_string()))?;
        let mut settings = settings;
        settings.api_url = settings.api_url.trim_end_matches('/').to_owned();
        Ok(Self {
            http,
            settings,
            token: Mutex::new(None),
        })
    }

    pub fn settings(&self) -> &LuluSettings {
        &self.settings
    }

    async fn token(&self) -> LuluResult<String> {
        if let Ok(guard) = self.token.lock()
            && let Some((token, until)) = guard.as_ref()
            && Instant::now() < *until
        {
            return Ok(token.clone());
        }
        let response = self
            .http
            .post(format!(
                "{}/auth/realms/glasstree/protocol/openid-connect/token",
                self.settings.api_url
            ))
            .basic_auth(
                &self.settings.client_key,
                Some(&self.settings.client_secret),
            )
            .form(&[("grant_type", "client_credentials")])
            .send()
            .await
            .map_err(|e| LuluError::Network(e.to_string()))?;
        if !response.status().is_success() {
            return Err(LuluError::Status {
                status: response.status().as_u16(),
                message: "Lulu refused the API key".into(),
            });
        }
        let answer: TokenAnswer = response
            .json()
            .await
            .map_err(|e| LuluError::Decode(e.to_string()))?;
        let life = answer.expires_in.unwrap_or(3600).saturating_sub(60).max(30);
        if let Ok(mut guard) = self.token.lock() {
            *guard = Some((
                answer.access_token.clone(),
                Instant::now() + Duration::from_secs(life),
            ));
        }
        Ok(answer.access_token)
    }

    async fn call(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<serde_json::Value>,
    ) -> LuluResult<serde_json::Value> {
        let mut retried = false;
        let response = loop {
            let token = self.token().await?;
            let mut request = self
                .http
                .request(method.clone(), format!("{}{path}", self.settings.api_url))
                .bearer_auth(token);
            if let Some(body) = &body {
                request = request.json(body);
            }
            let response = request
                .send()
                .await
                .map_err(|e| LuluError::Network(e.to_string()))?;
            // A token revoked early: get a new one, once. Nothing was done.
            if response.status() == reqwest::StatusCode::UNAUTHORIZED && !retried {
                retried = true;
                if let Ok(mut guard) = self.token.lock() {
                    *guard = None;
                }
                continue;
            }
            break response;
        };
        let status = response.status();
        let text = response
            .text()
            .await
            .map_err(|e| LuluError::Network(e.to_string()))?;
        if !status.is_success() {
            return Err(LuluError::Status {
                status: status.as_u16(),
                message: text.chars().take(500).collect(),
            });
        }
        serde_json::from_str(&text).map_err(|e| LuluError::Decode(e.to_string()))
    }

    /// Lulu's price for printing and shipping.
    pub async fn cost(
        &self,
        pod_package_id: &str,
        page_count: u32,
        quantity: u32,
        address: &Address,
        shipping_level: &str,
    ) -> LuluResult<Cost> {
        let value = self
            .call(
                reqwest::Method::POST,
                "/print-job-cost-calculations/",
                Some(json!({
                    "line_items": [{
                        "pod_package_id": pod_package_id,
                        "page_count": page_count,
                        "quantity": quantity,
                    }],
                    "shipping_address": address,
                    "shipping_option": shipping_level,
                })),
            )
            .await?;
        let items: f64 = value["line_item_costs"]
            .as_array()
            .map(|a| a.iter().map(|c| number(&c["total_cost_excl_tax"])).sum())
            .unwrap_or(0.0);
        let shipping = number(&value["shipping_cost"]["total_cost_excl_tax"]);
        let fulfillment = number(&value["fulfillment_cost"]["total_cost_excl_tax"]);
        Ok(Cost {
            items_excl_tax: items + fulfillment,
            shipping_excl_tax: shipping,
            tax: number(&value["total_tax"]),
            total_incl_tax: number(&value["total_cost_incl_tax"]),
        })
    }

    /// Size of the full cover (back, spine, front, with bleed), in points.
    pub async fn cover_dimensions(
        &self,
        pod_package_id: &str,
        page_count: u32,
    ) -> LuluResult<(f64, f64)> {
        let value = self
            .call(
                reqwest::Method::POST,
                "/cover-dimensions/",
                Some(json!({
                    "pod_package_id": pod_package_id,
                    "interior_page_count": page_count,
                    "unit": "pt",
                })),
            )
            .await?;
        let (w, h) = (number(&value["width"]), number(&value["height"]));
        if w <= 0.0 || h <= 0.0 {
            return Err(LuluError::Decode("no cover size".into()));
        }
        Ok((w, h))
    }

    pub async fn create_job(&self, new: &NewJob<'_>) -> LuluResult<Job> {
        let value = self
            .call(
                reqwest::Method::POST,
                "/print-jobs/",
                Some(json!({
                    "external_id": new.external_id,
                    "contact_email": new.contact_email,
                    "shipping_level": new.shipping_level,
                    "shipping_address": new.address,
                    "line_items": [{
                        "external_id": new.external_id,
                        "title": new.title.chars().take(255).collect::<String>(),
                        "quantity": new.quantity,
                        "printable_normalization": {
                            "pod_package_id": new.pod_package_id,
                            "interior": { "source_url": new.interior_url },
                            "cover": { "source_url": new.cover_url },
                        },
                    }],
                })),
            )
            .await?;
        job_from(&value)
    }

    pub async fn job(&self, id: i64) -> LuluResult<Job> {
        let value = self
            .call(reqwest::Method::GET, &format!("/print-jobs/{id}/"), None)
            .await?;
        job_from(&value)
    }

    /// Cancels a job that has not gone to production yet.
    pub async fn cancel(&self, id: i64) -> LuluResult<()> {
        self.call(
            reqwest::Method::PUT,
            &format!("/print-jobs/{id}/status/"),
            Some(json!({ "name": "CANCELED" })),
        )
        .await?;
        Ok(())
    }

    /// Parses a verified `PRINT_JOB_STATUS_CHANGED` webhook.
    pub fn webhook(&self, body: &[u8], signature: &str) -> Option<Job> {
        if !verify_webhook(&self.settings.client_secret, body, signature) {
            return None;
        }
        let value: serde_json::Value = serde_json::from_slice(body).ok()?;
        if value["topic"] != "PRINT_JOB_STATUS_CHANGED" {
            return None;
        }
        job_from(&value["data"]).ok()
    }
}

/// A short digest of a webhook body, to tell deliveries apart.
pub fn digest(body: &[u8]) -> String {
    use sha2::Digest;
    hex::encode(&Sha256::digest(body)[..8])
}

/// `Lulu-HMAC-SHA256`: HMAC-SHA256 of the raw body with the API secret,
/// accepted in hex or base64.
pub fn verify_webhook(secret: &str, body: &[u8], signature: &str) -> bool {
    if secret.is_empty() {
        return false;
    }
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(secret.as_bytes()) else {
        return false;
    };
    mac.update(body);
    let digest = mac.finalize().into_bytes();
    let signature = signature.trim();
    let hex_ok: bool = hex::encode(digest)
        .as_bytes()
        .ct_eq(signature.to_ascii_lowercase().as_bytes())
        .into();
    let b64_ok: bool = STANDARD
        .encode(digest)
        .as_bytes()
        .ct_eq(signature.as_bytes())
        .into();
    hex_ok || b64_ok
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    #[test]
    fn webhook_signatures_and_jobs() {
        let body = br#"{"topic":"PRINT_JOB_STATUS_CHANGED","data":{"id":7,"status":{"name":"SHIPPED"},"line_items":[{"tracking_urls":["https://track.example/1","javascript:x"],"carrier_name":"UPS"}]}}"#;
        let mut mac = Hmac::<Sha256>::new_from_slice(b"sec").unwrap();
        mac.update(body);
        let sig = hex::encode(mac.finalize().into_bytes());
        assert!(verify_webhook("sec", body, &sig));
        assert!(!verify_webhook("other", body, &sig));
        let lulu = Lulu::new(LuluSettings {
            client_key: "k".into(),
            client_secret: "sec".into(),
            api_url: "http://127.0.0.1:1".into(),
        })
        .unwrap();
        let job = lulu.webhook(body, &sig).unwrap();
        assert_eq!(job.id, 7);
        assert_eq!(job.status, "SHIPPED");
        assert_eq!(job.tracking_urls, vec!["https://track.example/1"]);
        assert_eq!(job.carrier.as_deref(), Some("UPS"));
        assert!(lulu.webhook(body, "bad").is_none());
    }
}
