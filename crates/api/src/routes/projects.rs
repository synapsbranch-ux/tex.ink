//! Dashboard project routes: list, create, settings, archive, trash,
//! delete, leave, transfer and move.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use texink_contracts::{ApiError, ErrorCode, ProjectRole};
use texink_db::projects::{Compiler, MemberProject, NewProject, ProjectChanges};
use time::OffsetDateTime;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::{ApiContext, CurrentUser};

pub fn router() -> Router<ApiContext> {
    Router::new()
        .route("/projects", get(list_projects).post(create_project))
        .route(
            "/projects/{id}",
            get(get_project)
                .patch(update_project)
                .delete(delete_project),
        )
        .route(
            "/projects/{id}/archive",
            post(archive_project).delete(unarchive_project),
        )
        .route(
            "/projects/{id}/trash",
            post(trash_project).delete(restore_project),
        )
        .route("/projects/{id}/leave", post(leave_project))
        .route("/projects/{id}/transfer", post(transfer_project))
        .route("/projects/{id}/move", post(move_project))
        .route("/workspaces", get(list_workspaces))
}

/// Longest project name, in bytes of UTF-8.
pub const MAX_NAME_BYTES: usize = 255;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, ToSchema, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum CompilerName {
    Pdflatex,
    Xelatex,
    Lualatex,
    Latex,
}

impl From<CompilerName> for Compiler {
    fn from(c: CompilerName) -> Self {
        match c {
            CompilerName::Pdflatex => Compiler::Pdflatex,
            CompilerName::Xelatex => Compiler::Xelatex,
            CompilerName::Lualatex => Compiler::Lualatex,
            CompilerName::Latex => Compiler::Latex,
        }
    }
}

impl From<Compiler> for CompilerName {
    fn from(c: Compiler) -> Self {
        match c {
            Compiler::Pdflatex => CompilerName::Pdflatex,
            Compiler::Xelatex => CompilerName::Xelatex,
            Compiler::Lualatex => CompilerName::Lualatex,
            Compiler::Latex => CompilerName::Latex,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct UserRef {
    pub id: Uuid,
    pub display_name: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Project {
    pub id: Uuid,
    pub name: String,
    pub workspace_id: Uuid,
    pub owner: UserRef,
    /// The caller's role on this project.
    pub role: ProjectRole,
    pub compiler: CompilerName,
    pub main_document_id: Option<Uuid>,
    pub spellcheck_language: String,
    /// Archived by the caller.
    pub archived: bool,
    /// In the caller's trash.
    pub trashed: bool,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub last_activity_at: OffsetDateTime,
    #[serde(with = "time::serde::rfc3339")]
    #[schema(value_type = String, format = DateTime)]
    pub created_at: OffsetDateTime,
}

impl From<MemberProject> for Project {
    fn from(p: MemberProject) -> Self {
        Self {
            id: p.id,
            name: p.name,
            workspace_id: p.workspace_id,
            owner: UserRef {
                id: p.owner_id,
                display_name: p.owner_name,
            },
            role: p.role.into(),
            compiler: p.compiler.into(),
            main_document_id: p.main_document_id,
            spellcheck_language: p.spellcheck_language,
            archived: p.archived_at.is_some(),
            trashed: p.trashed_at.is_some(),
            last_activity_at: p.last_activity_at,
            created_at: p.created_at,
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize, ToSchema, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum View {
    /// Active projects: not archived, not in the trash.
    #[default]
    All,
    Owned,
    Shared,
    Archived,
    Trash,
}

#[derive(Debug, Clone, Copy, Deserialize, ToSchema, Default)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    #[default]
    LastActivity,
    Name,
    Created,
    Owner,
}

#[derive(Debug, Clone, Copy, Deserialize, ToSchema, Default)]
#[serde(rename_all = "lowercase")]
pub enum Order {
    Asc,
    #[default]
    Desc,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListQuery {
    #[serde(default)]
    pub view: View,
    /// Only projects in this workspace.
    pub workspace: Option<Uuid>,
    /// Case-insensitive search in project names.
    pub q: Option<String>,
    #[serde(default)]
    pub sort: Sort,
    #[serde(default)]
    pub order: Order,
}

/// Filters and sorts the caller's projects for one dashboard view.
pub fn select(mut projects: Vec<MemberProject>, query: &ListQuery, me: Uuid) -> Vec<MemberProject> {
    let needle = query
        .q
        .as_deref()
        .map(str::trim)
        .filter(|q| !q.is_empty())
        .map(str::to_lowercase);
    projects.retain(|p| {
        let active = p.archived_at.is_none() && p.trashed_at.is_none();
        let in_view = match query.view {
            View::All => active,
            View::Owned => active && p.owner_id == me,
            View::Shared => active && p.owner_id != me,
            View::Archived => p.archived_at.is_some() && p.trashed_at.is_none(),
            View::Trash => p.trashed_at.is_some(),
        };
        in_view
            && query.workspace.is_none_or(|w| p.workspace_id == w)
            && needle
                .as_deref()
                .is_none_or(|n| p.name.to_lowercase().contains(n))
    });
    match query.sort {
        Sort::LastActivity => projects.sort_by_key(|p| p.last_activity_at),
        Sort::Created => projects.sort_by_key(|p| p.created_at),
        Sort::Name => projects.sort_by_cached_key(|p| p.name.to_lowercase()),
        Sort::Owner => projects.sort_by_cached_key(|p| p.owner_name.to_lowercase()),
    }
    if matches!(query.order, Order::Desc) {
        projects.reverse();
    }
    projects
}

pub fn validate_name(name: &str) -> Result<&str, ApiError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            "the name cannot be empty",
        ));
    }
    if name.len() > MAX_NAME_BYTES {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            format!("the name is limited to {MAX_NAME_BYTES} bytes"),
        ));
    }
    if name.chars().any(char::is_control) {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            "the name has control characters",
        ));
    }
    Ok(name)
}

