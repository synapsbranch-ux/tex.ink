//! Sharing a project: members and their roles, email invitations, share
//! links (read, edit) and the public view link, with the sharing audit
//! trail. Only the owner manages sharing; every member sees who else is in
//! the project, but only the owner sees email addresses.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, patch, post, put};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use texink_contracts::{ApiError, ErrorCode, ProjectRole};
use texink_db::projects::{DbRole, MemberProject};
use texink_db::sharing::NewEvent;
use time::{Duration, OffsetDateTime};
use utoipa::ToSchema;
use uuid::Uuid;

use super::files::{EntryContent, FileEntry};
use super::projects::member_project;
use crate::mail::{self, Mailer};
use crate::{ApiContext, Bucket, CurrentUser};

/// How long an emailed invitation stays valid.
const INVITATION_DAYS: i64 = 30;
/// Audit rows returned at once.
const EVENTS_LIMIT: i64 = 200;

pub fn router() -> Router<ApiContext> {
    Router::new()
        .route("/projects/{id}/sharing", get(get_sharing))
        .route("/projects/{id}/sharing/events", get(list_sharing_events))
        .route("/projects/{id}/invitations", post(invite))
        .route(
            "/projects/{id}/invitations/{invitation}",
            delete(cancel_invitation),
        )
        .route(
            "/projects/{id}/invitations/{invitation}/resend",
            post(resend_invitation),
        )
        .route(
            "/projects/{id}/members/{user}",
            patch(change_role).delete(remove_member),
        )
        .route(
            "/projects/{id}/links/{kind}",
            put(enable_link).delete(disable_link),
        )
        .route("/invitations/{token}", get(preview_invitation))
        .route("/invitations/{token}/accept", post(accept_invitation))
        .route("/me/invitations", get(my_invitations))
        .route("/me/invitations/{invitation}", delete(decline_invitation))
        .route(
            "/me/invitations/{invitation}/accept",
            post(accept_my_invitation),
        )
        .route("/links/{token}", get(preview_link))
        .route("/links/{token}/join", post(join_link))
        .route("/public/{token}", get(public_project))
        .route("/public/{token}/files/{entry}", get(public_file))
}

// ---------------------------------------------------------------------------
// Types

#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LinkKind {
    /// Joins the project as a viewer.
    Read,
    /// Joins the project as an editor.
    Edit,
    /// A read-only page for anyone with the link, without an account.
    Public,
}

