//! Zotero (I5): connecting a Zotero account, linking a project to a
//! library or collection that syncs into a `.bib` file, refreshing it, and
//! the citation search that adds entries.
//!
//! Membership is checked on every project route. Library and collection
//! names are read back from Zotero with the person's own key, never taken
//! from the request.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::json;
use texink_contracts::{ApiError, ErrorCode, ProjectRole};
use texink_db::projects::MemberProject;
use texink_entitlements::Feature;
use texink_integrations::zotero::{Library, LibraryKind, RequestToken};
use time::OffsetDateTime;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::history::sha256_hex;
use crate::ratelimit::Bucket;
use crate::routes::files::validate_entry_name;
use crate::routes::projects::member_project;
use crate::zotero::{
    self as zsync, SyncResult, assign_keys, key_context, library_of, map_error, secret_context,
    service, user_key,
};
use crate::{ApiContext, CurrentUser};

const STATE_TTL_SECS: i64 = 900;
const DEFAULT_PATH: &str = "zotero.bib";

pub fn router() -> Router<ApiContext> {
    Router::new()
        .route("/me/zotero", get(zotero_account).delete(zotero_disconnect))
        .route("/me/zotero/connect", post(zotero_connect))
        .route("/me/zotero/libraries", get(zotero_libraries))
        .route("/me/zotero/collections", get(zotero_collections))
        .route("/integrations/zotero/callback", get(zotero_callback))
        .route(
            "/projects/{id}/zotero",
            get(zotero_link).put(zotero_put_link).delete(zotero_unlink),
        )
        .route("/projects/{id}/zotero/sync", post(zotero_sync))
        .route("/projects/{id}/zotero/search", get(zotero_search))
        .route("/projects/{id}/zotero/cite", post(zotero_cite))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ZoteroAccount {
    /// Zotero is set up on this installation.
    pub available: bool,
    pub connected: bool,
    pub username: Option<String>,
}

/// The person's Zotero connection.
#[utoipa::path(get, path = "/api/v1/me/zotero", tag = "zotero", security(("bearer" = [])),
    responses((status = 200, body = ZoteroAccount)))]
