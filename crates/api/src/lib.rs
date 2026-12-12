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
        .merge(routes::projects::router())
        .merge(routes::tokens::router())
        .with_state(ctx)
}

#[derive(OpenApi)]
#[openapi(
    paths(
        routes::me::get_me,
        routes::me::get_entitlements,
        routes::plans::list_plans,
        routes::projects::list_projects,
        routes::projects::create_project,
        routes::projects::get_project,
        routes::projects::update_project,
        routes::projects::delete_project,
        routes::projects::archive_project,
        routes::projects::unarchive_project,
        routes::projects::trash_project,
        routes::projects::restore_project,
        routes::projects::leave_project,
        routes::projects::transfer_project,
        routes::projects::move_project,
        routes::projects::list_workspaces,
        routes::tokens::list_tokens,
        routes::tokens::create_token,
        routes::tokens::revoke_token,
    ),
    components(schemas(
        routes::me::Me,
        routes::plans::PlanInfo,
        routes::projects::Project,
        routes::projects::UserRef,
        routes::projects::CompilerName,
        routes::projects::View,
        routes::projects::Sort,
        routes::projects::Order,
        routes::projects::CreateProject,
        routes::projects::UpdateProject,
        routes::projects::TransferProject,
        routes::projects::MoveProject,
        routes::projects::Workspace,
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