impl LinkKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Edit => "edit",
            Self::Public => "public",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        match s {
            "read" => Some(Self::Read),
            "edit" => Some(Self::Edit),
            "public" => Some(Self::Public),
            _ => None,
        }
    }

    fn role(self) -> Option<DbRole> {
        match self {
            Self::Read => Some(DbRole::Viewer),
            Self::Edit => Some(DbRole::Editor),
            Self::Public => None,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Member {
    pub user_id: Uuid,
    pub name: String,
    /// Only the owner sees addresses.
    pub email: Option<String>,
    pub role: ProjectRole,
    /// This member is the caller.
    pub you: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PendingInvitation {
    pub id: Uuid,
    pub email: String,
    pub role: ProjectRole,
    pub invited_by: Option<String>,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub sent_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub expires_at: OffsetDateTime,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ShareLink {
    pub kind: LinkKind,
    pub url: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct CollaboratorUsage {
    /// Members other than the owner, plus pending invitations.
    pub used: i64,
    /// The plan's limit; `null` is unlimited.
    pub limit: Option<i32>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SharingInfo {
    pub members: Vec<Member>,
    /// Empty unless the caller owns the project.
    pub invitations: Vec<PendingInvitation>,
    /// The links that are on. Empty unless the caller owns the project.
    pub links: Vec<ShareLink>,
    pub collaborators: CollaboratorUsage,
    /// The caller may manage sharing.
    pub can_manage: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct InviteBody {
    pub email: String,
    /// viewer, reviewer or editor.
    pub role: ProjectRole,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct RoleBody {
    /// viewer, reviewer or editor. Ownership moves only by transfer.
    pub role: ProjectRole,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct InvitationPreview {
    pub project_name: String,
    pub role: ProjectRole,
    pub invited_by: Option<String>,
    /// The invited address, partly hidden.
    pub email_hint: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ReceivedInvitation {
    pub id: Uuid,
    pub project_id: Uuid,
    pub project_name: String,
    pub role: ProjectRole,
    pub invited_by: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct LinkPreview {
    pub project_name: String,
    pub owner_name: String,
    /// The role the link gives.
    pub role: ProjectRole,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Joined {
    pub project_id: Uuid,
    /// The caller's role now (an existing member keeps a higher role).
    pub role: ProjectRole,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SharingEvent {
    pub id: Uuid,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub at: OffsetDateTime,
    /// Who did it; `null` for a deleted account.
    pub actor: Option<String>,
    /// invited, invitation_resent, invitation_cancelled, invitation_accepted,
    /// invitation_declined, joined_by_link, link_enabled, link_regenerated,
    /// link_disabled, role_changed, removed, left or transferred.
    pub action: String,
    /// The person concerned, by name, or the invited address.
    pub subject: Option<String>,
    pub role: Option<ProjectRole>,
    pub detail: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PublicProject {
    pub name: String,
    pub owner_name: String,
    pub files: Vec<FileEntry>,
    pub main_document_id: Option<Uuid>,
    /// The PDF of the latest successful compile, when there is one.
    pub pdf_url: Option<String>,
}

// ---------------------------------------------------------------------------
// Helpers

fn require_owner(project: &MemberProject) -> Result<(), ApiError> {
    if ProjectRole::from(project.role).can_manage_project() {
        Ok(())
    } else {
        Err(ApiError::new(
            ErrorCode::Forbidden,
            "only the project owner manages sharing",
        ))
    }
}

/// A role an invitation, a link or a role change may give.
fn shareable(role: ProjectRole) -> Result<DbRole, ApiError> {
    if role == ProjectRole::Owner {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            "ownership moves only by a transfer",
        ));
    }
    Ok(role.into())
}

/// 32 random bytes as hex.
pub(crate) fn random_token() -> Result<String, ApiError> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(ApiError::internal)?;
    Ok(hex::encode(bytes))
}

pub(crate) fn hash_token(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).to_vec()
}

/// A token from a URL: 64 lowercase hex characters, or nothing matches.
pub(crate) fn token_shape(token: &str) -> Result<&str, ApiError> {
    if token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(token)
    } else {
        Err(ApiError::not_found("link"))
    }
}

/// `ada@example.org` → `a••@example.org`.
pub fn email_hint(email: &str) -> String {
    match email.split_once('@') {
        Some((local, domain)) => {
            let first: String = local.chars().take(1).collect();
            format!("{first}••@{domain}")
        }
        None => "••".into(),
    }
}

fn link_url(ctx: &ApiContext, kind: LinkKind, token: &str) -> String {
    let path = if kind == LinkKind::Public {
        "view"
    } else {
        "join"
    };
    format!("{}/{path}/{token}", ctx.public_url)
}

/// Refuses when the project's plan has no room for `adding` more
/// collaborators. Pending invitations count only when `with_pending`.
async fn check_collaborators(
    ctx: &ApiContext,
    project: &MemberProject,
    with_pending: bool,
) -> Result<(), ApiError> {
    let entitlements =
        texink_entitlements::resolve_for_workspace(&ctx.db, project.workspace_id).await?;
    let (members, pending) = ctx.db.sharing().collaborator_count(project.id).await?;
    let used = if with_pending {
        members + pending
    } else {
        members
    };
    entitlements.check_limit(
        "collaborators",
        used,
        1,
        entitlements.collaborators_per_project.map(i64::from),
    )
}

async fn record(ctx: &ApiContext, event: NewEvent<'_>) {
    if let Err(error) = ctx.db.sharing().record(event).await {
        tracing::error!(%error, "could not record a sharing event");
    }
}

fn mail_failed(error: mail::MailError) -> ApiError {
    ApiError::new(
        ErrorCode::Unavailable,
        format!("the invitation is saved but the email could not be sent ({error}); try Resend"),
    )
}

async fn send_invitation(
    ctx: &ApiContext,
    mailer: &Mailer,
    to: &str,
    inviter: &str,
    project_name: &str,
    role: ProjectRole,
    token: &str,
) -> Result<(), mail::MailError> {
    let url = format!("{}/invite/{token}", ctx.public_url);
    let role = role_words(role);
    let first = format!("{inviter} invited you to the TexInk project “{project_name}”.");
    let second = format!("You will be able to {role}.");
    let email = mail::simple(
        to,
        &format!("{inviter} shared “{project_name}” with you"),
        &[&first, &second],
        "Open the invitation",
        &url,
    );
    mailer.send(email).await
}

fn role_words(role: ProjectRole) -> &'static str {
    match role {
        ProjectRole::Viewer => "read and compile it",
        ProjectRole::Reviewer => "comment on it and suggest changes",
        ProjectRole::Editor | ProjectRole::Owner => "edit it",
    }
}

// ---------------------------------------------------------------------------
// Owner routes

/// Members, and for the owner the pending invitations, the links that are
/// on and the plan's collaborator limit.
#[utoipa::path(get, path = "/api/v1/projects/{id}/sharing", tag = "sharing",
    security(("bearer" = [])), params(("id" = Uuid, Path)),
    responses((status = 200, body = SharingInfo), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn get_sharing(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<SharingInfo>, ApiError> {
    let me = principal.user_id();
    let project = member_project(&ctx, id, me).await?;
    let owner = ProjectRole::from(project.role).can_manage_project();
    let members = ctx
        .db
        .sharing()
        .members(id)
        .await?
        .into_iter()
        .map(|m| Member {
            user_id: m.user_id,
            name: m.name,
            email: owner.then_some(m.email),
            role: m.role.into(),
            you: m.user_id == me,
        })
        .collect();
    let (invitations, links) = if owner {
        let invitations = ctx
            .db
            .sharing()
            .invitations(id)
            .await?
            .into_iter()
            .map(|i| PendingInvitation {
                id: i.id,
                email: i.email,
                role: i.role.into(),
                invited_by: i.invited_by,
                sent_at: i.sent_at,
                expires_at: i.expires_at,
            })
            .collect();
        let mut links: Vec<ShareLink> = ctx
            .db
            .sharing()
            .links(id)
            .await?
            .into_iter()
            .filter_map(|(kind, token)| {
                let kind = LinkKind::parse(&kind)?;
                Some(ShareLink {
                    kind,
                    url: link_url(&ctx, kind, &token),
                })
            })
            .collect();
        links.sort_by_key(|l| l.kind.as_str());
        (invitations, links)
    } else {
        (Vec::new(), Vec::new())
    };
    let entitlements =
        texink_entitlements::resolve_for_workspace(&ctx.db, project.workspace_id).await?;
    let (used, pending) = ctx.db.sharing().collaborator_count(id).await?;
    Ok(Json(SharingInfo {
        members,
        invitations,
        links,
        collaborators: CollaboratorUsage {
            used: used + pending,
            limit: entitlements.collaborators_per_project,
        },
        can_manage: owner,
    }))
}

/// The sharing audit trail, newest first. Owner only.
#[utoipa::path(get, path = "/api/v1/projects/{id}/sharing/events", tag = "sharing",
    security(("bearer" = [])), params(("id" = Uuid, Path)),
    responses((status = 200, body = Vec<SharingEvent>), (status = 403, body = texink_contracts::ErrorBody)))]
pub async fn list_sharing_events(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<Vec<SharingEvent>>, ApiError> {
    let project = member_project(&ctx, id, principal.user_id()).await?;
    require_owner(&project)?;
    let events = ctx.db.sharing().events(id, EVENTS_LIMIT).await?;
    Ok(Json(
        events
            .into_iter()
            .map(|e| SharingEvent {
                id: e.id,
                at: e.created_at,
                actor: e.actor_name,
                action: e.action,
                subject: e.subject_name.or(e.subject_email),
                role: e.role.map(Into::into),
                detail: e.detail,
            })
            .collect(),
    ))
}

/// Invites someone by email. They get a link that joins the project with
/// the role after they sign in.
#[utoipa::path(post, path = "/api/v1/projects/{id}/invitations", tag = "sharing",
    security(("bearer" = [])), params(("id" = Uuid, Path)), request_body = InviteBody,
    responses((status = 201, body = PendingInvitation), (status = 402, body = texink_contracts::ErrorBody),
              (status = 409, body = texink_contracts::ErrorBody)))]
pub async fn invite(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<InviteBody>,
) -> Result<(StatusCode, Json<PendingInvitation>), ApiError> {
    principal.require_write()?;
    let me = principal.user_id();
    let project = member_project(&ctx, id, me).await?;
    require_owner(&project)?;
    let role = shareable(body.role)?;
    let email = Mailer::parse_address(&body.email)
        .map_err(|_| ApiError::new(ErrorCode::BadRequest, "enter one valid email address"))?;
    let members = ctx.db.sharing().members(id).await?;
    if members.iter().any(|m| m.email.eq_ignore_ascii_case(&email)) {
        return Err(ApiError::new(
            ErrorCode::Conflict,
            "this person is already a member",
        ));
    }
    if ctx
        .db
        .sharing()
        .invitations(id)
        .await?
        .iter()
        .any(|i| i.email.eq_ignore_ascii_case(&email))
    {
        return Err(ApiError::new(
            ErrorCode::Conflict,
            "this address is already invited; use Resend",
        ));
    }
    check_collaborators(&ctx, &project, true).await?;
    let token = random_token()?;
    let expires = OffsetDateTime::now_utc() + Duration::days(INVITATION_DAYS);
    let invitation_id = ctx
        .db
        .sharing()
        .create_invitation(id, &email, role, &hash_token(&token), me, expires)
        .await?;
    record(
        &ctx,
        NewEvent {
            project_id: id,
            actor_id: Some(me),
            action: "invited",
            subject_email: Some(&email),
            role: Some(role),
            ..Default::default()
        },
    )
    .await;
    send_invitation(
        &ctx,
        &ctx.mailer,
        &email,
        &principal.user.display_name,
        &project.name,
        body.role,
        &token,
    )
    .await
    .map_err(mail_failed)?;
    // Someone who already has an account with this address sees it in the app too.
    for user in ctx.db.users().by_email(&email).await? {
        if user.email_verified {
            crate::notify::send(
                &ctx,
                crate::notify::Notice {
                    to: user.id,
                    kind: texink_db::notifications::Kind::Invitation,
                    project_id: Some(id),
                    actor_id: me,
                    title: format!(
                        "{} invited you to “{}”",
                        principal.user.display_name, project.name
                    ),
                    body: &format!("You will be able to {}.", role_words(body.role)),
                    url: "/projects".into(),
                },
            )
            .await;
        }
    }
    Ok((
        StatusCode::CREATED,
        Json(PendingInvitation {
            id: invitation_id,
            email,
            role: body.role,
            invited_by: Some(principal.user.display_name.clone()),
            sent_at: OffsetDateTime::now_utc(),
            expires_at: expires,
        }),
    ))
}

/// Sends the invitation again with a new link; the older email stops
/// working.
#[utoipa::path(post, path = "/api/v1/projects/{id}/invitations/{invitation}/resend", tag = "sharing",
    security(("bearer" = [])), params(("id" = Uuid, Path), ("invitation" = Uuid, Path)),
    responses((status = 200, body = PendingInvitation), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn resend_invitation(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, invitation_id)): Path<(Uuid, Uuid)>,
) -> Result<Json<PendingInvitation>, ApiError> {
    principal.require_write()?;
    let me = principal.user_id();
    let project = member_project(&ctx, id, me).await?;
    require_owner(&project)?;
    let token = random_token()?;
    let expires = OffsetDateTime::now_utc() + Duration::days(INVITATION_DAYS);
    let invitation = ctx
        .db
        .sharing()
        .reissue_invitation(id, invitation_id, &hash_token(&token), expires)
        .await?;
    record(
        &ctx,
        NewEvent {
            project_id: id,
            actor_id: Some(me),
            action: "invitation_resent",
            subject_email: Some(&invitation.email),
            role: Some(invitation.role),
            ..Default::default()
        },
    )
    .await;
    send_invitation(
        &ctx,
        &ctx.mailer,
        &invitation.email,
        &principal.user.display_name,
        &project.name,
        invitation.role.into(),
        &token,
    )
    .await
    .map_err(mail_failed)?;
    Ok(Json(PendingInvitation {
        id: invitation.id,
        email: invitation.email,
        role: invitation.role.into(),
        invited_by: invitation.invited_by,
        sent_at: invitation.sent_at,
        expires_at: invitation.expires_at,
    }))
}

/// Cancels a pending invitation; its link stops working.
#[utoipa::path(delete, path = "/api/v1/projects/{id}/invitations/{invitation}", tag = "sharing",
    security(("bearer" = [])), params(("id" = Uuid, Path), ("invitation" = Uuid, Path)),
    responses((status = 204), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn cancel_invitation(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, invitation_id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    principal.require_write()?;
    let me = principal.user_id();
    let project = member_project(&ctx, id, me).await?;
    require_owner(&project)?;
    let (email, role) = ctx
        .db
        .sharing()
        .delete_invitation(id, invitation_id)
        .await?;
    record(
        &ctx,
        NewEvent {
            project_id: id,
            actor_id: Some(me),
            action: "invitation_cancelled",
            subject_email: Some(&email),
            role: Some(role),
            ..Default::default()
        },
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

/// Changes a member's role. Open editors switch at once.
#[utoipa::path(patch, path = "/api/v1/projects/{id}/members/{user}", tag = "sharing",
    security(("bearer" = [])), params(("id" = Uuid, Path), ("user" = Uuid, Path)),
    request_body = RoleBody,
    responses((status = 200, body = Member), (status = 404, body = texink_contracts::ErrorBody),
              (status = 409, body = texink_contracts::ErrorBody)))]
pub async fn change_role(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, user_id)): Path<(Uuid, Uuid)>,
    Json(body): Json<RoleBody>,
) -> Result<Json<Member>, ApiError> {
    principal.require_write()?;
    let me = principal.user_id();
    let project = member_project(&ctx, id, me).await?;
    require_owner(&project)?;
    let role = shareable(body.role)?;
    let members = ctx.db.sharing().members(id).await?;
    let member = members
        .into_iter()
        .find(|m| m.user_id == user_id)
        .ok_or_else(|| ApiError::not_found("member"))?;
    if member.role == DbRole::Owner {
        return Err(ApiError::new(
            ErrorCode::Conflict,
            "the owner's role changes only by a transfer",
        ));
    }
    if member.role != role {
        ctx.db.projects().upsert_member(id, user_id, role).await?;
        let from = ProjectRole::from(member.role).as_str();
        record(
            &ctx,
            NewEvent {
                project_id: id,
                actor_id: Some(me),
                action: "role_changed",
                subject_user_id: Some(user_id),
                role: Some(role),
                detail: Some(&format!("was {from}")),
                ..Default::default()
            },
        )
        .await;
        crate::notify::send(
            &ctx,
            crate::notify::Notice {
                to: user_id,
                kind: texink_db::notifications::Kind::Role,
                project_id: Some(id),
                actor_id: me,
                title: format!(
                    "{} changed your role in “{}”: you can now {}",
                    principal.user.display_name,
                    project.name,
                    role_words(body.role)
                ),
                body: "",
                url: format!("/project/{id}"),
            },
        )
        .await;
    }
    Ok(Json(Member {
        user_id,
        name: member.name,
        email: Some(member.email),
        role: body.role,
        you: false,
    }))
}

/// Removes a member. Their open editors close at once.
#[utoipa::path(delete, path = "/api/v1/projects/{id}/members/{user}", tag = "sharing",
    security(("bearer" = [])), params(("id" = Uuid, Path), ("user" = Uuid, Path)),
    responses((status = 204), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn remove_member(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, user_id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    principal.require_write()?;
    let me = principal.user_id();
    let project = member_project(&ctx, id, me).await?;
    require_owner(&project)?;
    if user_id == me {
        return Err(ApiError::new(
            ErrorCode::Conflict,
            "the owner cannot be removed; transfer the project first",
        ));
    }
    ctx.db.projects().remove_member(id, user_id).await?;
    record(
        &ctx,
        NewEvent {
            project_id: id,
            actor_id: Some(me),
            action: "removed",
            subject_user_id: Some(user_id),
            ..Default::default()
        },
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

/// Turns a link on, or gives it a new address (the old one stops working).
#[utoipa::path(put, path = "/api/v1/projects/{id}/links/{kind}", tag = "sharing",
    security(("bearer" = [])), params(("id" = Uuid, Path), ("kind" = LinkKind, Path)),
    responses((status = 200, body = ShareLink), (status = 403, body = texink_contracts::ErrorBody)))]
pub async fn enable_link(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, kind)): Path<(Uuid, LinkKind)>,
) -> Result<Json<ShareLink>, ApiError> {
    principal.require_write()?;
    let me = principal.user_id();
    let project = member_project(&ctx, id, me).await?;
    require_owner(&project)?;
    let existed = ctx
        .db
        .sharing()
        .links(id)
        .await?
        .iter()
        .any(|(k, _)| k == kind.as_str());
    let token = random_token()?;
    ctx.db
        .sharing()
        .set_link(id, kind.as_str(), &token, me)
        .await?;
    record(
        &ctx,
        NewEvent {
            project_id: id,
            actor_id: Some(me),
            action: if existed {
                "link_regenerated"
            } else {
                "link_enabled"
            },
            role: kind.role(),
            detail: Some(kind.as_str()),
            ..Default::default()
        },
    )
    .await;
    Ok(Json(ShareLink {
        kind,
        url: link_url(&ctx, kind, &token),
    }))
}

/// Turns a link off. People who already joined stay members.
#[utoipa::path(delete, path = "/api/v1/projects/{id}/links/{kind}", tag = "sharing",
    security(("bearer" = [])), params(("id" = Uuid, Path), ("kind" = LinkKind, Path)),
    responses((status = 204), (status = 403, body = texink_contracts::ErrorBody)))]
pub async fn disable_link(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path((id, kind)): Path<(Uuid, LinkKind)>,
) -> Result<StatusCode, ApiError> {
    principal.require_write()?;
    let me = principal.user_id();
    let project = member_project(&ctx, id, me).await?;
    require_owner(&project)?;
    if ctx.db.sharing().delete_link(id, kind.as_str()).await? {
        record(
            &ctx,
            NewEvent {
                project_id: id,
                actor_id: Some(me),
                action: "link_disabled",
                role: kind.role(),
                detail: Some(kind.as_str()),
                ..Default::default()
            },
        )
        .await;
    }
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------
// Invitations, for the person invited

/// What an emailed invitation offers. Works without signing in, so the
/// page can say what the invitation is before the sign-in.
#[utoipa::path(get, path = "/api/v1/invitations/{token}", tag = "sharing",
    params(("token" = String, Path)),
    responses((status = 200, body = InvitationPreview), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn preview_invitation(
    State(ctx): State<ApiContext>,
    Path(token): Path<String>,
) -> Result<Json<InvitationPreview>, ApiError> {
    let token = token_shape(&token)?;
    ctx.limits.check(Bucket::Anonymous, token)?;
    let invitation = ctx
        .db
        .sharing()
        .invitation_by_token(&hash_token(token))
        .await?;
    Ok(Json(InvitationPreview {
        project_name: invitation.project_name,
        role: invitation.role.into(),
        invited_by: invitation.invited_by,
        email_hint: email_hint(&invitation.email),
    }))
}

/// Accepts an emailed invitation with the signed-in account.
#[utoipa::path(post, path = "/api/v1/invitations/{token}/accept", tag = "sharing",
    security(("bearer" = [])), params(("token" = String, Path)),
    responses((status = 200, body = Joined), (status = 402, body = texink_contracts::ErrorBody),
              (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn accept_invitation(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(token): Path<String>,
) -> Result<Json<Joined>, ApiError> {
    principal.require_write()?;
    let token = token_shape(&token)?;
    let invitation = ctx
        .db
        .sharing()
        .invitation_by_token(&hash_token(token))
        .await?;
    accept(&ctx, principal.user_id(), invitation).await
}

/// Invitations sent to the caller's verified address, for the dashboard.
#[utoipa::path(get, path = "/api/v1/me/invitations", tag = "sharing",
    security(("bearer" = [])),
    responses((status = 200, body = Vec<ReceivedInvitation>)))]
pub async fn my_invitations(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<Vec<ReceivedInvitation>>, ApiError> {
    if !principal.user.email_verified {
        return Ok(Json(Vec::new()));
    }
    let list = ctx
        .db
        .sharing()
        .invitations_for_email(&principal.user.email)
        .await?;
    Ok(Json(
        list.into_iter()
            .map(|i| ReceivedInvitation {
                id: i.id,
                project_id: i.project_id,
                project_name: i.project_name,
                role: i.role.into(),
                invited_by: i.invited_by,
            })
            .collect(),
    ))
}

async fn my_invitation(
    ctx: &ApiContext,
    principal: &texink_auth::Principal,
    invitation_id: Uuid,
) -> Result<texink_db::sharing::ReceivedInvitation, ApiError> {
    if !principal.user.email_verified {
        return Err(ApiError::not_found("invitation"));
    }
    ctx.db
        .sharing()
        .invitations_for_email(&principal.user.email)
        .await?
        .into_iter()
        .find(|i| i.id == invitation_id)
        .ok_or_else(|| ApiError::not_found("invitation"))
}

/// Accepts an invitation listed on the dashboard.
#[utoipa::path(post, path = "/api/v1/me/invitations/{invitation}/accept", tag = "sharing",
    security(("bearer" = [])), params(("invitation" = Uuid, Path)),
    responses((status = 200, body = Joined), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn accept_my_invitation(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(invitation_id): Path<Uuid>,
) -> Result<Json<Joined>, ApiError> {
    principal.require_write()?;
    let invitation = my_invitation(&ctx, &principal, invitation_id).await?;
    accept(&ctx, principal.user_id(), invitation).await
}

/// Declines an invitation listed on the dashboard.
#[utoipa::path(delete, path = "/api/v1/me/invitations/{invitation}", tag = "sharing",
    security(("bearer" = [])), params(("invitation" = Uuid, Path)),
    responses((status = 204), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn decline_invitation(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(invitation_id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    principal.require_write()?;
    let invitation = my_invitation(&ctx, &principal, invitation_id).await?;
    let project_id = ctx
        .db
        .sharing()
        .decline_invitation(invitation.id, &principal.user.email)
        .await?;
    record(
        &ctx,
        NewEvent {
            project_id,
            actor_id: Some(principal.user_id()),
            action: "invitation_declined",
            subject_email: Some(&invitation.email),
            role: Some(invitation.role),
            ..Default::default()
        },
    )
    .await;
    Ok(StatusCode::NO_CONTENT)
}

async fn accept(
    ctx: &ApiContext,
    me: Uuid,
    invitation: texink_db::sharing::ReceivedInvitation,
) -> Result<Json<Joined>, ApiError> {
    let project_id = invitation.project_id;
    let already = ctx.db.projects().for_member(project_id, me).await.ok();
    if already.is_none() {
        let project = project_for_limits(ctx, project_id).await?;
        check_collaborators(ctx, &project, false).await?;
    }
    let (_, role) = ctx
        .db
        .sharing()
        .accept_invitation(invitation.id, me)
        .await?;
    record(
        ctx,
        NewEvent {
            project_id,
            actor_id: Some(me),
            action: "invitation_accepted",
            subject_user_id: Some(me),
            subject_email: Some(&invitation.email),
            role: Some(invitation.role),
            ..Default::default()
        },
    )
    .await;
    Ok(Json(Joined {
        project_id,
        role: role.into(),
    }))
}

/// The project as its owner sees it, to read its workspace for limits.
async fn project_for_limits(ctx: &ApiContext, project_id: Uuid) -> Result<MemberProject, ApiError> {
    let owner = ctx
        .db
        .sharing()
        .members(project_id)
        .await?
        .into_iter()
        .find(|m| m.role == DbRole::Owner)
        .ok_or_else(|| ApiError::not_found("project"))?;
    member_project(ctx, project_id, owner.user_id).await
}

// ---------------------------------------------------------------------------
// Share links

/// What a read or edit link offers. Works without signing in.
#[utoipa::path(get, path = "/api/v1/links/{token}", tag = "sharing",
    params(("token" = String, Path)),
    responses((status = 200, body = LinkPreview), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn preview_link(
    State(ctx): State<ApiContext>,
    Path(token): Path<String>,
) -> Result<Json<LinkPreview>, ApiError> {
    let token = token_shape(&token)?;
    ctx.limits.check(Bucket::Anonymous, token)?;
    let link = ctx.db.sharing().link_by_token(token).await?;
    let role = LinkKind::parse(&link.kind)
        .and_then(LinkKind::role)
        .ok_or_else(|| ApiError::not_found("link"))?;
    Ok(Json(LinkPreview {
        project_name: link.project_name,
        owner_name: link.owner_name,
        role: role.into(),
    }))
}

/// Joins the project through a read or edit link.
#[utoipa::path(post, path = "/api/v1/links/{token}/join", tag = "sharing",
    security(("bearer" = [])), params(("token" = String, Path)),
    responses((status = 200, body = Joined), (status = 402, body = texink_contracts::ErrorBody),
              (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn join_link(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(token): Path<String>,
) -> Result<Json<Joined>, ApiError> {
    principal.require_write()?;
    let me = principal.user_id();
    let token = token_shape(&token)?;
    let link = ctx.db.sharing().link_by_token(token).await?;
    let role = LinkKind::parse(&link.kind)
        .and_then(LinkKind::role)
        .ok_or_else(|| ApiError::not_found("link"))?;
    let before = ctx
        .db
        .projects()
        .for_member(link.project_id, me)
        .await
        .ok()
        .map(|p| p.role);
    if before.is_none() {
        let project = project_for_limits(&ctx, link.project_id).await?;
        check_collaborators(&ctx, &project, false).await?;
    }
    let now = ctx.db.sharing().join(link.project_id, me, role).await?;
    if before != Some(now) {
        record(
            &ctx,
            NewEvent {
                project_id: link.project_id,
                actor_id: Some(me),
                action: "joined_by_link",
                subject_user_id: Some(me),
                role: Some(now),
                detail: Some(&link.kind),
                ..Default::default()
            },
        )
        .await;
    }
    Ok(Json(Joined {
        project_id: link.project_id,
        role: now.into(),
    }))
}

// ---------------------------------------------------------------------------
// Public view link

async fn public_link(
    ctx: &ApiContext,
    token: &str,
) -> Result<texink_db::sharing::SharedLink, ApiError> {
    let token = token_shape(token)?;
    ctx.limits.check(Bucket::Anonymous, token)?;
    let link = ctx.db.sharing().link_by_token(token).await?;
    if link.kind != LinkKind::Public.as_str() {
        return Err(ApiError::not_found("link"));
    }
    Ok(link)
}

/// The project behind a public view link: name, files and latest PDF.
/// No account needed; never shows members or their addresses.
#[utoipa::path(get, path = "/api/v1/public/{token}", tag = "sharing",
    params(("token" = String, Path)),
    responses((status = 200, body = PublicProject), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn public_project(
    State(ctx): State<ApiContext>,
    Path(token): Path<String>,
) -> Result<Json<PublicProject>, ApiError> {
    let link = public_link(&ctx, &token).await?;
    let project = project_for_limits(&ctx, link.project_id).await?;
    let files = ctx
        .db
        .files()
        .list(link.project_id)
        .await?
        .into_iter()
        .map(FileEntry::from)
        .collect();
    let pdf_url = super::compile::latest_pdf(&ctx, link.project_id).await?;
    Ok(Json(PublicProject {
        name: link.project_name,
        owner_name: link.owner_name,
        files,
        main_document_id: project.main_document_id,
        pdf_url,
    }))
}

/// One file of the project behind a public view link.
#[utoipa::path(get, path = "/api/v1/public/{token}/files/{entry}", tag = "sharing",
    params(("token" = String, Path), ("entry" = Uuid, Path)),
    responses((status = 200, body = EntryContent), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn public_file(
    State(ctx): State<ApiContext>,
    Path((token, entry)): Path<(String, Uuid)>,
) -> Result<Json<EntryContent>, ApiError> {
    let link = public_link(&ctx, &token).await?;
    Ok(Json(
        super::files::content(&ctx, link.project_id, entry).await?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hints_hide_most_of_the_address() {
        assert_eq!(email_hint("ada@example.org"), "a••@example.org");
        assert_eq!(email_hint("nope"), "••");
    }

    #[test]
    fn tokens_have_one_shape() {
        assert!(token_shape(&"a".repeat(64)).is_ok());
        assert!(token_shape(&"a".repeat(63)).is_err());
        assert!(token_shape(&format!("{}g", "a".repeat(63))).is_err());
    }
}
