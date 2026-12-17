use std::time::{Duration, Instant};

use axum::extract::{MatchedPath, Request};
use axum::http::{HeaderName, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use texink_contracts::{ApiError, ErrorCode};
use tower::ServiceBuilder;
use tower_http::request_id::{MakeRequestUuid, PropagateRequestIdLayer, SetRequestIdLayer};
use tower_http::services::{ServeDir, ServeFile};
use tower_http::set_header::SetResponseHeaderLayer;
use tower_http::timeout::TimeoutLayer;
use tower_http::trace::TraceLayer;

use crate::health;
use crate::state::AppState;

const REQUEST_ID: HeaderName = HeaderName::from_static("x-request-id");

/// What API handlers (and jobs that reuse them) need.
pub fn api_context(state: &AppState) -> texink_api::ApiContext {
    texink_api::ApiContext {
        db: state.db().clone(),
        auth: state.auth().clone(),
        limits: state.limits().clone(),
        storage: state.storage().clone(),
        collab_tokens: state.collab_tokens().clone(),
        synctex: state.synctex().clone(),
        ai: state.ai().clone(),
        client: texink_api::routes::client_config::ClientConfig::from_config(&state.config().auth),
        github: state.github().cloned(),
        zotero: state.zotero().cloned(),
        print: state.print().cloned(),
        billing: state.billing().cloned(),
        zitadel: zitadel(&state.config().auth),
        dns_resolver_url: state.config().auth.dns_resolver_url.clone(),
        mailer: state.mailer().clone(),
        user_events: state.user_events().clone(),
        public_url: state
            .config()
            .server
            .public_url
            .trim_end_matches('/')
            .to_owned(),
        support: texink_api::support::SupportSettings::from_config(&state.config().support),
        crm: state.config().crm.clone(),
    }
}

fn zitadel(auth: &texink_config::AuthConfig) -> Option<texink_integrations::zitadel::Zitadel> {
    if auth.management_token.trim().is_empty() || auth.issuer.is_empty() {
        return None;
    }
    texink_integrations::zitadel::Zitadel::new(texink_integrations::zitadel::ZitadelSettings {
        api_url: if auth.management_url.is_empty() {
            auth.issuer.clone()
        } else {
            auth.management_url.clone()
        },
        token: auth.management_token.clone(),
    })
    .inspect_err(|error| tracing::warn!(%error, "Zitadel management is off"))
    .ok()
}

/// Builds the full router: API under `/api/v1`, health and metrics, and the
/// built web app as a single-page application when `server.web_dir` is set.
pub fn build_router(state: AppState) -> Router {
    let api_context = api_context(&state);
    let api = texink_api::router(api_context.clone())
        .merge(texink_admin::router().with_state(api_context.clone()))
        .merge(texink_admin::lifetime::router().with_state(api_context.clone()))
        .route(
            "/openapi.json",
            get(|| async { Json(crate::openapi::document()) }),
        )
        .fallback(api_not_found);

    let mut router = Router::new()
        .route("/health", get(health::live))
        .route("/health/ready", get(health::ready))
        .route("/metrics", get(health::metrics))
        .nest("/api/v1", api)
        .merge(texink_mcp::router(
            api_context,
            &state.config().server.public_url,
            &state.config().server.internal_url(),
        ));

    if state.runs(crate::Role::Collab) {
        let config = state.config();
        let allowed_origin = (config.mode == texink_config::Mode::Production)
            .then(|| origin_of(&config.server.public_url));
        router = router.merge(texink_collab::router(texink_collab::CollabState {
            hub: state.hub().clone(),
            tokens: state.collab_tokens().clone(),
            allowed_origin,
        }));
    }

    if state.runs(crate::Role::Compile) {
        router = router.merge(texink_compile::router(state.scheduler().clone()));
    }

    // The admin console is its own single-page app, under /admin.
    if let Some(dir) = state.config().server.admin_dir.clone() {
        let index = dir.join("index.html");
        let html = std::fs::read_to_string(&index).unwrap_or_else(|error| {
            tracing::error!(path = %index.display(), %error, "admin_dir has no readable index.html");
            String::new()
        });
        let policy = crate::csp::web_policy(state.config(), &html);
        let admin = ServiceBuilder::new()
            .layer(SetResponseHeaderLayer::overriding(
                header::CONTENT_SECURITY_POLICY,
                HeaderValue::from_str(&policy)
                    .unwrap_or_else(|_| HeaderValue::from_static("default-src 'self'")),
            ))
            .service(ServeDir::new(dir).fallback(ServeFile::new(index)));
        router = router.nest_service("/admin", admin);
    }

    if let Some(dir) = state.config().server.web_dir.clone() {
        let index = dir.join("index.html");
        let html = std::fs::read_to_string(&index).unwrap_or_else(|error| {
            tracing::error!(path = %index.display(), %error, "web_dir has no readable index.html");
            String::new()
        });
        let policy = crate::csp::web_policy(state.config(), &html);
        let web = ServiceBuilder::new()
            .layer(SetResponseHeaderLayer::overriding(
                header::CONTENT_SECURITY_POLICY,
                HeaderValue::from_str(&policy)
                    .unwrap_or_else(|_| HeaderValue::from_static("default-src 'self'")),
            ))
            .service(ServeDir::new(dir).fallback(ServeFile::new(index)));
        router = router.fallback_service(web);
    }

    let timeout = Duration::from_secs(state.config().server.request_timeout_secs);
    router
        .route_layer(middleware::from_fn(record_metrics))
        .layer(
            ServiceBuilder::new()
                .layer(SetRequestIdLayer::new(REQUEST_ID, MakeRequestUuid))
                .layer(TraceLayer::new_for_http().make_span_with(|request: &Request| {
                    let id = request
                        .headers()
                        .get(&REQUEST_ID)
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or_default();
                    tracing::info_span!("http", method = %request.method(), uri = %request.uri().path(), request_id = %id)
                }))
                .layer(PropagateRequestIdLayer::new(REQUEST_ID))
                .layer(TimeoutLayer::with_status_code(StatusCode::REQUEST_TIMEOUT, timeout))
                .layer(SetResponseHeaderLayer::if_not_present(
                    header::X_CONTENT_TYPE_OPTIONS,
                    HeaderValue::from_static("nosniff"),
                ))
                .layer(SetResponseHeaderLayer::if_not_present(
                    header::REFERRER_POLICY,
                    HeaderValue::from_static("strict-origin-when-cross-origin"),
                ))
                .layer(SetResponseHeaderLayer::if_not_present(
                    header::X_FRAME_OPTIONS,
                    HeaderValue::from_static("DENY"),
                )),
        )
        .with_state(state)
}

/// `scheme://host[:port]` of a URL, the form browsers send in `Origin`.
fn origin_of(url: &str) -> String {
    let url = url.trim_end_matches('/');
    match url.find("://") {
        Some(scheme_end) => {
            let rest = &url[scheme_end + 3..];
            let host_end = rest.find('/').map_or(url.len(), |i| scheme_end + 3 + i);
            url[..host_end].to_owned()
        }
        None => url.to_owned(),
    }
}

async fn api_not_found() -> Response {
    ApiError::new(ErrorCode::NotFound, "no such API route").into_response()
}

async fn record_metrics(request: Request, next: Next) -> Response {
    let start = Instant::now();
    let method = request.method().to_string();
    let route = request
        .extensions()
        .get::<MatchedPath>()
        .map(|p| p.as_str().to_owned())
        .unwrap_or_else(|| "unmatched".to_owned());
    let response = next.run(request).await;
    let status = response.status().as_u16().to_string();
    let labels = [("method", method), ("route", route), ("status", status)];
    metrics::counter!(texink_telemetry::names::HTTP_REQUESTS, &labels).increment(1);
    metrics::histogram!(texink_telemetry::names::HTTP_DURATION, &labels)
        .record(start.elapsed().as_secs_f64());
    response
}
