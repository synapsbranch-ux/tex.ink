//! Institutions: a team verifies the email domains it owns (a DNS TXT
//! record), chooses whether people on them may join at once or ask first,
//! approves requests, and connects its own identity provider (OIDC or SAML,
//! held in the team's Zitadel organization) so its people sign in with
//! their institutional account.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, patch, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use texink_contracts::{ApiError, ErrorCode};
use texink_db::institutions::{NewIdentityProvider, TeamDomain};
use texink_db::teams::TeamRole;
use texink_entitlements::Feature;
use texink_integrations::zitadel::{IdentityProvider, Zitadel};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{ApiContext, Bucket, CurrentUser};

/// Where the verification record goes, below the domain.
const RECORD_PREFIX: &str = "_texink-challenge";
const RECORD_VALUE_PREFIX: &str = "texink-verify=";

/// Domains anyone can get an address on: a team cannot claim them.
const PUBLIC_DOMAINS: &[&str] = &[
    "gmail.com",
    "googlemail.com",
    "outlook.com",
    "hotmail.com",
    "live.com",
    "msn.com",
    "yahoo.com",
    "icloud.com",
    "me.com",
    "aol.com",
    "proton.me",
    "protonmail.com",
    "gmx.com",
    "gmx.de",
    "mail.com",
    "yandex.com",
    "zoho.com",
    "qq.com",
    "163.com",
    "example.com",
];

pub fn router() -> Router<ApiContext> {
    Router::new()
        .route("/teams/{id}/domains", get(list_domains).post(add_domain))
        .route(
            "/teams/{id}/domains/{domain}",
            patch(set_policy).delete(remove_domain),
        )
        .route("/teams/{id}/domains/{domain}/verify", post(verify_domain))
        .route("/teams/{id}/join-requests", get(list_requests))
        .route(
            "/teams/{id}/join-requests/{user}",
            post(approve_request).delete(deny_request),
        )
        .route(
            "/teams/{id}/sso",
            get(get_sso).put(set_sso).delete(remove_sso),
        )
        .route("/me/team-suggestions", get(my_suggestions))
        .route("/me/team-suggestions/{team}", delete(dismiss_suggestion))
        .route("/me/team-suggestions/{team}/join", post(join_suggestion))
        .route("/sso/discover", get(discover))
}

// ---------------------------------------------------------------------------
// Shapes

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum JoinPolicy {
    /// People on the domain join at once.
    Invite,
    /// They ask; an admin approves.
    Request,
    /// Nothing is suggested.
    Off,
}

