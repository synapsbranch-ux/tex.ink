//! REST API at `/api/v1`: route handlers, the authenticated-user extractor
//! and the OpenAPI description of every route.

mod extract;
pub mod ratelimit;
pub mod routes;

use axum::Router;
use axum::extract::FromRef;
use texink_auth::Authenticator;
use texink_db::Db;
use utoipa::OpenApi;

pub use extract::CurrentUser;
pub use ratelimit::{Bucket, RateLimiter};

/// What API handlers need from the server.
#[derive(Clone)]
pub struct ApiContext {
    pub db: Db,
    pub auth: Authenticator,
    pub limits: RateLimiter,
}

impl FromRef<ApiContext> for Authenticator {
    fn from_ref(ctx: &ApiContext) -> Self {
        ctx.auth.clone()
    }
}

impl FromRef<ApiContext> for RateLimiter {
    fn from_ref(ctx: &ApiContext) -> Self {
        ctx.limits.clone()
    }
}

/// All API routes, relative to `/api/v1`.
pub fn router<S>(ctx: ApiContext) -> Router<S>
where
    S: Clone + Send + Sync + 'static,
{
    Router::new()
        .merge(routes::me::router())
        .merge(routes::plans::router())
        .merge(routes::tokens::router())
        .with_state(ctx)
}

#[derive(OpenApi)]
#[openapi(
    paths(
        routes::me::get_me,
        routes::me::get_entitlements,
        routes::plans::list_plans,
        routes::tokens::list_tokens,
        routes::tokens::create_token,
        routes::tokens::revoke_token,
    ),
    components(schemas(
        routes::me::Me,
        routes::plans::PlanInfo,
        routes::tokens::TokenInfo,
        routes::tokens::CreateToken,
        routes::tokens::CreatedToken,
        routes::tokens::Scope,
        texink_entitlements::Entitlements,
        texink_entitlements::PlanSource,
    )),
    modifiers(&BearerAuth)
)]
pub struct ApiDoc;

struct BearerAuth;

impl utoipa::Modify for BearerAuth {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        use utoipa::openapi::security::{Http, HttpAuthScheme, SecurityScheme};
        let components = openapi.components.get_or_insert_with(Default::default);
        components.add_security_scheme(
            "bearer",
            SecurityScheme::Http(Http::new(HttpAuthScheme::Bearer)),
        );
    }
}
