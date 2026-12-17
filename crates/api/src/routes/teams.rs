//! Teams: create a team, invite members, roles, leave, team-wide project
//! access, team templates, usage by member, the admin console with its
//! audit export, and the team's per-seat plan.
//!
//! Every route checks the caller's membership in the team first; a team the
//! caller is not in answers 404, so its existence does not leak.

use axum::extract::{Path, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use texink_auth::Principal;
use texink_contracts::{ApiError, ErrorCode, ProjectRole};
use texink_db::projects::DbRole;
use texink_db::teams::{TeamInvitation, TeamRole};
use texink_entitlements::Feature;
use time::{Duration, OffsetDateTime};
use utoipa::ToSchema;
use uuid::Uuid;

use super::billing::{BillingInfo, RedirectUrl};
use super::projects::member_project;
use super::sharing::{email_hint, hash_token, random_token, token_shape};
use crate::mail::Mailer;
use crate::{ApiContext, Bucket, CurrentUser};

/// How long an emailed team invitation stays valid.
const INVITATION_DAYS: i64 = 30;
/// Teams one person may create.
const MAX_TEAMS_CREATED: usize = 20;
/// Audit rows in one export.
const AUDIT_LIMIT: i64 = 10_000;
/// What members may do with a new team project until someone changes it.
pub const DEFAULT_TEAM_ACCESS: DbRole = DbRole::Editor;

pub fn router() -> Router<ApiContext> {
    Router::new()
        .route("/teams", get(list_teams).post(create_team))
        .route("/teams/{id}", get(get_team).patch(update_team))
        .route("/teams/{id}/invitations", post(invite))
        .route(
            "/teams/{id}/invitations/{invitation}",
            delete(cancel_invitation),
        )
        .route(
            "/teams/{id}/members/{user}",
            patch(change_role).delete(remove_member),
        )
        .route("/teams/{id}/usage", get(get_usage))
        .route("/teams/{id}/projects", get(list_team_projects))
        .route("/teams/{id}/templates", get(list_templates))
        .route("/teams/{id}/audit", get(list_audit))
        .route("/teams/{id}/audit.csv", get(export_audit))
        .route("/teams/{id}/billing/checkout", post(team_checkout))
        .route("/teams/{id}/billing/portal", post(team_portal))
        .route("/team-invitations/{token}", get(preview_invitation))
        .route("/team-invitations/{token}/accept", post(accept_invitation))
        .route("/me/team-invitations", get(my_invitations))
        .route(
            "/me/team-invitations/{invitation}",
            delete(decline_my_invitation),
        )
        .route(
            "/me/team-invitations/{invitation}/accept",
            post(accept_my_invitation),
        )
        .route(
            "/projects/{id}/team",
            get(get_project_team).put(set_project_team),
        )
}

// ---------------------------------------------------------------------------
// Shapes

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum TeamRoleName {
    Admin,
    Member,
}

impl From<TeamRole> for TeamRoleName {
    fn from(r: TeamRole) -> Self {
        match r {
            TeamRole::Admin => Self::Admin,
            TeamRole::Member => Self::Member,
        }
    }
}

impl From<TeamRoleName> for TeamRole {
    fn from(r: TeamRoleName) -> Self {
        match r {
            TeamRoleName::Admin => Self::Admin,
            TeamRoleName::Member => Self::Member,
        }
    }
}

/// One row of the team's audit trail.
#[derive(Debug, Serialize, ToSchema)]
pub struct TeamActivity {
    #[serde(with = "time::serde::rfc3339")]
    pub created_at: OffsetDateTime,
    /// The project, for sharing changes.
    pub project: Option<String>,
    /// Who did it; empty for changes made by billing or the system.
    pub actor: Option<String>,
    /// `member_invited`, `role_changed`, `subscription_changed`, `shared`, …
    pub action: String,
    pub subject: Option<String>,
    pub role: Option<String>,
    pub detail: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TeamSummary {
    pub id: Uuid,
    pub name: String,
    /// The caller's role.
    pub role: TeamRoleName,
    pub members: i64,
    pub plan_name: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TeamMemberView {
    pub user_id: Uuid,
    pub name: String,
    /// Only for team admins.
    pub email: Option<String>,
    pub role: TeamRoleName,
    #[serde(with = "time::serde::rfc3339")]
    pub joined_at: OffsetDateTime,
    /// Last time they used TexInk. Only for team admins.
    #[serde(with = "time::serde::rfc3339::option")]
    pub last_seen_at: Option<OffsetDateTime>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TeamInvitationView {
    pub id: Uuid,
    pub email: String,
    pub role: TeamRoleName,
    pub invited_by: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    pub sent_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    pub expires_at: OffsetDateTime,
}

impl From<TeamInvitation> for TeamInvitationView {
    fn from(i: TeamInvitation) -> Self {
        Self {
            id: i.id,
            email: i.email,
            role: i.role.into(),
            invited_by: i.invited_by,
            sent_at: i.sent_at,
            expires_at: i.expires_at,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TeamDetail {
    pub id: Uuid,
    pub name: String,
    pub role: TeamRoleName,
    /// AI is on for the whole team.
    pub ai_enabled: bool,
    pub plan: String,
    pub plan_name: String,
    /// Seats paid for (1 without a team plan).
    pub seats: i32,
    /// The team plan is active: invitations, templates and the console.
    pub team_features: bool,
    pub members: Vec<TeamMemberView>,
    /// Pending invitations, for admins.
    pub invitations: Vec<TeamInvitationView>,
    /// The team's subscription, for admins.
    pub billing: Option<BillingInfo>,
    /// Price of one seat, in cents.
    pub seat_price_monthly_cents: i32,
    pub seat_price_annual_monthly_cents: i32,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateTeam {
    pub name: String,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateTeam {
    pub name: Option<String>,
    pub ai_enabled: Option<bool>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TeamInviteBody {
    pub email: String,
    pub role: TeamRoleName,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TeamRoleBody {
    pub role: TeamRoleName,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TeamInvitationPreview {
    pub team_name: String,
    pub role: TeamRoleName,
    pub invited_by: Option<String>,
    /// The invited address with most of it hidden.
    pub email_hint: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ReceivedTeamInvitation {
    pub id: Uuid,
    pub team_id: Uuid,
    pub team_name: String,
    pub role: TeamRoleName,
    pub invited_by: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct JoinedTeam {
    pub team_id: Uuid,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct MemberUsageView {
    pub user_id: Uuid,
    pub name: String,
    pub projects: i64,
    pub storage_bytes: i64,
    /// AI credits drawn from the team pool this month.
    pub ai_credits: f64,
    /// Compiles this month.
    pub compiles: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TeamUsage {
    #[serde(with = "time::serde::rfc3339")]
    pub since: OffsetDateTime,
    pub storage_bytes: i64,
    pub storage_limit_bytes: i64,
    pub ai_credits: f64,
    pub ai_credits_monthly: i64,
    pub members: Vec<MemberUsageView>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TeamProjectView {
    pub id: Uuid,
    pub name: String,
    pub owner_name: String,
    /// What every member may do by default; absent when only the people it
    /// is shared with may open it.
    pub team_access: Option<ProjectRole>,
    pub template: bool,
    /// `active`, `archived` or `trashed`, as the owner filed it.
    pub state: String,
    #[serde(with = "time::serde::rfc3339")]
    pub last_activity_at: OffsetDateTime,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TeamProjects {
    pub active: i64,
    pub archived: i64,
    pub trashed: i64,
    pub projects: Vec<TeamProjectView>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TeamTemplate {
    pub id: Uuid,
    pub name: String,
    pub owner_name: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ProjectTeam {
    /// The project belongs to a team.
    pub team: bool,
    pub team_id: Option<Uuid>,
    pub team_name: Option<String>,
    pub access: Option<ProjectRole>,
    pub template: bool,
    /// The caller may change these settings (project owner or team admin).
    pub can_manage: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectTeamBody {
    /// `null` keeps the project to the people it is shared with.
    pub access: Option<ProjectRole>,
    pub template: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TeamCheckoutBody {
    /// `monthly` or `annual`.
    pub period: String,
}

// ---------------------------------------------------------------------------
// Helpers

/// The caller's role in the team, or 404.
async fn membership(ctx: &ApiContext, id: Uuid, me: Uuid) -> Result<TeamRole, ApiError> {
    ctx.db
        .teams()
        .role_of(id, me)
        .await?
        .ok_or_else(|| ApiError::not_found("team"))
}

async fn require_admin(ctx: &ApiContext, id: Uuid, me: Uuid) -> Result<(), ApiError> {
    match membership(ctx, id, me).await? {
        TeamRole::Admin => Ok(()),
        TeamRole::Member => Err(ApiError::new(
            ErrorCode::Forbidden,
            "only team admins can do this",
        )),
    }
}

fn team_name(name: &str) -> Result<&str, ApiError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 80 {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            "a team name has 1 to 80 characters",
        ));
    }
    Ok(name)
}

async fn record(
    ctx: &ApiContext,
    id: Uuid,
    actor: Uuid,
    action: &str,
    subject_user: Option<Uuid>,
    subject_email: Option<&str>,
    detail: Option<&str>,
) {
    if let Err(error) = ctx
        .db
        .teams()
        .record(id, Some(actor), action, subject_user, subject_email, detail)
        .await
    {
        tracing::error!(%error, "could not record a team event");
    }
}

/// Keeps a team subscription's seats equal to its members, right away
/// rather than at the next `billing.seats` run. Never fails.
async fn sync_seats(ctx: &ApiContext) {
    if let Err(error) = crate::billing::sync_seats(ctx).await {
        tracing::warn!(%error, "seat sync failed");
    }
}

fn role_name(role: Option<DbRole>) -> Option<ProjectRole> {
    role.map(ProjectRole::from)
}

/// Called when a project lands in a workspace (created, copied or moved):
/// a team project gets the default team access, and the team rows follow.
pub(crate) async fn project_placed(ctx: &ApiContext, project_id: Uuid, workspace_id: Uuid) {
    let result = async {
        let in_team = ctx.db.teams().get(workspace_id).await.is_ok();
        let (_, access, template) = ctx.db.teams().project_settings(project_id).await?;
        if in_team && access.is_none() {
            ctx.db
                .teams()
                .set_team_access(project_id, Some(DEFAULT_TEAM_ACCESS))
                .await
        } else if !in_team && (access.is_some() || template) {
            ctx.db.teams().set_template(project_id, false).await?;
            ctx.db.teams().set_team_access(project_id, None).await
        } else {
            ctx.db.teams().sync_access(Some(project_id), None).await
        }
    }
    .await;
    if let Err(error) = result {
        tracing::error!(%error, %project_id, "could not apply team access");
    }
}

async fn summary(ctx: &ApiContext, id: Uuid, role: TeamRole) -> Result<TeamSummary, ApiError> {
    let team = ctx.db.teams().get(id).await?;
    let entitlements = texink_entitlements::resolve_for_workspace(&ctx.db, id).await?;
    Ok(TeamSummary {
        id,
        name: team.name,
        role: role.into(),
        members: ctx.db.teams().member_count(id).await?,
        plan_name: entitlements.plan_name,
    })
}

// ---------------------------------------------------------------------------
// Teams

/// The teams the caller belongs to.
#[utoipa::path(get, operation_id = "teams_list_teams", path = "/api/v1/teams", tag = "teams", security(("bearer" = [])),
    responses((status = 200, body = Vec<TeamSummary>)))]
pub async fn list_teams(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<Vec<TeamSummary>>, ApiError> {
    let me = principal.user_id();
    let mut list = Vec::new();
    for w in ctx.db.workspaces().for_user(me).await? {
        if w.personal {
            continue;
        }
        let role = if w.admin {
            TeamRole::Admin
        } else {
            TeamRole::Member
        };
        list.push(summary(&ctx, w.id, role).await?);
    }
    Ok(Json(list))
}

/// Creates a team with the caller as its admin. With Zitadel management set
/// up, the team gets its own organization.
#[utoipa::path(post, operation_id = "teams_create_team", path = "/api/v1/teams", tag = "teams", security(("bearer" = [])),
    request_body = CreateTeam,
    responses((status = 201, body = TeamSummary), (status = 400, body = texink_contracts::ErrorBody),
        (status = 503, body = texink_contracts::ErrorBody)))]
pub async fn create_team(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Json(body): Json<CreateTeam>,
) -> Result<(StatusCode, Json<TeamSummary>), ApiError> {
    principal.require_write()?;
    let me = principal.user_id();
    ctx.limits
        .check(Bucket::TokenAdmin, &format!("teams:{me}"))?;
    let name = team_name(&body.name)?;
    let admin_of = ctx
        .db
        .workspaces()
        .for_user(me)
        .await?
        .iter()
        .filter(|w| !w.personal && w.admin)
        .count();
    if admin_of >= MAX_TEAMS_CREATED {
        return Err(ApiError::new(
            ErrorCode::Conflict,
            "you already run many teams; ask support for more",
        ));
    }
    let org = match ctx.zitadel.as_ref() {
        Some(z) => Some(
            z.create_organization(name, &principal.user.subject)
                .await
                .map_err(|error| {
                    tracing::warn!(%error, "Zitadel organization not created");
                    ApiError::new(
                        ErrorCode::Unavailable,
                        "the sign-in service could not create the team; try again in a moment",
                    )
                })?,
        ),
        None => None,
    };
    let id = ctx.db.teams().create(name, me).await?;
    if let Some(org) = org {
        ctx.db.teams().set_org(id, &org).await?;
    }
    record(&ctx, id, me, "team_created", None, None, Some(name)).await;
    Ok((
        StatusCode::CREATED,
        Json(summary(&ctx, id, TeamRole::Admin).await?),
    ))
}

/// The team: members, and for admins the invitations and the plan.
#[utoipa::path(get, operation_id = "teams_get_team", path = "/api/v1/teams/{id}", tag = "teams", security(("bearer" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, body = TeamDetail), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn get_team(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<TeamDetail>, ApiError> {
    let me = principal.user_id();
    let role = membership(&ctx, id, me).await?;
    let admin = role == TeamRole::Admin;
    let team = ctx.db.teams().get(id).await?;
    let entitlements = texink_entitlements::resolve_for_workspace(&ctx.db, id).await?;
    let members = ctx
        .db
        .teams()
        .members(id)
        .await?
        .into_iter()
        .map(|m| TeamMemberView {
            user_id: m.user_id,
            name: m.name,
            email: admin.then_some(m.email),
            role: m.role.into(),
            joined_at: m.joined_at,
            last_seen_at: if admin { m.last_seen_at } else { None },
        })
        .collect();
    let invitations = if admin {
        ctx.db
            .teams()
            .invitations(id)
            .await?
            .into_iter()
            .map(Into::into)
            .collect()
    } else {
        Vec::new()
    };
    let billing = if admin {
        Some(super::billing::billing_info(&ctx, id).await?)
    } else {
        None
    };
    let team_plan = ctx.db.plans().get("team").await.ok();
    Ok(Json(TeamDetail {
        id,
        name: team.name,
        role: role.into(),
        ai_enabled: team.ai_enabled,
        plan: entitlements.plan.clone(),
        plan_name: entitlements.plan_name.clone(),
        seats: entitlements.seats,
        team_features: entitlements.has(Feature::TeamFeatures),
        members,
        invitations,
        billing,
        seat_price_monthly_cents: team_plan.as_ref().map_or(0, |p| p.price_monthly_cents),
        seat_price_annual_monthly_cents: team_plan.map_or(0, |p| p.price_annual_monthly_cents),
    }))
}

/// Renames the team or turns AI on or off for all of it. Admins only.
#[utoipa::path(patch, operation_id = "teams_update_team", path = "/api/v1/teams/{id}", tag = "teams", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = UpdateTeam,
    responses((status = 204), (status = 403, body = texink_contracts::ErrorBody)))]
pub async fn update_team(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<UpdateTeam>,
) -> Result<StatusCode, ApiError> {
    principal.require_write()?;
    let me = principal.user_id();
    require_admin(&ctx, id, me).await?;
    if let Some(name) = body.name.as_deref() {
        let name = team_name(name)?;
        ctx.db.teams().rename(id, name).await?;
        record(&ctx, id, me, "team_renamed", None, None, Some(name)).await;
    }
    if let Some(on) = body.ai_enabled {
        ctx.db.ai().set_workspace_enabled(id, on).await?;
        let action = if on { "ai_enabled" } else { "ai_disabled" };
        record(&ctx, id, me, action, None, None, None).await;
    }
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------
// Members and invitations

/// Invites someone to the team by email. Needs the team plan; inviting
/// the same address again sends a new link.
#[utoipa::path(post, operation_id = "teams_invite", path = "/api/v1/teams/{id}/invitations", tag = "teams", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = TeamInviteBody,
    responses((status = 201, body = TeamInvitationView), (status = 403, body = texink_contracts::ErrorBody),
        (status = 409, body = texink_contracts::ErrorBody)))]
pub async fn invite(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<TeamInviteBody>,
) -> Result<(StatusCode, Json<TeamInvitationView>), ApiError> {
    principal.require_write()?;
    let me = principal.user_id();
    require_admin(&ctx, id, me).await?;
    texink_entitlements::resolve_for_workspace(&ctx.db, id)
        .await?
        .require(Feature::TeamFeatures)?;
    super::lifetime::check_team_seats(&ctx, id, true).await?;
    let email = Mailer::parse_address(&body.email)
        .map_err(|_| ApiError::new(ErrorCode::BadRequest, "enter one valid email address"))?;
    if ctx
        .db
        .teams()
        .members(id)
        .await?
        .iter()
        .any(|m| m.email.eq_ignore_ascii_case(&email))
    {
        return Err(ApiError::new(
            ErrorCode::Conflict,
            "this person is already in the team",
        ));
    }
    let team = ctx.db.teams().get(id).await?;
    let token = random_token()?;
    let expires = OffsetDateTime::now_utc() + Duration::days(INVITATION_DAYS);
    let role: TeamRole = body.role.into();
    let invitation_id = ctx
        .db
        .teams()
        .create_invitation(id, &email, role, &hash_token(&token), me, expires)
        .await?;
    record(&ctx, id, me, "member_invited", None, Some(&email), None).await;
    let inviter = &principal.user.display_name;
    let url = format!("{}/team-invite/{token}", ctx.public_url);
    let first = format!(
        "{inviter} invited you to join the team “{}” on TexInk.",
        team.name
    );
    let second =
        "You will see the team's projects and templates, and share its storage and AI credits.";
    let mail = crate::mail::simple(
        &email,
        &format!("Join “{}” on TexInk", team.name),
        &[&first, second],
        "Join the team",
        &url,
    );
    ctx.mailer.send(mail).await.map_err(|error| {
        ApiError::new(
            ErrorCode::Unavailable,
            format!("the invitation is saved but the email could not be sent ({error}); invite again to resend"),
        )
    })?;
    for user in ctx.db.users().by_email(&email).await? {
        if user.email_verified {
            crate::notify::send(
                &ctx,
                crate::notify::Notice {
                    to: user.id,
                    kind: texink_db::notifications::Kind::Invitation,
                    project_id: None,
                    actor_id: me,
                    title: format!("{inviter} invited you to the team “{}”", team.name),
                    body: "Accept from your projects page.",
                    url: "/projects".into(),
                },
            )
            .await;
        }
    }
    Ok((
        StatusCode::CREATED,
        Json(TeamInvitationView {
            id: invitation_id,
            email,
            role: body.role,
            invited_by: Some(inviter.clone()),
            sent_at: OffsetDateTime::now_utc(),
            expires_at: expires,
        }),
    ))
}

#[utoipa::path(delete, operation_id = "teams_cancel_invitation", path = "/api/v1/teams/{id}/invitations/{invitation}", tag = "teams",
    security(("bearer" = [])), params(("id" = Uuid, Path), ("invitation" = Uuid, Path)),
    responses((status = 204), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn cancel_invitation(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, invitation)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    principal.require_write()?;
    let me = principal.user_id();
    require_admin(&ctx, id, me).await?;
    ctx.db.teams().delete_invitation(id, invitation).await?;
    record(&ctx, id, me, "invitation_cancelled", None, None, None).await;
    Ok(StatusCode::NO_CONTENT)
}

/// Makes a member an admin or a member. A team always keeps an admin.
#[utoipa::path(patch, operation_id = "teams_change_role", path = "/api/v1/teams/{id}/members/{user}", tag = "teams",
    security(("bearer" = [])), params(("id" = Uuid, Path), ("user" = Uuid, Path)),
    request_body = TeamRoleBody,
    responses((status = 204), (status = 409, body = texink_contracts::ErrorBody)))]
pub async fn change_role(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, user)): Path<(Uuid, Uuid)>,
    Json(body): Json<TeamRoleBody>,
) -> Result<StatusCode, ApiError> {
    principal.require_write()?;
    let me = principal.user_id();
    require_admin(&ctx, id, me).await?;
    ctx.db.teams().set_role(id, user, body.role.into()).await?;
    let detail = match body.role {
        TeamRoleName::Admin => "admin",
        TeamRoleName::Member => "member",
    };
    record(&ctx, id, me, "role_changed", Some(user), None, Some(detail)).await;
    Ok(StatusCode::NO_CONTENT)
}

/// Removes a member (admins), or leaves the team (anyone, for themselves).
/// The team projects they own pass to the admin who removed them, or to
/// another admin when they leave.
#[utoipa::path(delete, operation_id = "teams_remove_member", path = "/api/v1/teams/{id}/members/{user}", tag = "teams",
    security(("bearer" = [])), params(("id" = Uuid, Path), ("user" = Uuid, Path)),
    responses((status = 204), (status = 409, body = texink_contracts::ErrorBody)))]
pub async fn remove_member(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, user)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    principal.require_write()?;
    let me = principal.user_id();
    let role = membership(&ctx, id, me).await?;
    let heir = if user == me {
        ctx.db
            .teams()
            .members(id)
            .await?
            .into_iter()
            .find(|m| m.role == TeamRole::Admin && m.user_id != me)
            .map(|m| m.user_id)
            .ok_or_else(|| {
                ApiError::new(
                    ErrorCode::Conflict,
                    "make someone else an admin before you leave",
                )
            })?
    } else {
        if role != TeamRole::Admin {
            return Err(ApiError::new(
                ErrorCode::Forbidden,
                "only team admins can remove members",
            ));
        }
        me
    };
    ctx.db.teams().remove_member(id, user, heir).await?;
    let action = if user == me {
        "member_left"
    } else {
        "member_removed"
    };
    record(&ctx, id, me, action, Some(user), None, None).await;
    sync_seats(&ctx).await;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(get, operation_id = "teams_preview_invitation", path = "/api/v1/team-invitations/{token}", tag = "teams",
    params(("token" = String, Path)),
    responses((status = 200, body = TeamInvitationPreview), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn preview_invitation(
    State(ctx): State<ApiContext>,
    Path(token): Path<String>,
) -> Result<Json<TeamInvitationPreview>, ApiError> {
    let token = token_shape(&token)?;
    ctx.limits.check(Bucket::Anonymous, token)?;
    let i = ctx
        .db
        .teams()
        .invitation_by_token(&hash_token(token))
        .await?;
    Ok(Json(TeamInvitationPreview {
        team_name: i.team_name,
        role: i.role.into(),
        invited_by: i.invited_by,
        email_hint: email_hint(&i.email),
    }))
}

async fn join(
    ctx: &ApiContext,
    principal: &Principal,
    invitation: TeamInvitation,
) -> Result<Json<JoinedTeam>, ApiError> {
    let me = principal.user_id();
    super::lifetime::check_team_seats(ctx, invitation.workspace_id, false).await?;
    ctx.db.teams().accept_invitation(&invitation, me).await?;
    if let Err(error) = ctx
        .db
        .teams()
        .record(
            invitation.workspace_id,
            Some(me),
            "member_joined",
            Some(me),
            Some(&invitation.email),
            None,
        )
        .await
    {
        tracing::error!(%error, "could not record a team event");
    }
    sync_seats(ctx).await;
    Ok(Json(JoinedTeam {
        team_id: invitation.workspace_id,
    }))
}

/// Joins the team with an emailed invitation, signed in with any account.
#[utoipa::path(post, operation_id = "teams_accept_invitation", path = "/api/v1/team-invitations/{token}/accept", tag = "teams",
    security(("bearer" = [])), params(("token" = String, Path)),
    responses((status = 200, body = JoinedTeam), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn accept_invitation(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(token): Path<String>,
) -> Result<Json<JoinedTeam>, ApiError> {
    principal.require_write()?;
    let token = token_shape(&token)?;
    let invitation = ctx
        .db
        .teams()
        .invitation_by_token(&hash_token(token))
        .await?;
    join(&ctx, &principal, invitation).await
}

/// Team invitations sent to the caller's verified address.
#[utoipa::path(get, operation_id = "teams_my_invitations", path = "/api/v1/me/team-invitations", tag = "teams", security(("bearer" = [])),
    responses((status = 200, body = Vec<ReceivedTeamInvitation>)))]
pub async fn my_invitations(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<Vec<ReceivedTeamInvitation>>, ApiError> {
    if !principal.user.email_verified {
        return Ok(Json(Vec::new()));
    }
    Ok(Json(
        ctx.db
            .teams()
            .invitations_for_email(&principal.user.email)
            .await?
            .into_iter()
            .map(|i| ReceivedTeamInvitation {
                id: i.id,
                team_id: i.workspace_id,
                team_name: i.team_name,
                role: i.role.into(),
                invited_by: i.invited_by,
            })
            .collect(),
    ))
}

async fn my_invitation(
    ctx: &ApiContext,
    principal: &Principal,
    id: Uuid,
) -> Result<TeamInvitation, ApiError> {
    if !principal.user.email_verified {
        return Err(ApiError::not_found("invitation"));
    }
    ctx.db
        .teams()
        .invitations_for_email(&principal.user.email)
        .await?
        .into_iter()
        .find(|i| i.id == id)
        .ok_or_else(|| ApiError::not_found("invitation"))
}

#[utoipa::path(post, operation_id = "teams_accept_my_invitation", path = "/api/v1/me/team-invitations/{invitation}/accept", tag = "teams",
    security(("bearer" = [])), params(("invitation" = Uuid, Path)),
    responses((status = 200, body = JoinedTeam), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn accept_my_invitation(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(invitation): Path<Uuid>,
) -> Result<Json<JoinedTeam>, ApiError> {
    principal.require_write()?;
    let invitation = my_invitation(&ctx, &principal, invitation).await?;
    join(&ctx, &principal, invitation).await
}

#[utoipa::path(delete, operation_id = "teams_decline_my_invitation", path = "/api/v1/me/team-invitations/{invitation}", tag = "teams",
    security(("bearer" = [])), params(("invitation" = Uuid, Path)),
    responses((status = 204), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn decline_my_invitation(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(invitation): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    principal.require_write()?;
    let invitation = my_invitation(&ctx, &principal, invitation).await?;
    ctx.db.teams().decline_invitation(invitation.id).await?;
    if let Err(error) = ctx
        .db
        .teams()
        .record(
            invitation.workspace_id,
            Some(principal.user_id()),
            "invitation_declined",
            None,
            Some(&invitation.email),
            None,
        )
        .await
    {
        tracing::error!(%error, "could not record a team event");
    }
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------
// Usage, console and templates

/// Usage of the team's shared pool this month, by member. Admins only.
#[utoipa::path(get, operation_id = "teams_get_usage", path = "/api/v1/teams/{id}/usage", tag = "teams", security(("bearer" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, body = TeamUsage), (status = 403, body = texink_contracts::ErrorBody)))]
pub async fn get_usage(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<TeamUsage>, ApiError> {
    require_admin(&ctx, id, principal.user_id()).await?;
    let now = OffsetDateTime::now_utc();
    let since = now
        .replace_day(1)
        .map_err(ApiError::internal)?
        .replace_time(time::Time::MIDNIGHT);
    let entitlements = texink_entitlements::resolve_for_workspace(&ctx.db, id).await?;
    let rows = ctx.db.teams().usage(id, since).await?;
    let credits = |milli: i64| milli as f64 / 1000.0;
    let members: Vec<MemberUsageView> = rows
        .into_iter()
        .map(|r| MemberUsageView {
            user_id: r.user_id,
            name: r.name,
            projects: r.projects,
            storage_bytes: r.storage_bytes,
            ai_credits: credits(r.ai_millicredits),
            compiles: r.compiles,
        })
        .collect();
    Ok(Json(TeamUsage {
        since,
        storage_bytes: ctx.db.files().workspace_usage(id).await?,
        storage_limit_bytes: entitlements.storage_bytes,
        ai_credits: members.iter().map(|m| m.ai_credits).sum(),
        ai_credits_monthly: entitlements.ai_credits_monthly,
        members,
    }))
}

/// Every team project with its state and team settings. Admins only.
#[utoipa::path(get, operation_id = "teams_list_team_projects", path = "/api/v1/teams/{id}/projects", tag = "teams", security(("bearer" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, body = TeamProjects), (status = 403, body = texink_contracts::ErrorBody)))]
pub async fn list_team_projects(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<TeamProjects>, ApiError> {
    require_admin(&ctx, id, principal.user_id()).await?;
    let projects: Vec<TeamProjectView> = ctx
        .db
        .teams()
        .projects(id)
        .await?
        .into_iter()
        .map(|p| TeamProjectView {
            id: p.id,
            name: p.name,
            owner_name: p.owner_name,
            team_access: role_name(p.team_access),
            template: p.team_template,
            state: if p.trashed {
                "trashed"
            } else if p.archived {
                "archived"
            } else {
                "active"
            }
            .into(),
            last_activity_at: p.last_activity_at,
        })
        .collect();
    let count = |s: &str| projects.iter().filter(|p| p.state == s).count() as i64;
    Ok(Json(TeamProjects {
        active: count("active"),
        archived: count("archived"),
        trashed: count("trashed"),
        projects,
    }))
}

/// Projects the team marked as templates, for members to start from.
#[utoipa::path(get, operation_id = "teams_list_templates", path = "/api/v1/teams/{id}/templates", tag = "teams", security(("bearer" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, body = Vec<TeamTemplate>), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn list_templates(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<TeamTemplate>>, ApiError> {
    membership(&ctx, id, principal.user_id()).await?;
    let entitlements = texink_entitlements::resolve_for_workspace(&ctx.db, id).await?;
    if !entitlements.has(Feature::TeamFeatures) {
        return Ok(Json(Vec::new()));
    }
    Ok(Json(
        ctx.db
            .teams()
            .projects(id)
            .await?
            .into_iter()
            .filter(|p| p.team_template && p.team_access.is_some() && !p.trashed)
            .map(|p| TeamTemplate {
                id: p.id,
                name: p.name,
                owner_name: p.owner_name,
            })
            .collect(),
    ))
}

fn csv_field(value: &str) -> String {
    // Cells starting with these would run as formulas in a spreadsheet.
    let value = if value.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{value}")
    } else {
        value.to_owned()
    };
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value
    }
}

/// The latest entries of the team's audit trail. Admins only.
#[utoipa::path(get, operation_id = "teams_list_audit", path = "/api/v1/teams/{id}/audit", tag = "teams", security(("bearer" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, body = Vec<TeamActivity>),
        (status = 403, body = texink_contracts::ErrorBody)))]
pub async fn list_audit(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<TeamActivity>>, ApiError> {
    require_admin(&ctx, id, principal.user_id()).await?;
    let rows = ctx.db.teams().audit(id, 50).await?;
    Ok(Json(
        rows.into_iter()
            .map(|r| TeamActivity {
                created_at: r.created_at,
                project: r.project,
                actor: r.actor,
                action: r.action,
                subject: r.subject,
                role: r.role,
                detail: r.detail,
            })
            .collect(),
    ))
}

/// The team's audit trail as CSV: sharing in every team project and team
/// membership changes. Admins only.
#[utoipa::path(get, operation_id = "teams_export_audit", path = "/api/v1/teams/{id}/audit.csv", tag = "teams", security(("bearer" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, content_type = "text/csv", body = String),
        (status = 403, body = texink_contracts::ErrorBody)))]
pub async fn export_audit(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Response, ApiError> {
    require_admin(&ctx, id, principal.user_id()).await?;
    let rows = ctx.db.teams().audit(id, AUDIT_LIMIT).await?;
    let mut out = String::from("time,project,actor,action,subject,role,detail\n");
    for r in rows {
        let time = r
            .created_at
            .format(&time::format_description::well_known::Rfc3339)
            .map_err(ApiError::internal)?;
        let cells = [
            time,
            r.project.unwrap_or_default(),
            r.actor.unwrap_or_default(),
            r.action,
            r.subject.unwrap_or_default(),
            r.role.unwrap_or_default(),
            r.detail.unwrap_or_default(),
        ];
        let line: Vec<String> = cells.iter().map(|c| csv_field(c)).collect();
        out.push_str(&line.join(","));
        out.push('\n');
    }
    Ok((
        [
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/csv; charset=utf-8"),
            ),
            (
                header::CONTENT_DISPOSITION,
                HeaderValue::from_static("attachment; filename=\"team-audit.csv\""),
            ),
        ],
        out,
    )
        .into_response())
}

// ---------------------------------------------------------------------------
// A project's team settings

/// The project's team, its team access and whether it is a team template.
#[utoipa::path(get, operation_id = "teams_get_project_team", path = "/api/v1/projects/{id}/team", tag = "teams", security(("bearer" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, body = ProjectTeam), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn get_project_team(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<ProjectTeam>, ApiError> {
    let me = principal.user_id();
    let project = member_project(&ctx, id, me).await?;
    let (team, access, template) = ctx.db.teams().project_settings(id).await?;
    if !team {
        return Ok(Json(ProjectTeam {
            team: false,
            team_id: None,
            team_name: None,
            access: None,
            template: false,
            can_manage: false,
        }));
    }
    let team_row = ctx.db.teams().get(project.workspace_id).await?;
    let admin = ctx.db.teams().role_of(project.workspace_id, me).await? == Some(TeamRole::Admin);
    Ok(Json(ProjectTeam {
        team: true,
        team_id: Some(team_row.id),
        team_name: Some(team_row.name),
        access: role_name(access),
        template,
        can_manage: admin || ProjectRole::from(project.role).can_manage_project(),
    }))
}

/// Sets what every team member may do with the project, and whether
/// members can start new projects from it. Project owner or team admin.
#[utoipa::path(put, operation_id = "teams_set_project_team", path = "/api/v1/projects/{id}/team", tag = "teams", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = ProjectTeamBody,
    responses((status = 200, body = ProjectTeam), (status = 403, body = texink_contracts::ErrorBody)))]
pub async fn set_project_team(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<ProjectTeamBody>,
) -> Result<Json<ProjectTeam>, ApiError> {
    principal.require_write()?;
    let me = principal.user_id();
    let project = member_project(&ctx, id, me).await?;
    let (team, _, _) = ctx.db.teams().project_settings(id).await?;
    if !team {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            "this project is not in a team",
        ));
    }
    let admin = ctx.db.teams().role_of(project.workspace_id, me).await? == Some(TeamRole::Admin);
    if !admin && !ProjectRole::from(project.role).can_manage_project() {
        return Err(ApiError::new(
            ErrorCode::Forbidden,
            "only the project owner or a team admin can change this",
        ));
    }
    if body.access == Some(ProjectRole::Owner) {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            "team access cannot be ownership",
        ));
    }
    let mut access = body.access.map(DbRole::from);
    if body.template {
        texink_entitlements::resolve_for_workspace(&ctx.db, project.workspace_id)
            .await?
            .require(Feature::TeamFeatures)?;
        // Members must be able to read a template to start from it.
        access = access.or(Some(DbRole::Viewer));
    }
    ctx.db.teams().set_team_access(id, access).await?;
    ctx.db.teams().set_template(id, body.template).await?;
    let detail = format!(
        "{}{}",
        access.map_or("private", |r| match r {
            DbRole::Viewer => "viewer",
            DbRole::Reviewer => "reviewer",
            DbRole::Editor => "editor",
            DbRole::Owner => "owner",
        }),
        if body.template { ", template" } else { "" }
    );
    if let Err(error) = ctx
        .db
        .sharing()
        .record(texink_db::sharing::NewEvent {
            project_id: id,
            actor_id: Some(me),
            action: "team_access_changed",
            detail: Some(&detail),
            ..Default::default()
        })
        .await
    {
        tracing::error!(%error, "could not record a sharing event");
    }
    get_project_team(State(ctx), CurrentUser(principal), Path(id)).await
}