impl JoinPolicy {
    fn as_str(self) -> &'static str {
        match self {
            Self::Invite => "invite",
            Self::Request => "request",
            Self::Off => "off",
        }
    }

    fn parse(s: &str) -> Self {
        match s {
            "invite" => Self::Invite,
            "off" => Self::Off,
            _ => Self::Request,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DomainView {
    pub id: Uuid,
    pub domain: String,
    pub policy: JoinPolicy,
    pub verified: bool,
    /// The TXT record to publish: its name and value.
    pub record_name: String,
    pub record_value: String,
    #[serde(with = "time::serde::rfc3339::option")]
    pub verified_at: Option<OffsetDateTime>,
}

impl From<TeamDomain> for DomainView {
    fn from(d: TeamDomain) -> Self {
        Self {
            id: d.id,
            record_name: format!("{RECORD_PREFIX}.{}", d.domain),
            record_value: format!("{RECORD_VALUE_PREFIX}{}", d.token),
            domain: d.domain,
            policy: JoinPolicy::parse(&d.policy),
            verified: d.verified_at.is_some(),
            verified_at: d.verified_at,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AddDomain {
    pub domain: String,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DomainPolicyBody {
    pub policy: JoinPolicy,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct JoinRequestView {
    pub user_id: Uuid,
    pub name: String,
    pub email: String,
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TeamSuggestion {
    pub team_id: Uuid,
    pub team_name: String,
    /// `invite`: join at once; `request`: ask an admin.
    pub policy: JoinPolicy,
    /// A request is waiting for an admin.
    pub requested: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SuggestionOutcome {
    /// The caller is now a member (else the request waits for an admin).
    pub joined: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SsoInfo {
    /// Company sign-in can be set up on this installation.
    pub available: bool,
    /// `oidc` or `saml`, when connected.
    pub kind: Option<String>,
    pub name: Option<String>,
    pub issuer: Option<String>,
    pub client_id: Option<String>,
    pub metadata_url: Option<String>,
    #[serde(with = "time::serde::rfc3339::option")]
    pub connected_at: Option<OffsetDateTime>,
    /// Where to register TexInk in the company's identity provider.
    pub redirect_uri: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SsoBody {
    /// `oidc` or `saml`.
    pub kind: String,
    /// Shown on the sign-in button, such as "University of Lyon".
    pub name: String,
    pub issuer: Option<String>,
    pub client_id: Option<String>,
    /// Sent to Zitadel only; TexInk never stores it.
    pub client_secret: Option<String>,
    pub metadata_url: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct DiscoverQuery {
    pub email: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SsoDiscovery {
    /// The organization's name, for the button.
    pub name: String,
    /// Scopes to add to the sign-in request so Zitadel opens the
    /// organization's login with its identity provider.
    pub scopes: Vec<String>,
}

// ---------------------------------------------------------------------------
// Helpers

async fn require_admin(ctx: &ApiContext, id: Uuid, me: Uuid) -> Result<(), ApiError> {
    match ctx.db.teams().role_of(id, me).await? {
        Some(TeamRole::Admin) => Ok(()),
        Some(TeamRole::Member) => Err(ApiError::new(
            ErrorCode::Forbidden,
            "only team admins can do this",
        )),
        None => Err(ApiError::not_found("team")),
    }
}

async fn require_team_plan(ctx: &ApiContext, id: Uuid) -> Result<(), ApiError> {
    texink_entitlements::resolve_for_workspace(&ctx.db, id)
        .await?
        .require(Feature::TeamFeatures)
}

/// A domain name as people type it: lowercase, no scheme, no trailing dot.
pub fn normalize_domain(input: &str) -> Result<String, ApiError> {
    let d = input
        .trim()
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_start_matches('@')
        .trim_end_matches('/')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    let bad = || ApiError::new(ErrorCode::BadRequest, "enter a domain such as univ-lyon.fr");
    if d.len() < 3 || d.len() > 253 || !d.contains('.') {
        return Err(bad());
    }
    for label in d.split('.') {
        if label.is_empty()
            || label.len() > 63
            || label.starts_with('-')
            || label.ends_with('-')
            || !label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return Err(bad());
        }
    }
    if PUBLIC_DOMAINS.contains(&d.as_str()) {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            "anyone can get an address on this domain, so no team can claim it",
        ));
    }
    Ok(d)
}

fn email_domain(email: &str) -> Option<String> {
    email
        .rsplit_once('@')
        .map(|(_, d)| d.trim().to_ascii_lowercase())
        .filter(|d| !d.is_empty())
}

fn zitadel(ctx: &ApiContext) -> Result<&Zitadel, ApiError> {
    ctx.zitadel.as_ref().ok_or_else(|| {
        ApiError::new(
            ErrorCode::Unavailable,
            "company sign-in is not set up on this installation",
        )
    })
}

fn zitadel_failed(error: texink_integrations::zitadel::ZitadelError) -> ApiError {
    tracing::warn!(%error, "Zitadel call failed");
    match error {
        texink_integrations::zitadel::ZitadelError::Status {
            status: 400,
            message,
        } => ApiError::new(
            ErrorCode::BadRequest,
            format!("the sign-in service refused these settings: {message}"),
        ),
        _ => ApiError::new(
            ErrorCode::Unavailable,
            "the sign-in service could not be reached; try again in a moment",
        ),
    }
}

async fn record(ctx: &ApiContext, id: Uuid, actor: Uuid, action: &str, detail: Option<&str>) {
    if let Err(error) = ctx
        .db
        .teams()
        .record(id, Some(actor), action, None, None, detail)
        .await
    {
        tracing::error!(%error, "could not record a team event");
    }
}

async fn add_member(ctx: &ApiContext, id: Uuid, user: Uuid) -> Result<(), ApiError> {
    ctx.db
        .teams()
        .add_member(id, user, TeamRole::Member)
        .await?;
    if let Err(error) = crate::billing::sync_seats(ctx).await {
        tracing::warn!(%error, "seat sync failed");
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Domains

#[utoipa::path(get, operation_id = "institutions_list_domains", path = "/api/v1/teams/{id}/domains",
    tag = "teams", security(("bearer" = [])), params(("id" = Uuid, Path)),
    responses((status = 200, body = Vec<DomainView>), (status = 403, body = texink_contracts::ErrorBody)))]
pub async fn list_domains(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<DomainView>>, ApiError> {
    require_admin(&ctx, id, principal.user_id()).await?;
    Ok(Json(
        ctx.db
            .institutions()
            .domains(id)
            .await?
            .into_iter()
            .map(Into::into)
            .collect(),
    ))
}

/// Adds a domain to verify with a DNS TXT record. Team plan, admins only.
#[utoipa::path(post, operation_id = "institutions_add_domain", path = "/api/v1/teams/{id}/domains",
    tag = "teams", security(("bearer" = [])), params(("id" = Uuid, Path)), request_body = AddDomain,
    responses((status = 201, body = DomainView), (status = 409, body = texink_contracts::ErrorBody)))]
pub async fn add_domain(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<AddDomain>,
) -> Result<(StatusCode, Json<DomainView>), ApiError> {
    principal.require_write()?;
    let me = principal.user_id();
    require_admin(&ctx, id, me).await?;
    require_team_plan(&ctx, id).await?;
    let domain = normalize_domain(&body.domain)?;
    if ctx.db.institutions().domains(id).await?.len() >= 20 {
        return Err(ApiError::new(
            ErrorCode::Conflict,
            "a team lists at most 20 domains",
        ));
    }
    let token = super::sharing::random_token()?;
    let row = ctx
        .db
        .institutions()
        .add_domain(id, &domain, &token[..32], me)
        .await?;
    record(&ctx, id, me, "domain_added", Some(&domain)).await;
    Ok((StatusCode::CREATED, Json(row.into())))
}

/// Looks up the TXT record and marks the domain verified when it is there.
#[utoipa::path(post, operation_id = "institutions_verify_domain", path = "/api/v1/teams/{id}/domains/{domain}/verify",
    tag = "teams", security(("bearer" = [])), params(("id" = Uuid, Path), ("domain" = Uuid, Path)),
    responses((status = 200, body = DomainView), (status = 409, body = texink_contracts::ErrorBody),
        (status = 503, body = texink_contracts::ErrorBody)))]
pub async fn verify_domain(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, domain_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<DomainView>, ApiError> {
    principal.require_write()?;
    let me = principal.user_id();
    require_admin(&ctx, id, me).await?;
    ctx.limits
        .check(Bucket::TokenAdmin, &format!("domains:{me}"))?;
    let domain = ctx.db.institutions().domain(id, domain_id).await?;
    if domain.verified_at.is_none() {
        let name = format!("{RECORD_PREFIX}.{}", domain.domain);
        let expected = format!("{RECORD_VALUE_PREFIX}{}", domain.token);
        let records = texink_integrations::dns::txt_records(&ctx.dns_resolver_url, &name)
            .await
            .map_err(|error| {
                tracing::warn!(%error, "DNS lookup failed");
                ApiError::new(
                    ErrorCode::Unavailable,
                    "the DNS lookup failed; try again in a moment",
                )
            })?;
        if !records.iter().any(|r| r.trim() == expected) {
            return Err(ApiError::new(
                ErrorCode::Conflict,
                format!(
                    "no TXT record {name} with the value {expected} yet; DNS changes can take a few minutes"
                ),
            ));
        }
        ctx.db.institutions().mark_verified(domain.id).await?;
        record(&ctx, id, me, "domain_verified", Some(&domain.domain)).await;
        // Zitadel's domain discovery sends people on this domain to the
        // team's identity provider.
        if let (Some(z), Ok(team)) = (ctx.zitadel.as_ref(), ctx.db.teams().get(id).await)
            && let Some(org) = team.zitadel_org_id.as_deref()
            && let Err(error) = z.add_domain(org, &domain.domain).await
        {
            tracing::warn!(%error, domain = %domain.domain, "domain not registered with Zitadel");
        }
    }
    Ok(Json(
        ctx.db.institutions().domain(id, domain_id).await?.into(),
    ))
}

#[utoipa::path(patch, operation_id = "institutions_set_policy", path = "/api/v1/teams/{id}/domains/{domain}",
    tag = "teams", security(("bearer" = [])), params(("id" = Uuid, Path), ("domain" = Uuid, Path)),
    request_body = DomainPolicyBody,
    responses((status = 200, body = DomainView), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn set_policy(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, domain_id)): Path<(Uuid, Uuid)>,
    Json(body): Json<DomainPolicyBody>,
) -> Result<Json<DomainView>, ApiError> {
    principal.require_write()?;
    let me = principal.user_id();
    require_admin(&ctx, id, me).await?;
    ctx.db
        .institutions()
        .set_policy(id, domain_id, body.policy.as_str())
        .await?;
    let domain = ctx.db.institutions().domain(id, domain_id).await?;
    let detail = format!("{}: {}", domain.domain, body.policy.as_str());
    record(&ctx, id, me, "domain_policy_changed", Some(&detail)).await;
    Ok(Json(domain.into()))
}

#[utoipa::path(delete, operation_id = "institutions_remove_domain", path = "/api/v1/teams/{id}/domains/{domain}",
    tag = "teams", security(("bearer" = [])), params(("id" = Uuid, Path), ("domain" = Uuid, Path)),
    responses((status = 204), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn remove_domain(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, domain_id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    principal.require_write()?;
    let me = principal.user_id();
    require_admin(&ctx, id, me).await?;
    let domain = ctx.db.institutions().domain(id, domain_id).await?;
    ctx.db.institutions().delete_domain(id, domain_id).await?;
    record(&ctx, id, me, "domain_removed", Some(&domain.domain)).await;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------
// Requests to join

#[utoipa::path(get, operation_id = "institutions_list_requests", path = "/api/v1/teams/{id}/join-requests",
    tag = "teams", security(("bearer" = [])), params(("id" = Uuid, Path)),
    responses((status = 200, body = Vec<JoinRequestView>), (status = 403, body = texink_contracts::ErrorBody)))]
pub async fn list_requests(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<JoinRequestView>>, ApiError> {
    require_admin(&ctx, id, principal.user_id()).await?;
    Ok(Json(
        ctx.db
            .institutions()
            .join_requests(id)
            .await?
            .into_iter()
            .map(|r| JoinRequestView {
                user_id: r.user_id,
                name: r.name,
                email: r.email,
                created_at: r.created_at,
            })
            .collect(),
    ))
}

#[utoipa::path(post, operation_id = "institutions_approve_request", path = "/api/v1/teams/{id}/join-requests/{user}",
    tag = "teams", security(("bearer" = [])), params(("id" = Uuid, Path), ("user" = Uuid, Path)),
    responses((status = 204), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn approve_request(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, user)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    principal.require_write()?;
    let me = principal.user_id();
    require_admin(&ctx, id, me).await?;
    require_team_plan(&ctx, id).await?;
    ctx.db.institutions().take_request(id, user).await?;
    add_member(&ctx, id, user).await?;
    if let Err(error) = ctx
        .db
        .teams()
        .record(id, Some(me), "request_approved", Some(user), None, None)
        .await
    {
        tracing::error!(%error, "could not record a team event");
    }
    let team = ctx.db.teams().get(id).await?;
    crate::notify::send(
        &ctx,
        crate::notify::Notice {
            to: user,
            kind: texink_db::notifications::Kind::Invitation,
            project_id: None,
            actor_id: me,
            title: format!("You joined the team “{}”", team.name),
            body: "Your request was approved.",
            url: format!("/teams/{id}"),
        },
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(delete, operation_id = "institutions_deny_request", path = "/api/v1/teams/{id}/join-requests/{user}",
    tag = "teams", security(("bearer" = [])), params(("id" = Uuid, Path), ("user" = Uuid, Path)),
    responses((status = 204), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn deny_request(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, user)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    principal.require_write()?;
    let me = principal.user_id();
    require_admin(&ctx, id, me).await?;
    ctx.db.institutions().take_request(id, user).await?;
    // Denied people are not offered the team again.
    ctx.db.institutions().dismiss(id, user).await?;
    if let Err(error) = ctx
        .db
        .teams()
        .record(id, Some(me), "request_denied", Some(user), None, None)
        .await
    {
        tracing::error!(%error, "could not record a team event");
    }
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------
// Suggestions for people on a verified domain

/// Teams that verified the caller's email domain.
#[utoipa::path(get, operation_id = "institutions_my_suggestions", path = "/api/v1/me/team-suggestions",
    tag = "teams", security(("bearer" = [])),
    responses((status = 200, body = Vec<TeamSuggestion>)))]
pub async fn my_suggestions(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<Vec<TeamSuggestion>>, ApiError> {
    if !principal.user.email_verified {
        return Ok(Json(Vec::new()));
    }
    let Some(domain) = email_domain(&principal.user.email) else {
        return Ok(Json(Vec::new()));
    };
    Ok(Json(
        ctx.db
            .institutions()
            .suggestions(principal.user_id(), &domain)
            .await?
            .into_iter()
            .map(|s| TeamSuggestion {
                team_id: s.workspace_id,
                team_name: s.team_name,
                policy: JoinPolicy::parse(&s.policy),
                requested: s.requested,
            })
            .collect(),
    ))
}

async fn my_suggestion(
    ctx: &ApiContext,
    principal: &texink_auth::Principal,
    team: Uuid,
) -> Result<texink_db::institutions::Suggestion, ApiError> {
    let domain = principal
        .user
        .email_verified
        .then(|| email_domain(&principal.user.email))
        .flatten()
        .ok_or_else(|| ApiError::not_found("team"))?;
    ctx.db
        .institutions()
        .suggestions(principal.user_id(), &domain)
        .await?
        .into_iter()
        .find(|s| s.workspace_id == team)
        .ok_or_else(|| ApiError::not_found("team"))
}

/// Joins (policy `invite`) or asks to join (policy `request`).
#[utoipa::path(post, operation_id = "institutions_join_suggestion", path = "/api/v1/me/team-suggestions/{team}/join",
    tag = "teams", security(("bearer" = [])), params(("team" = Uuid, Path)),
    responses((status = 200, body = SuggestionOutcome), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn join_suggestion(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(team): Path<Uuid>,
) -> Result<Json<SuggestionOutcome>, ApiError> {
    principal.require_write()?;
    let me = principal.user_id();
    let suggestion = my_suggestion(&ctx, &principal, team).await?;
    if suggestion.policy == "invite" {
        require_team_plan(&ctx, team).await?;
        add_member(&ctx, team, me).await?;
        if let Err(error) = ctx
            .db
            .teams()
            .record(
                team,
                Some(me),
                "member_joined_by_domain",
                Some(me),
                None,
                None,
            )
            .await
        {
            tracing::error!(%error, "could not record a team event");
        }
        return Ok(Json(SuggestionOutcome { joined: true }));
    }
    if !suggestion.requested {
        ctx.db.institutions().request_to_join(team, me).await?;
        let team_row = ctx.db.teams().get(team).await?;
        for admin in ctx.db.teams().members(team).await? {
            if admin.role == TeamRole::Admin {
                crate::notify::send(
                    &ctx,
                    crate::notify::Notice {
                        to: admin.user_id,
                        kind: texink_db::notifications::Kind::Invitation,
                        project_id: None,
                        actor_id: me,
                        title: format!(
                            "{} asks to join “{}”",
                            principal.user.display_name, team_row.name
                        ),
                        body: "Approve or decline on the team page.",
                        url: format!("/teams/{team}"),
                    },
                )
                .await;
            }
        }
    }
    Ok(Json(SuggestionOutcome { joined: false }))
}

#[utoipa::path(delete, operation_id = "institutions_dismiss_suggestion", path = "/api/v1/me/team-suggestions/{team}",
    tag = "teams", security(("bearer" = [])), params(("team" = Uuid, Path)),
    responses((status = 204), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn dismiss_suggestion(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(team): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    principal.require_write()?;
    my_suggestion(&ctx, &principal, team).await?;
    ctx.db
        .institutions()
        .dismiss(team, principal.user_id())
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------
// Company sign-in

#[utoipa::path(get, operation_id = "institutions_get_sso", path = "/api/v1/teams/{id}/sso",
    tag = "teams", security(("bearer" = [])), params(("id" = Uuid, Path)),
    responses((status = 200, body = SsoInfo), (status = 403, body = texink_contracts::ErrorBody)))]
pub async fn get_sso(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<SsoInfo>, ApiError> {
    require_admin(&ctx, id, principal.user_id()).await?;
    let team = ctx.db.teams().get(id).await?;
    let available = ctx.zitadel.is_some() && team.zitadel_org_id.is_some();
    let idp = ctx.db.institutions().identity_provider(id).await?;
    let redirect_uri =
        available.then(|| format!("{}/idps/callback", ctx.client.issuer.trim_end_matches('/')));
    Ok(Json(match idp {
        Some(i) => SsoInfo {
            available,
            kind: Some(i.kind),
            name: Some(i.name),
            issuer: i.issuer,
            client_id: i.client_id,
            metadata_url: i.metadata_url,
            connected_at: Some(i.created_at),
            redirect_uri,
        },
        None => SsoInfo {
            available,
            kind: None,
            name: None,
            issuer: None,
            client_id: None,
            metadata_url: None,
            connected_at: None,
            redirect_uri,
        },
    }))
}

fn https_url(value: Option<&str>, what: &str) -> Result<String, ApiError> {
    let value = value.map(str::trim).unwrap_or_default();
    let host = value
        .strip_prefix("https://")
        .and_then(|rest| rest.split(['/', '?', '#']).next())
        .unwrap_or_default();
    let ok = !host.is_empty()
        && !value.chars().any(char::is_whitespace)
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':'));
    if !ok {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            format!("{what} must be an https:// address"),
        ));
    }
    Ok(value.to_owned())
}

/// Connects (or replaces) the team's identity provider. Admins with the
/// Team plan. The client secret goes to Zitadel and is not kept here.
#[utoipa::path(put, operation_id = "institutions_set_sso", path = "/api/v1/teams/{id}/sso",
    tag = "teams", security(("bearer" = [])), params(("id" = Uuid, Path)), request_body = SsoBody,
    responses((status = 200, body = SsoInfo), (status = 400, body = texink_contracts::ErrorBody),
        (status = 503, body = texink_contracts::ErrorBody)))]
pub async fn set_sso(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<SsoBody>,
) -> Result<Json<SsoInfo>, ApiError> {
    principal.require_write()?;
    let me = principal.user_id();
    require_admin(&ctx, id, me).await?;
    require_team_plan(&ctx, id).await?;
    let z = zitadel(&ctx)?;
    let team = ctx.db.teams().get(id).await?;
    let org = team.zitadel_org_id.clone().ok_or_else(|| {
        ApiError::new(
            ErrorCode::Unavailable,
            "this team has no sign-in organization; create a new team to use company sign-in",
        )
    })?;
    let name = body.name.trim();
    if name.is_empty() || name.chars().count() > 80 {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            "the button name has 1 to 80 characters",
        ));
    }
    let (kind, issuer, client_id, metadata_url, idp_id) = match body.kind.as_str() {
        "oidc" => {
            let issuer = https_url(body.issuer.as_deref(), "the issuer")?;
            let client_id = body
                .client_id
                .as_deref()
                .map(str::trim)
                .filter(|c| !c.is_empty())
                .ok_or_else(|| ApiError::new(ErrorCode::BadRequest, "enter the client id"))?
                .to_owned();
            let secret = body
                .client_secret
                .as_deref()
                .filter(|c| !c.is_empty())
                .ok_or_else(|| ApiError::new(ErrorCode::BadRequest, "enter the client secret"))?;
            let id_ = z
                .add_identity_provider(
                    &org,
                    &IdentityProvider::Oidc {
                        name,
                        issuer: &issuer,
                        client_id: &client_id,
                        client_secret: secret,
                    },
                )
                .await
                .map_err(zitadel_failed)?;
            ("oidc", Some(issuer), Some(client_id), None, id_)
        }
        "saml" => {
            let metadata = https_url(body.metadata_url.as_deref(), "the metadata address")?;
            let id_ = z
                .add_identity_provider(
                    &org,
                    &IdentityProvider::Saml {
                        name,
                        metadata_url: &metadata,
                    },
                )
                .await
                .map_err(zitadel_failed)?;
            ("saml", None, None, Some(metadata), id_)
        }
        _ => {
            return Err(ApiError::new(
                ErrorCode::BadRequest,
                "kind must be oidc or saml",
            ));
        }
    };
    // Replacing: remove the previous provider once the new one works.
    if let Some(old) = ctx.db.institutions().identity_provider(id).await?
        && let Err(error) = z.delete_identity_provider(&org, &old.zitadel_idp_id).await
    {
        tracing::warn!(%error, "previous identity provider not removed");
    }
    ctx.db
        .institutions()
        .save_identity_provider(NewIdentityProvider {
            workspace_id: id,
            kind,
            name,
            issuer: issuer.as_deref(),
            client_id: client_id.as_deref(),
            metadata_url: metadata_url.as_deref(),
            zitadel_idp_id: &idp_id,
            created_by: me,
        })
        .await?;
    record(&ctx, id, me, "sso_connected", Some(name)).await;
    get_sso(State(ctx), CurrentUser(principal), Path(id)).await
}

#[utoipa::path(delete, operation_id = "institutions_remove_sso", path = "/api/v1/teams/{id}/sso",
    tag = "teams", security(("bearer" = [])), params(("id" = Uuid, Path)),
    responses((status = 204), (status = 403, body = texink_contracts::ErrorBody)))]
pub async fn remove_sso(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    principal.require_write()?;
    let me = principal.user_id();
    require_admin(&ctx, id, me).await?;
    let Some(idp) = ctx.db.institutions().identity_provider(id).await? else {
        return Ok(StatusCode::NO_CONTENT);
    };
    let team = ctx.db.teams().get(id).await?;
    if let (Ok(z), Some(org)) = (zitadel(&ctx), team.zitadel_org_id.as_deref()) {
        z.delete_identity_provider(org, &idp.zitadel_idp_id)
            .await
            .map_err(zitadel_failed)?;
    }
    ctx.db.institutions().delete_identity_provider(id).await?;
    record(&ctx, id, me, "sso_removed", Some(&idp.name)).await;
    Ok(StatusCode::NO_CONTENT)
}

/// For the sign-in page: whether an email's domain signs in through its
/// organization's own identity provider, and how to ask Zitadel for it.
#[utoipa::path(get, operation_id = "institutions_discover", path = "/api/v1/sso/discover",
    tag = "teams", params(DiscoverQuery),
    responses((status = 200, body = SsoDiscovery), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn discover(
    State(ctx): State<ApiContext>,
    Query(query): Query<DiscoverQuery>,
) -> Result<Json<SsoDiscovery>, ApiError> {
    let domain = email_domain(&query.email).ok_or_else(|| ApiError::not_found("organization"))?;
    ctx.limits
        .check(Bucket::Anonymous, &format!("sso:{domain}"))?;
    let (org, name) = ctx
        .db
        .institutions()
        .sign_in_org(&domain)
        .await?
        .ok_or_else(|| ApiError::not_found("organization"))?;
    Ok(Json(SsoDiscovery {
        name,
        scopes: vec![format!("urn:zitadel:iam:org:id:{org}")],
    }))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn domains_are_normalised_and_checked() {
        assert_eq!(
            normalize_domain(" https://Univ-Lyon.FR/ ").unwrap(),
            "univ-lyon.fr"
        );
        assert_eq!(
            normalize_domain("@lab.example.org").unwrap(),
            "lab.example.org"
        );
        assert!(normalize_domain("localhost").is_err());
        assert!(normalize_domain("bad_domain.org").is_err());
        assert!(normalize_domain("-x.org").is_err());
        assert!(normalize_domain("gmail.com").is_err());
    }
}
