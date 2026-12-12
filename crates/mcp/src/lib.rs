//! Model Context Protocol server over Streamable HTTP, at `/mcp`.
//!
//! An external AI client (Claude, an IDE, a script) works on a member's
//! projects with a personal access token. The token acts with its owner's
//! project roles and its own scope: read tokens see the read tools only;
//! write tools also need the `mcp_write` plan feature. Text edits arrive in
//! the live document as suggestions for a person to accept, like the
//! built-in assistant's. Requests are stateless, so any server instance
//! answers any request.

mod server;
mod tools;

use std::sync::Arc;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::header::{AUTHORIZATION, WWW_AUTHENTICATE};
use axum::http::{HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use texink_api::{ApiContext, Bucket};
use texink_auth::{AuthMethod, bearer};
use texink_contracts::{ApiError, ErrorCode};

pub use server::TexInkMcp;

/// Largest JSON-RPC request body.
const MAX_BODY: usize = 4 * 1024 * 1024;

/// The `/mcp` route. `public_url` and `internal_url` are the addresses
/// clients reach the server at: requests naming another host are refused
/// (DNS rebinding), and browsers may only call from the web app's origin.
pub fn router<S>(ctx: ApiContext, public_url: &str, internal_url: &str) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    let mut hosts = vec![
        "localhost".to_owned(),
        "127.0.0.1".to_owned(),
        "::1".to_owned(),
    ];
    for url in [public_url, internal_url] {
        let authority = authority(url);
        let host = host_of(&authority);
        for name in [authority.clone(), host] {
            if !name.is_empty() && !hosts.contains(&name) {
                hosts.push(name);
            }
        }
    }
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_sse_keep_alive(None)
        .with_max_request_body_bytes(MAX_BODY)
        .with_allowed_hosts(hosts)
        .with_allowed_origins([origin(public_url)]);
    let mcp = TexInkMcp::new(ctx.clone());
    let service = StreamableHttpService::new(
        move || Ok(mcp.clone()),
        Arc::new(NeverSessionManager::default()),
        config,
    );
    Router::new()
        .route_service("/mcp", service)
        .layer(middleware::from_fn_with_state(ctx, authenticate))
}

/// Admits personal access tokens only, applies the per-token rate limit and
/// hands the principal to the MCP handlers through the request extensions.
async fn authenticate(State(ctx): State<ApiContext>, mut request: Request, next: Next) -> Response {
    let header = request
        .headers()
        .get(AUTHORIZATION)
        .and_then(|v| v.to_str().ok());
    let Some(token) = bearer(header) else {
        return challenge(ApiError::new(
            ErrorCode::Unauthenticated,
            "send a TexInk personal access token as a bearer token",
        ));
    };
    let principal = match ctx.auth.authenticate(token).await {
        Ok(principal) => principal,
        Err(error) => return challenge(error),
    };
    let AuthMethod::Token { id, .. } = principal.via else {
        return challenge(ApiError::new(
            ErrorCode::Unauthenticated,
            "MCP takes a personal access token, created on the account page",
        ));
    };
    if let Err(error) = ctx.limits.check(Bucket::TokenRequests, &id.to_string()) {
        return error.into_response();
    }
    request.extensions_mut().insert(principal);
    next.run(request).await
}

fn challenge(error: ApiError) -> Response {
    let mut response = error.into_response();
    if response.status() == StatusCode::UNAUTHORIZED {
        response.headers_mut().insert(
            WWW_AUTHENTICATE,
            HeaderValue::from_static("Bearer realm=\"texink\""),
        );
    }
    response
}

/// `host[:port]` of a URL.
fn authority(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split(['/', '?', '#'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
}

/// The host of an authority, without the port.
fn host_of(authority: &str) -> String {
    if let Some(v6) = authority.strip_prefix('[') {
        return v6.split(']').next().unwrap_or_default().to_owned();
    }
    authority.split(':').next().unwrap_or_default().to_owned()
}

/// `scheme://host[:port]` of a URL, as browsers send it in `Origin`.
fn origin(url: &str) -> String {
    let scheme = url.split_once("://").map_or("https", |(scheme, _)| scheme);
    format!("{scheme}://{}", authority(url))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_addresses() {
        assert_eq!(authority("https://tex.ink/app"), "tex.ink");
        assert_eq!(authority("http://127.0.0.1:8080"), "127.0.0.1:8080");
        assert_eq!(host_of("127.0.0.1:8080"), "127.0.0.1");
        assert_eq!(host_of("[::1]:80"), "::1");
        assert_eq!(origin("https://Tex.ink/x"), "https://tex.ink");
    }
}
