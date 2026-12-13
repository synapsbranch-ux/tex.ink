//! Zitadel management: each team is backed by a Zitadel organization, so an
//! institution can later attach its own identity provider to it. TexInk
//! calls Zitadel with a service user's personal access token.

use std::time::Duration;

use serde_json::json;

#[derive(Debug, Clone)]
pub struct ZitadelSettings {
    /// The Zitadel instance, such as `https://auth.tex.ink`.
    pub api_url: String,
    /// Personal access token of a service user with the IAM_ORG_MANAGER role.
    pub token: String,
}

#[derive(Debug, thiserror::Error)]
pub enum ZitadelError {
    #[error("Zitadel answered {status}: {message}")]
    Status { status: u16, message: String },
    #[error("Zitadel could not be reached: {0}")]
    Network(String),
    #[error("Zitadel sent an unexpected answer: {0}")]
    Decode(String),
}

#[derive(Clone)]
pub struct Zitadel {
    http: reqwest::Client,
    settings: ZitadelSettings,
}

impl Zitadel {
    pub fn new(mut settings: ZitadelSettings) -> Result<Self, ZitadelError> {
        let http = reqwest::Client::builder()
            .user_agent("TexInk")
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| ZitadelError::Network(e.to_string()))?;
        settings.api_url = settings.api_url.trim_end_matches('/').to_owned();
        Ok(Self { http, settings })
    }

    /// Creates an organization named `name` with the user `admin_subject`
    /// (their Zitadel user id) as its owner. Returns the organization id.
    pub async fn create_organization(
        &self,
        name: &str,
        admin_subject: &str,
    ) -> Result<String, ZitadelError> {
        let body = json!({
            "name": name,
            "admins": [{ "userId": admin_subject, "roles": ["ORG_OWNER"] }],
        });
        let answer = self.post("/v2/organizations", &body).await?;
        answer["organizationId"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| ZitadelError::Decode("no organizationId".into()))
    }

    async fn post(
        &self,
        path: &str,
        body: &serde_json::Value,
    ) -> Result<serde_json::Value, ZitadelError> {
        self.send(
            self.http.post(format!("{}{path}", self.settings.api_url)),
            body,
        )
        .await
    }

    async fn send(
        &self,
        request: reqwest::RequestBuilder,
        body: &serde_json::Value,
    ) -> Result<serde_json::Value, ZitadelError> {
        let response = request
            .bearer_auth(&self.settings.token)
            .json(body)
            .send()
            .await
            .map_err(|e| ZitadelError::Network(e.to_string()))?;
        let status = response.status();
        let text = response
            .text()
            .await
            .map_err(|e| ZitadelError::Network(e.to_string()))?;
        if !status.is_success() {
            return Err(ZitadelError::Status {
                status: status.as_u16(),
                message: text.chars().take(300).collect(),
            });
        }
        if text.trim().is_empty() {
            return Ok(serde_json::Value::Null);
        }
        serde_json::from_str(&text).map_err(|e| ZitadelError::Decode(e.to_string()))
    }
}
