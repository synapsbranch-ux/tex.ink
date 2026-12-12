//! GitHub (I4): connecting a GitHub account through the TexInk App,
//! linking a project to a repository branch, the changes view, pull, push,
//! and the App's webhook.
//!
//! Membership is checked on every project route; the repository a project
//! links to is read back from GitHub with the person's own token, never
//! taken from the request.

use std::collections::HashMap;

use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::json;
use texink_contracts::{ApiError, ErrorCode, ProjectRole};
use texink_db::github::{Link, LinkState};
use texink_db::projects::MemberProject;
use texink_entitlements::Feature;
use texink_integrations::github::verify_signature;
use time::OffsetDateTime;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::github::{
    self as sync, Change, Direction, PullResult, PushResult, Resolution, map_error, service,
    user_token,
};
use crate::history::sha256_hex;
use crate::routes::history::{DiffHunk, FileDiff, MAX_DIFF_BYTES, files_changed, hunks};
use crate::routes::projects::member_project;
use crate::{ApiContext, CurrentUser};

const STATE_TTL_SECS: i64 = 600;
const MAX_MESSAGE: usize = 5_000;

pub fn router() -> Router<ApiContext> {
    Router::new()
        .route("/me/github", get(get_account).delete(disconnect))
        .route("/me/github/connect", post(connect))
        .route("/me/github/repositories", get(list_repositories))
        .route("/me/github/branches", get(list_branches))
        .route("/integrations/github/callback", get(callback))
        .route("/integrations/github/webhook", post(webhook))
        .route(
            "/projects/{id}/github",
            get(get_link).put(put_link).delete(delete_link),
        )
        .route("/projects/{id}/github/status", get(status))
        .route("/projects/{id}/github/diff", get(diff))
        .route("/projects/{id}/github/pull", post(pull))
        .route("/projects/{id}/github/push", post(push))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct GitHubAccount {
    /// GitHub is set up on this installation.
    pub available: bool,
    /// The person connected their GitHub account.
    pub connected: bool,
    pub login: Option<String>,
    pub name: Option<String>,
    /// Where to install the App on more accounts or repositories.
    pub install_url: Option<String>,
}

/// The person's GitHub connection.
#[utoipa::path(get, path = "/api/v1/me/github", tag = "github", security(("bearer" = [])),
    responses((status = 200, body = GitHubAccount)))]