pub async fn zotero_account(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<ZoteroAccount>, ApiError> {
    if ctx.zotero.is_none() {
        return Ok(Json(ZoteroAccount {
            available: false,
            connected: false,
            username: None,
        }));
    }
    let account = ctx.db.zotero().account(principal.user_id()).await?;
    Ok(Json(ZoteroAccount {
        available: true,
        connected: account.is_some(),
        username: account.map(|a| a.username),
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ZoteroConnectBody {
    /// Where to come back to in the web app, a path such as `/project/…`.
    #[serde(default)]
    pub return_to: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ZoteroConnectUrl {
    /// Open this page on zotero.org.
    pub url: String,
}

/// Starts connecting Zotero: returns the zotero.org page to open.
#[utoipa::path(post, path = "/api/v1/me/zotero/connect", tag = "zotero", security(("bearer" = [])),
    request_body = ZoteroConnectBody,
    responses((status = 200, body = ZoteroConnectUrl), (status = 503, body = texink_contracts::ErrorBody)))]
pub async fn zotero_connect(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Json(body): Json<ZoteroConnectBody>,
) -> Result<Json<ZoteroConnectUrl>, ApiError> {
    principal.require_write()?;
    // Browser sessions only: a token cannot hand a Zotero key to itself.
    if matches!(principal.via, texink_auth::AuthMethod::Token { .. }) {
        return Err(ApiError::new(
            ErrorCode::Forbidden,
            "connect Zotero from the web app",
        ));
    }
    let z = service(&ctx)?;
    let return_to = safe_return(body.return_to.as_deref());
    let request = z
        .client
        .request_token(&z.callback_url)
        .await
        .map_err(map_error)?;
    let secret = z
        .cipher
        .encrypt_str(&secret_context(principal.user_id()), &request.secret)
        .map_err(ApiError::internal)?;
    ctx.db
        .zotero()
        .create_state(
            &sha256_hex(request.token.as_bytes()),
            principal.user_id(),
            &secret,
            &return_to,
            STATE_TTL_SECS,
        )
        .await?;
    Ok(Json(ZoteroConnectUrl {
        url: z.client.authorize_url(&request.token),
    }))
}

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
pub struct ZoteroCallbackQuery {
    pub oauth_token: Option<String>,
    pub oauth_verifier: Option<String>,
}

/// Where zotero.org sends the browser back. Not called by the web app.
#[utoipa::path(get, path = "/api/v1/integrations/zotero/callback", tag = "zotero",
    params(ZoteroCallbackQuery), responses((status = 303)))]
pub async fn zotero_callback(
    State(ctx): State<ApiContext>,
    Query(query): Query<ZoteroCallbackQuery>,
) -> Response {
    let Some(z) = ctx.zotero.as_ref() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let home = |path: &str| Redirect::to(&format!("{}{path}", z.public_url)).into_response();
    let Some(token) = query.oauth_token.as_deref().filter(|t| !t.is_empty()) else {
        return home(&with_query("/account/integrations", "zotero", "error"));
    };
    let (user_id, secret, return_to) = match ctx
        .db
        .zotero()
        .take_state(&sha256_hex(token.as_bytes()))
        .await
    {
        Ok(Some(found)) => found,
        Ok(None) => return home(&with_query("/account/integrations", "zotero", "expired")),
        Err(error) => {
            tracing::warn!(%error, "Zotero callback state lookup failed");
            return home(&with_query("/account/integrations", "zotero", "error"));
        }
    };
    // Zotero sends no verifier when the person declined.
    let Some(verifier) = query.oauth_verifier.as_deref().filter(|v| !v.is_empty()) else {
        return home(&with_query(&return_to, "zotero", "declined"));
    };
    let outcome = async {
        let secret = z
            .cipher
            .decrypt_str(&secret_context(user_id), &secret)
            .map_err(ApiError::internal)?;
        let request = RequestToken {
            token: token.to_owned(),
            secret,
        };
        let key = z
            .client
            .access_token(&request, verifier)
            .await
            .map_err(map_error)?;
        let stored = z
            .cipher
            .encrypt_str(&key_context(user_id), &key.api_key)
            .map_err(ApiError::internal)?;
        ctx.db
            .zotero()
            .save_account(user_id, key.user_id, &key.username, &stored)
            .await?;
        Ok::<_, ApiError>(())
    }
    .await;
    match outcome {
        Ok(()) => home(&with_query(&return_to, "zotero", "connected")),
        Err(error) => {
            tracing::warn!(?error, "Zotero authorization failed");
            home(&with_query(&return_to, "zotero", "error"))
        }
    }
}

/// Disconnects Zotero and deletes the key on Zotero. Projects linked with
/// it stop syncing until someone links them again.
#[utoipa::path(delete, path = "/api/v1/me/zotero", tag = "zotero", security(("bearer" = [])),
    responses((status = 204)))]
pub async fn zotero_disconnect(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<StatusCode, ApiError> {
    principal.require_write()?;
    let user = principal.user_id();
    if let (Some(z), Ok(key)) = (ctx.zotero.as_ref(), user_key(&ctx, user).await)
        && let Err(error) = z.client.revoke(&key.key).await
    {
        tracing::info!(%error, "Zotero key could not be deleted on Zotero");
    }
    ctx.db.zotero().delete_account(user).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ZoteroLibrary {
    /// `user` (the person's own library) or `group`.
    pub kind: String,
    pub id: i64,
    pub name: String,
}

/// The person's own library and the groups they belong to.
#[utoipa::path(get, path = "/api/v1/me/zotero/libraries", tag = "zotero", security(("bearer" = [])),
    responses((status = 200, body = Vec<ZoteroLibrary>)))]
