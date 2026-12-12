use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use serde::Serialize;
use utoipa::ToSchema;

use crate::ApiContext;

pub fn router() -> Router<ApiContext> {
    Router::new().route("/client-config", get(client_config))
}

/// What a browser app needs before sign-in. Holds no secrets: the web app is
/// a public OIDC client that signs in with PKCE.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct ClientConfig {
    /// Zitadel issuer URL.
    pub issuer: String,
    /// OIDC client id of the web app.
    pub web_client_id: String,
    /// Scopes the web app requests.
    pub scopes: Vec<String>,
}

impl ClientConfig {
    pub fn from_config(config: &texink_config::AuthConfig) -> Self {
        let mut scopes: Vec<String> = ["openid", "profile", "email", "offline_access"]
            .into_iter()
            .map(String::from)
            .collect();
        // Zitadel only puts the project id in `aud` when this scope is asked for.
        scopes.extend(
            config
                .audiences
                .iter()
                .map(|aud| format!("urn:zitadel:iam:org:project:id:{aud}:aud")),
        );
        Self {
            issuer: config.issuer.clone(),
            web_client_id: config.web_client_id.clone(),
            scopes,
        }
    }
}

/// Sign-in settings for the browser apps. No sign-in needed.
#[utoipa::path(get, path = "/api/v1/client-config", tag = "meta",
    responses((status = 200, body = ClientConfig)))]
pub async fn client_config(State(ctx): State<ApiContext>) -> Json<ClientConfig> {
    Json(ctx.client.clone())
}