/// Loads a project for a member, refusing strangers with `not_found`.
pub async fn member_project(
    ctx: &ApiContext,
    project_id: Uuid,
    user_id: Uuid,
) -> Result<MemberProject, ApiError> {
    Ok(ctx.db.projects().for_member(project_id, user_id).await?)
}

fn require_owner(project: &MemberProject) -> Result<(), ApiError> {
    if ProjectRole::from(project.role).can_manage_project() {
        Ok(())
    } else {
        Err(ApiError::new(
            ErrorCode::Forbidden,
            "only the project owner can do this",
        ))
    }
}

/// Projects the caller is a member of, for one dashboard view.
#[utoipa::path(get, path = "/api/v1/projects", tag = "projects", security(("bearer" = [])),
    params(ListQuery),
    responses((status = 200, body = Vec<Project>), (status = 401, body = texink_contracts::ErrorBody)))]
pub async fn list_projects(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<Project>>, ApiError> {
    let me = principal.user_id();
    let all = ctx.db.projects().list_for_member(me).await?;
    Ok(Json(
        select(all, &query, me)
            .into_iter()
            .map(Project::from)
            .collect(),
    ))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct CreateProject {
    pub name: String,
    #[serde(default)]
    pub compiler: Option<CompilerName>,
    /// Defaults to the caller's personal workspace.
    pub workspace_id: Option<Uuid>,
    /// Start with a `main.tex` that compiles (default). `false` creates a
    /// project with no files.
    #[serde(default)]
    pub starter: Option<bool>,
    /// Start from a gallery template (its slug, see `GET /templates`).
    /// Its compiler is used unless `compiler` is given.
    #[serde(default)]
    pub template: Option<String>,
}

/// Creates a blank project owned by the caller, with a starter `main.tex`.
#[utoipa::path(post, path = "/api/v1/projects", tag = "projects", security(("bearer" = [])),
    request_body = CreateProject,
    responses((status = 201, body = Project), (status = 400, body = texink_contracts::ErrorBody),
              (status = 402, body = texink_contracts::ErrorBody)))]