pub async fn zotero_libraries(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
) -> Result<Json<Vec<ZoteroLibrary>>, ApiError> {
    Ok(Json(libraries(&ctx, principal.user_id()).await?))
}

async fn libraries(ctx: &ApiContext, user: Uuid) -> Result<Vec<ZoteroLibrary>, ApiError> {
    let z = service(ctx)?;
    let auth = user_key(ctx, user).await?;
    let groups = z
        .client
        .groups(&auth.key, auth.zotero_user_id)
        .await
        .map_err(map_error)?;
    let mut out = vec![ZoteroLibrary {
        kind: "user".into(),
        id: auth.zotero_user_id,
        name: "My Library".into(),
    }];
    out.extend(groups.into_iter().map(|g| ZoteroLibrary {
        kind: "group".into(),
        id: g.id,
        name: g.name,
    }));
    Ok(out)
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct LibraryQuery {
    /// `user` or `group`.
    pub kind: String,
    pub id: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ZoteroCollection {
    pub key: String,
    pub name: String,
    /// The parent collection's key.
    pub parent: Option<String>,
}

/// Collections of one of the person's libraries.
#[utoipa::path(get, path = "/api/v1/me/zotero/collections", tag = "zotero", security(("bearer" = [])),
    params(LibraryQuery), responses((status = 200, body = Vec<ZoteroCollection>)))]
pub async fn zotero_collections(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Query(query): Query<LibraryQuery>,
) -> Result<Json<Vec<ZoteroCollection>>, ApiError> {
    let library = reachable(&ctx, principal.user_id(), &query.kind, query.id).await?;
    let z = service(&ctx)?;
    let auth = user_key(&ctx, principal.user_id()).await?;
    let list = z
        .client
        .collections(
            &auth.key,
            Library {
                kind: LibraryKind::parse(&library.kind).unwrap_or(LibraryKind::User),
                id: library.id,
            },
        )
        .await
        .map_err(map_error)?;
    Ok(Json(
        list.into_iter()
            .map(|c| ZoteroCollection {
                key: c.key,
                name: c.name,
                parent: c.parent,
            })
            .collect(),
    ))
}