// ---------------------------------------------------------------------------
// The team plan

/// Starts Stripe Checkout for the Team plan, one seat per member. Admins
/// only.
#[utoipa::path(post, operation_id = "teams_team_checkout", path = "/api/v1/teams/{id}/billing/checkout", tag = "teams",
    security(("bearer" = [])), params(("id" = Uuid, Path)), request_body = TeamCheckoutBody,
    responses((status = 200, body = RedirectUrl), (status = 409, body = texink_contracts::ErrorBody),
        (status = 503, body = texink_contracts::ErrorBody)))]
pub async fn team_checkout(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<TeamCheckoutBody>,
) -> Result<Json<RedirectUrl>, ApiError> {
    require_admin(&ctx, id, principal.user_id()).await?;
    let plan = ctx
        .db
        .plans()
        .get("team")
        .await
        .map_err(|_| ApiError::new(ErrorCode::Unavailable, "no team plan is configured"))?;
    let seats = i32::try_from(ctx.db.teams().member_count(id).await?).unwrap_or(i32::MAX);
    let url = super::billing::checkout(
        &ctx,
        &principal,
        id,
        &plan,
        &body.period,
        seats.max(1),
        &format!("/teams/{id}"),
    )
    .await?;
    Ok(Json(RedirectUrl { url }))
}

/// The Customer Portal for the team's plan. Admins only.
#[utoipa::path(post, operation_id = "teams_team_portal", path = "/api/v1/teams/{id}/billing/portal", tag = "teams",
    security(("bearer" = [])), params(("id" = Uuid, Path)),
    responses((status = 200, body = RedirectUrl), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn team_portal(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<RedirectUrl>, ApiError> {
    require_admin(&ctx, id, principal.user_id()).await?;
    let url = super::billing::portal(&ctx, &principal, id, &format!("/teams/{id}")).await?;
    Ok(Json(RedirectUrl { url }))
}

#[cfg(test)]
mod tests {
    use super::csv_field;

    #[test]
    fn csv_cells_are_quoted_and_defused() {
        assert_eq!(csv_field("plain"), "plain");
        assert_eq!(csv_field("a,b"), "\"a,b\"");
        assert_eq!(csv_field("say \"hi\""), "\"say \"\"hi\"\"\"");
        assert_eq!(csv_field("=SUM(A1)"), "'=SUM(A1)");
    }
}