pub async fn create_project(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Json(body): Json<CreateProject>,
) -> Result<(StatusCode, Json<Project>), ApiError> {
    principal.require_write()?;
    let me = principal.user_id();
    let name = validate_name(&body.name)?;
    let workspace_id = match body.workspace_id {
        Some(id) => {
            if !ctx.db.workspaces().is_member(id, me).await? {
                return Err(ApiError::not_found("workspace"));
            }
            id
        }
        None => ctx.db.users().personal_workspace(me).await?,
    };
    let template = match body.template.as_deref() {
        Some(slug) => {
            Some(super::templates::find(slug).ok_or_else(|| ApiError::not_found("template"))?)
        }
        None => None,
    };
    let entitlements = texink_entitlements::resolve_for_workspace(&ctx.db, workspace_id).await?;
    let owned = ctx.db.projects().count_owned(me).await?;
    entitlements.check_limit(
        "projects",
        owned,
        1,
        entitlements.max_projects.map(i64::from),
    )?;

    let id = ctx
        .db
        .projects()
        .create(NewProject {
            workspace_id,
            owner_id: me,
            name,
            compiler: body
                .compiler
                .or(template.map(|t| t.compiler))
                .unwrap_or(CompilerName::Pdflatex)
                .into(),
        })
        .await?;
    super::teams::project_placed(&ctx, id, workspace_id).await;
    if let Some(template) = template {
        return create_from_template(&ctx, id, me, template).await;
    }
    if body.starter == Some(false) {
        crate::history::first_version(&ctx.db, id, me).await;
        let project = member_project(&ctx, id, me).await?;
        return Ok((StatusCode::CREATED, Json(project.into())));
    }
    // A blank project starts with a main document that compiles.
    let main_id = texink_contracts::new_id();
    let text = starter_document(name);
    let starter = [texink_db::files::TreeItem {
        id: main_id,
        path: vec!["main.tex".to_owned()],
        content: texink_db::files::TreeContent::Doc {
            update: texink_collab::text::new_document_update(main_id, &text),
            size: i64::try_from(text.len()).unwrap_or(i64::MAX),
        },
    }];
    if let Err(error) = ctx.db.files().create_tree(id, me, &starter).await {
        ctx.db.projects().delete(id).await?;
        return Err(error.into());
    }
    ctx.db
        .projects()
        .update(
            id,
            texink_db::projects::ProjectChanges {
                main_document_id: Some(Some(main_id)),
                ..Default::default()
            },
        )
        .await?;
    crate::history::first_version(&ctx.db, id, me).await;
    let project = member_project(&ctx, id, me).await?;
    Ok((StatusCode::CREATED, Json(project.into())))
}

/// Fills a new project with a template's files and sets its main document.
async fn create_from_template(
    ctx: &ApiContext,
    id: Uuid,
    me: Uuid,
    template: &super::templates::Template,
) -> Result<(StatusCode, Json<Project>), ApiError> {
    use texink_db::files::{TreeContent, TreeItem};
    let mut tree = Vec::with_capacity(template.files.len());
    for (path, data) in &template.files {
        let size = i64::try_from(data.len()).unwrap_or(i64::MAX);
        let name = path.last().map(String::as_str).unwrap_or_default();
        let id = texink_contracts::new_id();
        let content = if super::files::is_text_document(name, data) {
            let text = String::from_utf8_lossy(data);
            TreeContent::Doc {
                update: texink_collab::text::new_document_update(id, &text),
                size,
            }
        } else {
            let sha = ctx
                .storage
                .put(bytes::Bytes::from_static(data))
                .await
                .map_err(ApiError::internal)?;
            TreeContent::File {
                sha256: sha.to_string(),
                size,
            }
        };
        tree.push(TreeItem {
            id,
            path: path.clone(),
            content,
        });
    }
    let created = match ctx.db.files().create_tree(id, me, &tree).await {
        Ok(created) => created,
        Err(error) => {
            ctx.db.projects().delete(id).await?;
            return Err(error.into());
        }
    };
    if let Some((_, entry)) = created.iter().find(|(p, _)| *p == template.main) {
        ctx.db
            .projects()
            .update(
                id,
                texink_db::projects::ProjectChanges {
                    main_document_id: Some(Some(entry.id)),
                    ..Default::default()
                },
            )
            .await?;
    }
    tracing::info!(project = %id, template = %template.slug, "project created from template");
    crate::history::first_version(&ctx.db, id, me).await;
    let project = member_project(ctx, id, me).await?;
    Ok((StatusCode::CREATED, Json(project.into())))
}

/// The `main.tex` of a blank project.
fn starter_document(title: &str) -> String {
    // Braces and backslashes in the name would break the title command.
    let title: String = title
        .chars()
        .filter(|c| {
            !matches!(
                c,
                '\\' | '{' | '}' | '%' | '$' | '#' | '&' | '^' | '_' | '~'
            )
        })
        .collect();
    format!(
        "\\documentclass{{article}}\n\\usepackage[utf8]{{inputenc}}\n\n\\title{{{title}}}\n\\author{{}}\n\\date{{\\today}}\n\n\\begin{{document}}\n\n\\maketitle\n\n\\section{{Introduction}}\n\n\\end{{document}}\n"
    )
}