/// One of the person's libraries, as Zotero names it.
async fn reachable(
    ctx: &ApiContext,
    user: Uuid,
    kind: &str,
    id: i64,
) -> Result<ZoteroLibrary, ApiError> {
    libraries(ctx, user)
        .await?
        .into_iter()
        .find(|l| l.kind == kind && l.id == id)
        .ok_or_else(|| ApiError::new(ErrorCode::NotFound, "you cannot reach this Zotero library"))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ZoteroLinkInfo {
    pub library_kind: String,
    pub library_name: String,
    pub collection_name: Option<String>,
    /// The `.bib` file kept in sync.
    pub path: String,
    pub item_count: i32,
    #[serde(with = "time::serde::rfc3339::option")]
    pub synced_at: Option<OffsetDateTime>,
    #[serde(with = "time::serde::rfc3339")]
    pub next_sync_at: OffsetDateTime,
    /// `ok`, or `unavailable` when the key that reads it is gone.
    pub state: String,
    pub last_error: Option<String>,
    /// The caller linked it (their Zotero account feeds it).
    pub linked_by_you: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ProjectZotero {
    pub available: bool,
    pub in_plan: bool,
    /// The caller connected their Zotero account.
    pub connected: bool,
    /// The caller may link, refresh and cite.
    pub can_edit: bool,
    pub link: Option<ZoteroLinkInfo>,
}

fn editor_of(project: &MemberProject, principal: &texink_auth::Principal) -> bool {
    principal.can_write() && ProjectRole::from(project.role).can_manage_files()
}

async fn editor(
    ctx: &ApiContext,
    principal: &texink_auth::Principal,
    id: Uuid,
) -> Result<MemberProject, ApiError> {
    principal.require_write()?;
    let project = member_project(ctx, id, principal.user_id()).await?;
    if !ProjectRole::from(project.role).can_manage_files() {
        return Err(ApiError::new(
            ErrorCode::Forbidden,
            "only editors can change the Zotero bibliography",
        ));
    }
    service(ctx)?;
    texink_entitlements::resolve_for_workspace(&ctx.db, project.workspace_id)
        .await?
        .require(Feature::Zotero)?;
    Ok(project)
}

fn link_info(link: texink_db::zotero::Link, me: Uuid) -> ZoteroLinkInfo {
    ZoteroLinkInfo {
        linked_by_you: link.linked_by == Some(me),
        library_kind: link.library_kind,
        library_name: link.library_name,
        collection_name: link.collection_name,
        path: link.path,
        item_count: link.item_count,
        synced_at: link.synced_at,
        next_sync_at: link.next_sync_at,
        state: link.state,
        last_error: link.last_error,
    }
}

/// The project's Zotero link and what the caller can do with it.
#[utoipa::path(get, path = "/api/v1/projects/{id}/zotero", tag = "zotero", security(("bearer" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, body = ProjectZotero), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn zotero_link(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<ProjectZotero>, ApiError> {
    let project = member_project(&ctx, id, principal.user_id()).await?;
    let in_plan = texink_entitlements::resolve_for_workspace(&ctx.db, project.workspace_id)
        .await?
        .has(Feature::Zotero);
    let connected = ctx
        .db
        .zotero()
        .account(principal.user_id())
        .await?
        .is_some();
    let link = ctx.db.zotero().link(id).await?;
    Ok(Json(ProjectZotero {
        available: ctx.zotero.is_some(),
        in_plan,
        connected,
        can_edit: editor_of(&project, &principal),
        link: link.map(|l| link_info(l, principal.user_id())),
    }))
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ZoteroLinkBody {
    /// `user` or `group`.
    pub library_kind: String,
    pub library_id: i64,
    /// Narrow to one collection (and its items only, not sub-collections).
    #[serde(default)]
    pub collection_key: Option<String>,
    /// The `.bib` file to keep in sync; `zotero.bib` by default.
    #[serde(default)]
    pub path: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ZoteroLinked {
    pub link: ZoteroLinkInfo,
    pub sync: SyncResult,
}

/// Links the project to a library or collection (replacing an earlier
/// link) and syncs it now. The caller's Zotero account feeds it.
#[utoipa::path(put, path = "/api/v1/projects/{id}/zotero", tag = "zotero", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = ZoteroLinkBody,
    responses((status = 200, body = ZoteroLinked), (status = 403, body = texink_contracts::ErrorBody),
        (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn zotero_put_link(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<ZoteroLinkBody>,
) -> Result<Json<ZoteroLinked>, ApiError> {
    let project = editor(&ctx, &principal, id).await?;
    let me = principal.user_id();
    let path = body
        .path
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .unwrap_or(DEFAULT_PATH)
        .to_owned();
    if !path.ends_with(".bib")
        || path.len() > 200
        || path.starts_with('/')
        || path
            .split('/')
            .any(|part| validate_entry_name(part).is_err())
    {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            "the bibliography file must be a .bib path such as zotero.bib",
        ));
    }
    let library = reachable(&ctx, me, &body.library_kind, body.library_id).await?;
    let collection = match body.collection_key.as_deref().filter(|c| !c.is_empty()) {
        Some(key) => {
            let z = service(&ctx)?;
            let auth = user_key(&ctx, me).await?;
            let list = z
                .client
                .collections(
                    &auth.key,
                    Library {
                        kind: LibraryKind::parse(&library.kind).unwrap_or(LibraryKind::User),
                        id: library.id,
                    },
                )
                .await
                .map_err(map_error)?;
            Some(list.into_iter().find(|c| c.key == key).ok_or_else(|| {
                ApiError::new(
                    ErrorCode::NotFound,
                    "this collection is not in that library",
                )
            })?)
        }
        None => None,
    };
    ctx.db
        .zotero()
        .create_link(texink_db::zotero::NewLink {
            project_id: project.id,
            linked_by: me,
            library_kind: &library.kind,
            library_id: library.id,
            library_name: &library.name,
            collection_key: collection.as_ref().map(|c| c.key.as_str()),
            collection_name: collection.as_ref().map(|c| c.name.as_str()),
            path: &path,
        })
        .await?;
    log(
        &ctx,
        id,
        me,
        "zotero.linked",
        json!({ "library": library.name, "collection": collection.as_ref().map(|c| &c.name), "path": path }),
    )
    .await;
    let sync = zsync::sync(&ctx, id, true).await?;
    let link = linked(&ctx, id).await?;
    Ok(Json(ZoteroLinked {
        link: link_info(link, me),
        sync,
    }))
}

async fn linked(ctx: &ApiContext, id: Uuid) -> Result<texink_db::zotero::Link, ApiError> {
    ctx.db
        .zotero()
        .link(id)
        .await?
        .ok_or_else(|| ApiError::new(ErrorCode::NotFound, "this project is not linked to Zotero"))
}

/// Unlinks the project. The `.bib` file stays as it is.
#[utoipa::path(delete, path = "/api/v1/projects/{id}/zotero", tag = "zotero", security(("bearer" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 204), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn zotero_unlink(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    principal.require_write()?;
    let project = member_project(&ctx, id, principal.user_id()).await?;
    if !ProjectRole::from(project.role).can_manage_files() {
        return Err(ApiError::forbidden());
    }
    if !ctx.db.zotero().delete_link(id).await? {
        return Err(ApiError::new(
            ErrorCode::NotFound,
            "this project is not linked to Zotero",
        ));
    }
    log(&ctx, id, principal.user_id(), "zotero.unlinked", json!({})).await;
    zsync::announce(&ctx, id).await;
    Ok(StatusCode::NO_CONTENT)
}

/// Refreshes the `.bib` file from Zotero now.
#[utoipa::path(post, path = "/api/v1/projects/{id}/zotero/sync", tag = "zotero", security(("bearer" = [])),
    params(("id" = Uuid, Path)),
    responses((status = 200, body = SyncResult), (status = 409, body = texink_contracts::ErrorBody)))]