pub async fn get_account(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<GitHubAccount>, ApiError> {
    let Some(gh) = ctx.github.as_ref() else {
        return Ok(Json(GitHubAccount {
            available: false,
            connected: false,
            login: None,
            name: None,
            install_url: None,
        }));
    };
    let account = ctx.db.github().account(principal.user_id()).await?;
    Ok(Json(GitHubAccount {
        available: true,
        connected: account.is_some(),
        login: account.as_ref().map(|a| a.login.clone()),
        name: account.and_then(|a| a.name),
        install_url: Some(format!(
            "{}/apps/{}/installations/new",
            gh.client.settings().web_url,
            gh.client.settings().app_slug
        )),
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ConnectBody {
    /// Where to come back to in the web app, a path such as `/project/…`.
    #[serde(default)]
    pub return_to: Option<String>,
    /// Install the App (pick an account and repositories) instead of only
    /// authorizing.
    #[serde(default)]
    pub install: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ConnectUrl {
    /// Open this page on GitHub.
    pub url: String,
}

/// Starts connecting GitHub: returns the GitHub page to open.
#[utoipa::path(post, path = "/api/v1/me/github/connect", tag = "github", security(("bearer" = [])),
    request_body = ConnectBody,
    responses((status = 200, body = ConnectUrl), (status = 503, body = texink_contracts::ErrorBody)))]
pub async fn connect(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Json(body): Json<ConnectBody>,
) -> Result<Json<ConnectUrl>, ApiError> {
    principal.require_write()?;
    let gh = service(&ctx)?;
    let return_to = safe_return(body.return_to.as_deref());
    let mut raw = [0u8; 32];
    getrandom::fill(&mut raw).map_err(|e| ApiError::internal(e.to_string()))?;
    let state = hex::encode(raw);
    ctx.db
        .github()
        .create_state(
            &sha256_hex(state.as_bytes()),
            principal.user_id(),
            &return_to,
            STATE_TTL_SECS,
        )
        .await?;
    let url = if body.install {
        gh.client.install_url(&state)
    } else {
        gh.client.authorize_url(&state, &gh.callback_url)
    };
    Ok(Json(ConnectUrl { url }))
}

/// A path inside the web app, or the integrations page.
fn safe_return(path: Option<&str>) -> String {
    match path {
        Some(p)
            if p.starts_with('/')
                && !p.starts_with("//")
                && !p.contains('\\')
                && !p.chars().any(char::is_control)
                && p.len() <= 500 =>
        {
            p.to_owned()
        }
        _ => "/account/integrations".into(),
    }
}

fn with_query(path: &str, key: &str, value: &str) -> String {
    let sep = if path.contains('?') { '&' } else { '?' };
    format!("{path}{sep}{key}={value}")
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct CallbackQuery {
    pub code: Option<String>,
    pub state: Option<String>,
    pub installation_id: Option<i64>,
    pub setup_action: Option<String>,
}

/// Where GitHub sends the browser back after authorization or
/// installation. Not called by the web app.
#[utoipa::path(get, path = "/api/v1/integrations/github/callback", tag = "github",
    params(CallbackQuery), responses((status = 303)))]
pub async fn callback(
    State(ctx): State<ApiContext>,
    Query(query): Query<CallbackQuery>,
) -> Response {
    let Some(gh) = ctx.github.as_ref() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let home = |path: &str| Redirect::to(&format!("{}{path}", gh.public_url)).into_response();
    let state = match query.state.as_deref() {
        Some(s) if !s.is_empty() => s,
        // An installation change started on GitHub: nothing to store.
        _ => return home(&with_query("/account/integrations", "github", "installed")),
    };
    let taken = match ctx
        .db
        .github()
        .take_state(&sha256_hex(state.as_bytes()))
        .await
    {
        Ok(Some(t)) => t,
        Ok(None) => return home(&with_query("/account/integrations", "github", "expired")),
        Err(error) => {
            tracing::warn!(%error, "GitHub callback state lookup failed");
            return home(&with_query("/account/integrations", "github", "error"));
        }
    };
    let (user_id, return_to) = taken;
    let Some(code) = query.code.as_deref().filter(|c| !c.is_empty()) else {
        // Installed without authorizing: authorizing comes next.
        return home(&with_query(&return_to, "github", "installed"));
    };
    let outcome = async {
        let tokens = gh
            .client
            .exchange_code(code, &gh.callback_url)
            .await
            .map_err(map_error)?;
        let user = gh
            .client
            .user(&tokens.access_token)
            .await
            .map_err(map_error)?;
        sync::store_tokens(&ctx.db, gh, user_id, &user, &tokens).await
    }
    .await;
    match outcome {
        Ok(()) => home(&with_query(&return_to, "github", "connected")),
        Err(error) => {
            tracing::warn!(?error, "GitHub authorization failed");
            home(&with_query(&return_to, "github", "error"))
        }
    }
}

/// Disconnects GitHub. Linked projects stay linked for other members.
#[utoipa::path(delete, path = "/api/v1/me/github", tag = "github", security(("bearer" = [])),
    responses((status = 204)))]
pub async fn disconnect(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<StatusCode, ApiError> {
    principal.require_write()?;
    ctx.db.github().delete_account(principal.user_id()).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RepositoryInfo {
    pub installation_id: i64,
    pub id: i64,
    pub owner: String,
    pub name: String,
    pub full_name: String,
    pub private: bool,
    pub default_branch: Option<String>,
    /// The person can push to it.
    pub can_push: bool,
}

/// Repositories where the App is installed and the person has access.
#[utoipa::path(get, path = "/api/v1/me/github/repositories", tag = "github", security(("bearer" = [])),
    responses((status = 200, body = Vec<RepositoryInfo>), (status = 403, body = texink_contracts::ErrorBody)))]
pub async fn list_repositories(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<Vec<RepositoryInfo>>, ApiError> {
    let gh = service(&ctx)?;
    let auth = user_token(&ctx, principal.user_id()).await?;
    let mut out = Vec::new();
    for installation in gh
        .client
        .installations(&auth.token)
        .await
        .map_err(map_error)?
    {
        for repo in gh
            .client
            .installation_repositories(&auth.token, installation.id)
            .await
            .map_err(map_error)?
        {
            out.push(RepositoryInfo {
                installation_id: installation.id,
                id: repo.id,
                owner: repo.owner.login,
                name: repo.name,
                full_name: repo.full_name,
                private: repo.private,
                default_branch: repo.default_branch,
                can_push: repo.permissions.is_none_or(|p| p.push),
            });
        }
    }
    out.sort_by_key(|a| a.full_name.to_lowercase());
    Ok(Json(out))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct BranchesQuery {
    pub owner: String,
    pub repo: String,
}

/// Branches of a repository the person can reach.
#[utoipa::path(get, path = "/api/v1/me/github/branches", tag = "github", security(("bearer" = [])),
    params(BranchesQuery),
    responses((status = 200, body = Vec<String>), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn list_branches(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Query(query): Query<BranchesQuery>,
) -> Result<Json<Vec<String>>, ApiError> {
    let gh = service(&ctx)?;
    let auth = user_token(&ctx, principal.user_id()).await?;
    let branches = gh
        .client
        .branches(&auth.token, &query.owner, &query.repo)
        .await
        .map_err(map_error)?;
    Ok(Json(branches.into_iter().map(|b| b.name).collect()))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct LinkInfo {
    pub owner: String,
    pub repo: String,
    pub branch: String,
    /// The repository on GitHub.
    pub html_url: String,
    /// The commit the project was last synced with.
    pub base_commit: Option<String>,
    /// GitHub reported new commits on the branch since the last sync.
    pub behind: bool,
    pub state: LinkState,
    #[serde(with = "time::serde::rfc3339::option")]
    #[schema(value_type = Option<String>, format = DateTime)]
    pub synced_at: Option<OffsetDateTime>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ProjectGitHub {
    /// GitHub is set up on this installation.
    pub available: bool,
    /// The project's plan includes GitHub sync.
    pub in_plan: bool,
    /// The caller connected their GitHub account.
    pub connected: bool,
    /// The caller may link, pull and push.
    pub can_sync: bool,
    pub link: Option<LinkInfo>,
}

fn link_info(ctx: &ApiContext, link: Link) -> LinkInfo {
    let web = ctx.github.as_ref().map_or("https://github.com", |g| {
        g.client.settings().web_url.as_str()
    });
    LinkInfo {
        html_url: format!("{web}/{}/{}/tree/{}", link.owner, link.repo, link.branch),
        owner: link.owner,
        repo: link.repo,
        branch: link.branch,
        base_commit: link.base_commit,
        behind: link.behind,
        state: link.state,
        synced_at: link.synced_at,
    }
}

fn can_sync(project: &MemberProject, principal: &texink_auth::Principal) -> bool {
    principal.can_write() && ProjectRole::from(project.role).can_manage_files()
}

async fn syncer(
    ctx: &ApiContext,
    principal: &texink_auth::Principal,
    id: Uuid,
) -> Result<MemberProject, ApiError> {
    principal.require_write()?;
    let project = member_project(ctx, id, principal.user_id()).await?;
    if !ProjectRole::from(project.role).can_manage_files() {
        return Err(ApiError::new(
            ErrorCode::Forbidden,
            "only editors can sync with GitHub",
        ));
    }
    service(ctx)?;
    texink_entitlements::resolve_for_workspace(&ctx.db, project.workspace_id)
        .await?
        .require(Feature::GithubSync)?;
    Ok(project)
}

async fn linked(ctx: &ApiContext, project: Uuid) -> Result<Link, ApiError> {
    ctx.db
        .github()
        .link(project)
        .await?
        .ok_or_else(|| ApiError::new(ErrorCode::NotFound, "this project is not linked to GitHub"))
}

/// The project's GitHub link and what the caller can do with it.
#[utoipa::path(get, path = "/api/v1/projects/{id}/github", tag = "github", security(("bearer" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, body = ProjectGitHub), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn get_link(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<ProjectGitHub>, ApiError> {
    let project = member_project(&ctx, id, principal.user_id()).await?;
    let in_plan = texink_entitlements::resolve_for_workspace(&ctx.db, project.workspace_id)
        .await?
        .has(Feature::GithubSync);
    let connected = ctx
        .db
        .github()
        .account(principal.user_id())
        .await?
        .is_some();
    let link = ctx.db.github().link(id).await?;
    Ok(Json(ProjectGitHub {
        available: ctx.github.is_some(),
        in_plan,
        connected,
        can_sync: can_sync(&project, &principal),
        link: link.map(|l| link_info(&ctx, l)),
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct LinkBody {
    pub installation_id: i64,
    pub repository_id: i64,
    pub branch: String,
}

/// Links the project to a repository branch (replacing an earlier link).
#[utoipa::path(put, path = "/api/v1/projects/{id}/github", tag = "github", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = LinkBody,
    responses((status = 200, body = LinkInfo), (status = 403, body = texink_contracts::ErrorBody),
        (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn put_link(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<LinkBody>,
) -> Result<Json<LinkInfo>, ApiError> {
    let project = syncer(&ctx, &principal, id).await?;
    let gh = service(&ctx)?;
    let auth = user_token(&ctx, principal.user_id()).await?;
    // The repository must be one the App and the person can both reach;
    // its name comes from GitHub, not from the request.
    let repos = gh
        .client
        .installation_repositories(&auth.token, body.installation_id)
        .await
        .map_err(map_error)?;
    let Some(repo) = repos.into_iter().find(|r| r.id == body.repository_id) else {
        return Err(ApiError::new(
            ErrorCode::NotFound,
            "the TexInk app cannot reach this repository; install it there first",
        ));
    };
    let branch = body.branch.trim();
    if branch.is_empty() || branch.len() > 255 {
        return Err(ApiError::new(ErrorCode::BadRequest, "choose a branch"));
    }
    gh.client
        .head(&auth.token, &repo.owner.login, &repo.name, branch)
        .await
        .map_err(map_error)?;
    let link = ctx
        .db
        .github()
        .create_link(texink_db::github::NewLink {
            project_id: project.id,
            installation_id: body.installation_id,
            repo_id: repo.id,
            owner: &repo.owner.login,
            repo: &repo.name,
            branch,
            linked_by: principal.user_id(),
        })
        .await?;
    log(
        &ctx,
        id,
        principal.user_id(),
        "github.linked",
        json!({ "repository": repo.full_name, "branch": branch }),
    )
    .await;
    Ok(Json(link_info(&ctx, link)))
}

/// Unlinks the project. Nothing changes on GitHub.
#[utoipa::path(delete, path = "/api/v1/projects/{id}/github", tag = "github", security(("bearer" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 204), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn delete_link(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    principal.require_write()?;
    let project = member_project(&ctx, id, principal.user_id()).await?;
    if !ProjectRole::from(project.role).can_manage_files() {
        return Err(ApiError::forbidden());
    }
    if !ctx.db.github().delete_link(id).await? {
        return Err(ApiError::new(
            ErrorCode::NotFound,
            "this project is not linked to GitHub",
        ));
    }
    log(&ctx, id, principal.user_id(), "github.unlinked", json!({})).await;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SyncStatus {
    pub link: LinkInfo,
    /// The branch's commit on GitHub now.
    pub head: String,
    /// Every path that differs, with the way it goes.
    pub changes: Vec<Change>,
    /// Changes a push would send.
    pub to_push: usize,
    /// Changes a pull would bring.
    pub to_pull: usize,
    pub conflicts: usize,
    /// The branch moved since the last sync: pull before pushing.
    pub must_pull: bool,
    /// Paths on GitHub that TexInk does not sync (links, submodules, very
    /// large files).
    pub skipped: Vec<String>,
}

/// The changes view: what differs between the project and the branch.
#[utoipa::path(get, path = "/api/v1/projects/{id}/github/status", tag = "github", security(("bearer" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, body = SyncStatus), (status = 403, body = texink_contracts::ErrorBody),
        (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn status(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<SyncStatus>, ApiError> {
    syncer(&ctx, &principal, id).await?;
    let gh = service(&ctx)?;
    let link = linked(&ctx, id).await?;
    let auth = user_token(&ctx, principal.user_id()).await?;
    let remote = sync::remote(&gh.client, &auth.token, &link).await?;
    let base = ctx.db.github().base(id).await?;
    let local = sync::local_files(&ctx.db, &ctx.storage, id).await?;
    let shas = local
        .iter()
        .map(|(p, f)| (p.clone(), f.git_sha.clone()))
        .collect();
    let changes = sync::compare(&shas, &base, &remote.files);
    let count = |d: Direction| changes.iter().filter(|c| c.direction == d).count();
    let must_pull = link.base_commit.as_deref() != Some(remote.head.as_str());
    let mut info = link_info(&ctx, link);
    info.behind = must_pull;
    Ok(Json(SyncStatus {
        head: remote.head,
        to_push: count(Direction::Push),
        to_pull: count(Direction::Pull),
        conflicts: count(Direction::Conflict),
        must_pull,
        skipped: remote.skipped,
        changes,
        link: info,
    }))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct GitDiffQuery {
    pub path: String,
}

/// How one path differs: from the project's version (old) to GitHub's
/// (new).
#[utoipa::path(get, path = "/api/v1/projects/{id}/github/diff", tag = "github", security(("bearer" = [])),
    params(("id" = Uuid, Path), GitDiffQuery),
    responses((status = 200, body = FileDiff), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn diff(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Query(query): Query<GitDiffQuery>,
) -> Result<Json<FileDiff>, ApiError> {
    syncer(&ctx, &principal, id).await?;
    let link = linked(&ctx, id).await?;
    let auth = user_token(&ctx, principal.user_id()).await?;
    let (mine, theirs) = sync::texts_of(&ctx, id, &link, &auth.token, &query.path).await?;
    if mine.is_none() && theirs.is_none() {
        return Err(ApiError::new(
            ErrorCode::NotFound,
            "no such file on either side",
        ));
    }
    let as_text = |d: &Option<Vec<u8>>| match d {
        None => Some(String::new()),
        Some(bytes) => String::from_utf8(bytes.clone())
            .ok()
            .filter(|s| !s.contains('\0')),
    };
    let empty = |text: bool, too_large: bool| FileDiff {
        path: query.path.clone(),
        text,
        too_large,
        hunks: Vec::<DiffHunk>::new(),
        added: 0,
        removed: 0,
    };
    let (Some(old), Some(new)) = (as_text(&mine), as_text(&theirs)) else {
        return Ok(Json(empty(false, false)));
    };
    if old.len() + new.len() > MAX_DIFF_BYTES {
        return Ok(Json(empty(true, true)));
    }
    let (hunks, added, removed) = hunks(&old, &new);
    Ok(Json(FileDiff {
        path: query.path,
        text: true,
        too_large: false,
        hunks,
        added,
        removed,
    }))
}

#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PullBody {
    /// The version to keep for each conflicting path.
    #[serde(default)]
    pub resolutions: HashMap<String, Resolution>,
}

/// Brings the branch's changes into the project, saving a version first.
/// Refused with 409 while a conflict has no resolution.
#[utoipa::path(post, path = "/api/v1/projects/{id}/github/pull", tag = "github", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = PullBody,
    responses((status = 200, body = PullResult), (status = 409, body = texink_contracts::ErrorBody)))]
pub async fn pull(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<PullBody>,
) -> Result<Json<PullResult>, ApiError> {
    let project = syncer(&ctx, &principal, id).await?;
    let link = linked(&ctx, id).await?;
    let me = principal.user_id();
    let result = sync::pull(&ctx, &project, &link, me, &body.resolutions).await?;
    if !result.updated.is_empty() {
        files_changed(&ctx, id).await;
    }
    log(
        &ctx,
        id,
        me,
        "github.pulled",
        json!({
            "repository": format!("{}/{}", link.owner, link.repo),
            "branch": link.branch,
            "commit": result.commit,
            "files": result.updated.len(),
        }),
    )
    .await;
    Ok(Json(result))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PushBody {
    /// The commit message.
    pub message: String,
}

/// Writes the project's changes to the branch as one commit by the caller.
/// Refused with 409 (`github_behind`) when the branch has commits the
/// project has not pulled.
#[utoipa::path(post, path = "/api/v1/projects/{id}/github/push", tag = "github", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = PushBody,
    responses((status = 200, body = PushResult), (status = 409, body = texink_contracts::ErrorBody)))]
pub async fn push(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<PushBody>,
) -> Result<Json<PushResult>, ApiError> {
    syncer(&ctx, &principal, id).await?;
    let message = body.message.trim();
    if message.is_empty() {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            "write a commit message",
        ));
    }
    if message.len() > MAX_MESSAGE {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            "the commit message is too long",
        ));
    }
    let link = linked(&ctx, id).await?;
    let me = principal.user_id();
    let result = sync::push(&ctx, id, &link, me, message).await?;
    log(
        &ctx,
        id,
        me,
        "github.pushed",
        json!({
            "repository": format!("{}/{}", link.owner, link.repo),
            "branch": link.branch,
            "commit": result.commit,
            "files": result.files.len(),
            "message": message.lines().next().unwrap_or_default(),
        }),
    )
    .await;
    github_changed(&ctx, id).await;
    Ok(Json(result))
}

async fn log(ctx: &ApiContext, project: Uuid, user: Uuid, kind: &str, data: serde_json::Value) {
    if let Err(error) = ctx.db.history().log(project, Some(user), kind, data).await {
        tracing::warn!(%error, "could not record a GitHub event");
    }
}

/// Tells open editors that the GitHub state changed.
async fn github_changed(ctx: &ApiContext, project: Uuid) {
    if let Err(error) = ctx
        .db
        .comments()
        .notify(project, &json!({ "type": "github" }))
        .await
    {
        tracing::warn!(%error, "could not announce a GitHub change");
    }
}

#[derive(Deserialize)]
struct Id {
    id: i64,
}

#[derive(Deserialize)]
struct WebhookPayload {
    action: Option<String>,
    #[serde(rename = "ref")]
    git_ref: Option<String>,
    after: Option<String>,
    #[serde(default)]
    deleted: bool,
    repository: Option<Id>,
    installation: Option<Id>,
    sender: Option<Id>,
    #[serde(default)]
    repositories_removed: Vec<Id>,
}

/// The GitHub App's webhook. Verified by signature and processed once per
/// delivery.
#[utoipa::path(post, path = "/api/v1/integrations/github/webhook", tag = "github",
    responses((status = 204), (status = 401)))]
pub async fn webhook(
    State(ctx): State<ApiContext>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<StatusCode, ApiError> {
    let Some(gh) = ctx.github.as_ref() else {
        return Err(ApiError::not_found("webhook"));
    };
    let header_str = |name: &str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
    };
    if gh.webhook_secret.is_empty()
        || !verify_signature(&gh.webhook_secret, &body, header_str("x-hub-signature-256"))
    {
        return Err(ApiError::unauthenticated());
    }
    let delivery = header_str("x-github-delivery");
    if delivery.is_empty() || delivery.len() > 100 {
        return Err(ApiError::new(ErrorCode::BadRequest, "missing delivery id"));
    }
    if !headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("application/json"))
    {
        return Err(ApiError::new(ErrorCode::BadRequest, "send JSON webhooks"));
    }
    if !ctx.db.github().first_delivery("github", delivery).await? {
        return Ok(StatusCode::NO_CONTENT);
    }
    let event = header_str("x-github-event").to_owned();
    let outcome = handle_event(&ctx, &event, &body).await;
    if let Err(error) = outcome {
        // Let GitHub's redelivery run it again.
        ctx.db.github().forget_delivery("github", delivery).await?;
        return Err(error);
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn handle_event(ctx: &ApiContext, event: &str, body: &[u8]) -> Result<(), ApiError> {
    let payload: WebhookPayload = match serde_json::from_slice(body) {
        Ok(p) => p,
        Err(_) => {
            return Err(ApiError::new(
                ErrorCode::BadRequest,
                "invalid webhook payload",
            ));
        }
    };
    let mut touched = Vec::new();
    match event {
        "push" => {
            let branch = payload
                .git_ref
                .as_deref()
                .and_then(|r| r.strip_prefix("refs/heads/"));
            if let (Some(branch), Some(after), Some(repo), false) = (
                branch,
                payload.after.as_deref(),
                payload.repository.as_ref(),
                payload.deleted,
            ) {
                touched = ctx.db.github().branch_moved(repo.id, branch, after).await?;
            }
        }
        "installation" => {
            if let (Some(action), Some(inst)) =
                (payload.action.as_deref(), payload.installation.as_ref())
                && matches!(action, "deleted" | "suspend")
            {
                touched = ctx.db.github().mark_unavailable(inst.id, None).await?;
            }
        }
        "installation_repositories" => {
            if let Some(inst) = payload.installation.as_ref()
                && !payload.repositories_removed.is_empty()
            {
                let ids: Vec<i64> = payload.repositories_removed.iter().map(|r| r.id).collect();
                touched = ctx
                    .db
                    .github()
                    .mark_unavailable(inst.id, Some(&ids))
                    .await?;
            }
        }
        "github_app_authorization" => {
            if payload.action.as_deref() == Some("revoked")
                && let Some(sender) = payload.sender.as_ref()
            {
                ctx.db.github().delete_accounts_of(sender.id).await?;
            }
        }
        _ => {}
    }
    for project in touched {
        github_changed(ctx, project).await;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn return_paths_stay_inside_the_app() {
        assert_eq!(safe_return(Some("/project/abc")), "/project/abc");
        assert_eq!(safe_return(Some("//evil.example")), "/account/integrations");
        assert_eq!(
            safe_return(Some("https://evil.example")),
            "/account/integrations"
        );
        assert_eq!(safe_return(Some("/\\evil")), "/account/integrations");
        assert_eq!(safe_return(None), "/account/integrations");
        assert_eq!(
            with_query("/a", "github", "connected"),
            "/a?github=connected"
        );
        assert_eq!(
            with_query("/a?x=1", "github", "connected"),
            "/a?x=1&github=connected"
        );
    }
}