#[utoipa::path(get, path = "/api/v1/projects/{id}", tag = "projects", security(("bearer" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, body = Project), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn get_project(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<Project>, ApiError> {
    Ok(Json(
        member_project(&ctx, id, principal.user_id()).await?.into(),
    ))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct UpdateProject {
    pub name: Option<String>,
    pub compiler: Option<CompilerName>,
    /// Language code of the spellchecker, such as `en` or `fr`.
    pub spellcheck_language: Option<String>,
    /// The document compiled as the project's root. Must be a document of
    /// this project.
    pub main_document_id: Option<Uuid>,
}

/// Renames the project or changes its settings. Owner only.
#[utoipa::path(patch, path = "/api/v1/projects/{id}", tag = "projects", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = UpdateProject,
    responses((status = 200, body = Project), (status = 403, body = texink_contracts::ErrorBody),
              (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn update_project(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<UpdateProject>,
) -> Result<Json<Project>, ApiError> {
    principal.require_write()?;
    let me = principal.user_id();
    let project = member_project(&ctx, id, me).await?;
    require_owner(&project)?;
    let name = body.name.as_deref().map(validate_name).transpose()?;
    let language = body.spellcheck_language.as_deref().map(str::trim);
    if let Some(lang) = language
        && !SPELLCHECK_LANGUAGES.contains(&lang)
    {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            format!(
                "spellcheck language must be one of {}",
                SPELLCHECK_LANGUAGES.join(", ")
            ),
        ));
    }
    if let Some(doc) = body.main_document_id {
        let entry = ctx.db.files().get(id, doc).await?;
        if entry.kind != texink_db::files::EntryKind::Doc {
            return Err(ApiError::new(
                ErrorCode::BadRequest,
                "the main document must be a text document",
            ));
        }
    }
    ctx.db
        .projects()
        .update(
            id,
            ProjectChanges {
                name,
                compiler: body.compiler.map(Into::into),
                spellcheck_language: language,
                main_document_id: body.main_document_id.map(Some),
            },
        )
        .await?;
    Ok(Json(member_project(&ctx, id, me).await?.into()))
}

/// Dictionaries shipped with the editor. `none` turns spellcheck off.
pub const SPELLCHECK_LANGUAGES: [&str; 3] = ["en", "fr", "none"];

macro_rules! member_state_route {
    ($name:ident, $method:ident, $path:literal, $setter:ident, $value:expr, $doc:literal) => {
        #[doc = $doc]
        #[utoipa::path($method, path = $path, tag = "projects", security(("bearer" = [])),
            params(("id" = Uuid, Path)),
            responses((status = 200, body = Project), (status = 404, body = texink_contracts::ErrorBody)))]
        pub async fn $name(
            State(ctx): State<ApiContext>,
            CurrentUser(principal): CurrentUser,
            Path(id): Path<Uuid>,
        ) -> Result<Json<Project>, ApiError> {
            principal.require_write()?;
            let me = principal.user_id();
            member_project(&ctx, id, me).await?;
            ctx.db.projects().$setter(id, me, $value).await?;
            Ok(Json(member_project(&ctx, id, me).await?.into()))
        }
    };
}

member_state_route!(
    archive_project,
    post,
    "/api/v1/projects/{id}/archive",
    set_archived,
    true,
    "Archives the project for the caller."
);
member_state_route!(
    unarchive_project,
    delete,
    "/api/v1/projects/{id}/archive",
    set_archived,
    false,
    "Takes the project out of the caller's archive."
);
member_state_route!(
    trash_project,
    post,
    "/api/v1/projects/{id}/trash",
    set_trashed,
    true,
    "Moves the project to the caller's trash."
);
member_state_route!(
    restore_project,
    delete,
    "/api/v1/projects/{id}/trash",
    set_trashed,
    false,
    "Restores the project from the caller's trash."
);

/// Deletes the project for everyone. Owner only, and only once the owner
/// has moved it to the trash.
#[utoipa::path(delete, path = "/api/v1/projects/{id}", tag = "projects", security(("bearer" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 204), (status = 403, body = texink_contracts::ErrorBody),
              (status = 409, body = texink_contracts::ErrorBody)))]
pub async fn delete_project(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    principal.require_write()?;
    let project = member_project(&ctx, id, principal.user_id()).await?;
    require_owner(&project)?;
    if project.trashed_at.is_none() {
        return Err(ApiError::new(
            ErrorCode::Conflict,
            "move the project to the trash before deleting it",
        ));
    }
    let outputs = ctx.db.compiles().stored_outputs(&[id]).await?;
    ctx.db.projects().delete(id).await?;
    crate::delete_outputs(&ctx, outputs).await;
    tracing::info!(project = %id, user = %principal.user_id(), "project deleted");
    Ok(StatusCode::NO_CONTENT)
}