pub async fn zotero_sync(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<Json<SyncResult>, ApiError> {
    editor(&ctx, &principal, id).await?;
    ctx.limits
        .check(Bucket::Chat, &principal.user_id().to_string())?;
    linked(&ctx, id).await?;
    Ok(Json(zsync::sync(&ctx, id, true).await?))
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ZoteroSearchQuery {
    /// Words from the title, creators or year.
    pub q: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ZoteroItem {
    /// Zotero's item key.
    pub key: String,
    pub title: String,
    pub creators: String,
    pub year: Option<String>,
    pub item_type: String,
    /// The key it is cited with in this project, once it has one.
    pub citekey: Option<String>,
}

/// Searches the linked library (all of it, not only the collection).
#[utoipa::path(get, path = "/api/v1/projects/{id}/zotero/search", tag = "zotero", security(("bearer" = [])),
    params(("id" = Uuid, Path), ZoteroSearchQuery),
    responses((status = 200, body = Vec<ZoteroItem>)))]
pub async fn zotero_search(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Query(query): Query<ZoteroSearchQuery>,
) -> Result<Json<Vec<ZoteroItem>>, ApiError> {
    editor(&ctx, &principal, id).await?;
    ctx.limits
        .check(Bucket::Chat, &principal.user_id().to_string())?;
    let q = query.q.trim();
    if q.is_empty() || q.chars().count() > 200 {
        return Ok(Json(Vec::new()));
    }
    let link = usable(&ctx, id).await?;
    let z = service(&ctx)?;
    let owner = link.linked_by.unwrap_or_default();
    let auth = user_key(&ctx, owner).await?;
    let items = z
        .client
        .search(&auth.key, library_of(&link), q, 25)
        .await
        .map_err(map_error)?;
    let known = ctx.db.zotero().citekeys(id).await?;
    Ok(Json(
        items
            .into_iter()
            .map(|i| ZoteroItem {
                citekey: known.get(&i.key).map(|(c, _)| c.clone()),
                key: i.key,
                title: i.title,
                creators: i.creators,
                year: i.year,
                item_type: i.item_type,
            })
            .collect(),
    ))
}

async fn usable(ctx: &ApiContext, id: Uuid) -> Result<texink_db::zotero::Link, ApiError> {
    let link = linked(ctx, id).await?;
    if link.state != "ok" || link.linked_by.is_none() {
        return Err(zsync::reconnect(
            "Zotero is not reachable for this project any more; link it again.",
        ));
    }
    Ok(link)
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ZoteroCiteBody {
    /// Zotero item keys, at most 20.
    pub items: Vec<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ZoteroCited {
    /// The citation keys, in the order asked.
    pub citekeys: Vec<String>,
    /// The `.bib` file they are in.
    pub path: String,
}

/// Adds items to the project's `.bib` (they stay even outside the linked
/// collection) and returns their citation keys for a `\cite`.
#[utoipa::path(post, path = "/api/v1/projects/{id}/zotero/cite", tag = "zotero", security(("bearer" = [])),
    params(("id" = Uuid, Path)), request_body = ZoteroCiteBody,
    responses((status = 200, body = ZoteroCited), (status = 404, body = texink_contracts::ErrorBody)))]
pub async fn zotero_cite(
    State(ctx): State<ApiContext>,
    CurrentUser(principal): CurrentUser,
    Path(id): Path<Uuid>,
    Json(body): Json<ZoteroCiteBody>,
) -> Result<Json<ZoteroCited>, ApiError> {
    editor(&ctx, &principal, id).await?;
    ctx.limits
        .check(Bucket::Chat, &principal.user_id().to_string())?;
    if body.items.is_empty()
        || body.items.len() > 20
        || body
            .items
            .iter()
            .any(|k| k.is_empty() || k.len() > 16 || !k.chars().all(|c| c.is_ascii_alphanumeric()))
    {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            "pick between 1 and 20 Zotero items",
        ));
    }
    let link = usable(&ctx, id).await?;
    let z = service(&ctx)?;
    let owner = link.linked_by.unwrap_or_default();
    let auth = user_key(&ctx, owner).await?;
    let items = z
        .client
        .items_by_key(&auth.key, library_of(&link), &body.items)
        .await
        .map_err(map_error)?;
    if items.len() != {
        let mut unique = body.items.clone();
        unique.sort();
        unique.dedup();
        unique.len()
    } {
        return Err(ApiError::new(
            ErrorCode::NotFound,
            "some of these items are not in the linked Zotero library",
        ));
    }
    let known = ctx.db.zotero().citekeys(id).await?;
    let (keys, fresh) = assign_keys(&items, &known);
    ctx.db.zotero().add_citekeys(id, &fresh).await?;
    ctx.db.zotero().mark_cited(id, &body.items).await?;
    zsync::sync(&ctx, id, true).await?;
    let citekeys = body
        .items
        .iter()
        .filter_map(|k| keys.get(k).cloned())
        .collect();
    Ok(Json(ZoteroCited {
        citekeys,
        path: link.path,
    }))
}

async fn log(ctx: &ApiContext, project: Uuid, user: Uuid, kind: &str, data: serde_json::Value) {
    if let Err(error) = ctx.db.history().log(project, Some(user), kind, data).await {
        tracing::warn!(%error, "could not record a Zotero event");
    }
}
