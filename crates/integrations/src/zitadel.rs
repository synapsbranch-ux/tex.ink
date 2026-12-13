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
        let mut request = request.bearer_auth(&self.settings.token);
        if !body.is_null() {
            request = request.json(body);
        }
        let response = request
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

/// An organization's own identity provider.
#[derive(Debug, Clone)]
pub enum IdentityProvider<'a> {
    Oidc {
        name: &'a str,
        issuer: &'a str,
        client_id: &'a str,
        client_secret: &'a str,
    },
    Saml {
        name: &'a str,
        metadata_url: &'a str,
    },
}

impl Zitadel {
    async fn org_call(
        &self,
        method: reqwest::Method,
        org: &str,
        path: &str,
        body: &serde_json::Value,
    ) -> Result<serde_json::Value, ZitadelError> {
        self.send(
            self.http
                .request(method, format!("{}{path}", self.settings.api_url))
                .header("x-zitadel-orgid", org),
            body,
        )
        .await
    }

    /// Adds the organization's identity provider and offers it on the
    /// organization's login page, with domain discovery on so people with
    /// a verified domain go straight to it. Returns the provider id.
    pub async fn add_identity_provider(
        &self,
        org: &str,
        idp: &IdentityProvider<'_>,
    ) -> Result<String, ZitadelError> {
        // People who sign in this way get a Zitadel account on first use and
        // are matched to an existing one by email.
        let options = json!({
            "isLinkingAllowed": true,
            "isCreationAllowed": true,
            "isAutoCreation": true,
            "isAutoUpdate": true,
            "autoLinking": "AUTO_LINKING_OPTION_EMAIL",
        });
        let (path, body) = match idp {
            IdentityProvider::Oidc {
                name,
                issuer,
                client_id,
                client_secret,
            } => (
                "/management/v1/idps/generic_oidc",
                json!({
                    "name": name,
                    "issuer": issuer,
                    "clientId": client_id,
                    "clientSecret": client_secret,
                    "scopes": ["openid", "profile", "email"],
                    "providerOptions": options,
                    "isIdTokenMapping": true,
                }),
            ),
            IdentityProvider::Saml { name, metadata_url } => (
                "/management/v1/idps/saml",
                json!({
                    "name": name,
                    "metadataUrl": metadata_url,
                    "binding": "SAML_BINDING_POST",
                    "withSignedRequest": true,
                    "providerOptions": options,
                }),
            ),
        };
        let answer = self
            .org_call(reqwest::Method::POST, org, path, &body)
            .await?;
        let id = answer["id"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| ZitadelError::Decode("no id".into()))?;
        // The organization needs its own login policy to list its provider.
        let policy = json!({
            "allowUsernamePassword": true,
            "allowRegister": false,
            "allowExternalIdp": true,
            "allowDomainDiscovery": true,
            "ignoreUnknownUsernames": true,
        });
        match self
            .org_call(
                reqwest::Method::POST,
                org,
                "/management/v1/policies/login",
                &policy,
            )
            .await
        {
            Ok(_) | Err(ZitadelError::Status { status: 409, .. }) => {}
            Err(e) => return Err(e),
        }
        let link = json!({ "idpId": id, "ownerType": "IDP_OWNER_TYPE_ORG" });
        match self
            .org_call(
                reqwest::Method::POST,
                org,
                "/management/v1/policies/login/idps",
                &link,
            )
            .await
        {
            Ok(_) | Err(ZitadelError::Status { status: 409, .. }) => Ok(id),
            Err(e) => Err(e),
        }
    }

    /// Removes an identity provider from the organization.
    pub async fn delete_identity_provider(&self, org: &str, id: &str) -> Result<(), ZitadelError> {
        match self
            .org_call(
                reqwest::Method::DELETE,
                org,
                &format!("/management/v1/idps/{id}"),
                &serde_json::Value::Null,
            )
            .await
        {
            Ok(_) | Err(ZitadelError::Status { status: 404, .. }) => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// Registers a domain TexInk verified with the organization, so
    /// Zitadel's domain discovery sends its people to their provider. The
    /// instance must not ask Zitadel to validate organization domains again.
    pub async fn add_domain(&self, org: &str, domain: &str) -> Result<(), ZitadelError> {
        match self
            .org_call(
                reqwest::Method::POST,
                org,
                "/management/v1/orgs/me/domains",
                &json!({ "domain": domain }),
            )
            .await
        {
            Ok(_) | Err(ZitadelError::Status { status: 409, .. }) => Ok(()),
            Err(e) => Err(e),
        }
    }
}