/// Leaves a project shared with the caller. The owner cannot leave; they
/// transfer or delete instead.
#[utoipa::path(post, path = "/api/v1/projects/{id}/leave", tag = "projects", security(("bearer" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 204), (status = 409, body = texink_contracts::ErrorBody)))]
pub async fn leave_project(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    principal.require_write()?;
    let me = principal.user_id();
    let project = member_project(&ctx, id, me).await?;
    if ProjectRole::from(project.role) == ProjectRole::Owner {
        return Err(ApiError::new(
            ErrorCode::Conflict,
            "the owner cannot leave; transfer the project or delete it",
        ));
    }
    ctx.db.projects().remove_member(id, me).await?;
    if let Err(error) = ctx
        .db
        .sharing()
        .record(texink_db::sharing::NewEvent {
            project_id: id,
            actor_id: Some(me),
            action: "left",
            subject_user_id: Some(me),
            ..Default::default()
        })
        .await
    {
        tracing::error!(%error, "could not record a sharing event");
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct TransferProject {
    /// An existing member who becomes the owner.
    pub user_id: Uuid,
}

/// Transfers ownership to another member. The caller stays as an editor.
#[utoipa::path(post, path = "/api/v1/projects/{id}/transfer", tag = "projects",
    security(("bearer" = [])), params(("id" = Uuid, Path)), request_body = TransferProject,
    responses((status = 200, body = Project), (status = 403, body = texink_contracts::ErrorBody),
              (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn transfer_project(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<TransferProject>,
) -> Result<Json<Project>, ApiError> {
    principal.require_write()?;
    let me = principal.user_id();
    let project = member_project(&ctx, id, me).await?;
    require_owner(&project)?;
    if body.user_id == me {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            "you already own this project",
        ));
    }
    ctx.db.projects().transfer(id, me, body.user_id).await?;
    if let Err(error) = ctx
        .db
        .sharing()
        .record(texink_db::sharing::NewEvent {
            project_id: id,
            actor_id: Some(me),
            action: "transferred",
            subject_user_id: Some(body.user_id),
            role: Some(texink_db::projects::DbRole::Owner),
            ..Default::default()
        })
        .await
    {
        tracing::error!(%error, "could not record a sharing event");
    }
    crate::notify::send(
        &ctx,
        crate::notify::Notice {
            to: body.user_id,
            kind: texink_db::notifications::Kind::Transfer,
            project_id: Some(id),
            actor_id: me,
            title: format!(
                "{} made you the owner of “{}”",
                principal.user.display_name, project.name
            ),
            body: "",
            url: format!("/project/{id}"),
        },
    )
    .await;
    Ok(Json(member_project(&ctx, id, me).await?.into()))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct MoveProject {
    pub workspace_id: Uuid,
}

/// Moves the project to another workspace the owner belongs to.
#[utoipa::path(post, path = "/api/v1/projects/{id}/move", tag = "projects",
    security(("bearer" = [])), params(("id" = Uuid, Path)), request_body = MoveProject,
    responses((status = 200, body = Project), (status = 403, body = texink_contracts::ErrorBody),
              (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn move_project(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<MoveProject>,
) -> Result<Json<Project>, ApiError> {
    principal.require_write()?;
    let me = principal.user_id();
    let project = member_project(&ctx, id, me).await?;
    require_owner(&project)?;
    if !ctx.db.workspaces().is_member(body.workspace_id, me).await? {
        return Err(ApiError::not_found("workspace"));
    }
    ctx.db
        .projects()
        .move_to_workspace(id, body.workspace_id)
        .await?;
    super::teams::project_placed(&ctx, id, body.workspace_id).await;
    Ok(Json(member_project(&ctx, id, me).await?.into()))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Workspace {
    pub id: Uuid,
    pub name: String,
    pub personal: bool,
    /// The caller administers this workspace.
    pub admin: bool,
}

/// Workspaces the caller can place projects in, for the dashboard filter.
#[utoipa::path(get, path = "/api/v1/workspaces", tag = "projects", security(("bearer" = [])),
    responses((status = 200, body = Vec<Workspace>)))]
pub async fn list_workspaces(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<Vec<Workspace>>, ApiError> {
    let list = ctx.db.workspaces().for_user(principal.user_id()).await?;
    Ok(Json(
        list.into_iter()
            .map(|w| Workspace {
                id: w.id,
                name: w.name,
                personal: w.personal,
                admin: w.admin,
            })
            .collect(),
    ))
}
