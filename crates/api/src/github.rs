//! GitHub sync (I4): the three-way comparison between the project, the
//! commit it was last synced with (the base) and the branch on GitHub, and
//! the pull and push built on it.
//!
//! For each path, with `L` the project's content, `B` the base and `R` the
//! branch (Git blob ids, absent when the path does not exist):
//!
//! - `L == R`: in sync.
//! - `L == B`: only GitHub changed it; a pull takes it.
//! - `R == B`: only the project changed it; a push sends it.
//! - otherwise both changed it: a conflict, resolved file by file by
//!   keeping the project's version or taking GitHub's. Nothing is
//!   overwritten without that choice.
//!
//! A push needs the branch to still be at the base commit, so it never
//! replaces commits it has not seen; a pull saves a version of the project
//! first.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::{Deserialize, Serialize};
use texink_contracts::{ApiError, ErrorCode};
use texink_db::Db;
use texink_db::files::NewEntry;
use texink_db::github::{BaseFile, Link};
use texink_db::history::{VersionContent, VersionKind};
use texink_integrations::crypto::TokenCipher;
use texink_integrations::github::{
    Author, GitHub, GitHubError, GitHubUser, MAX_FILE_BYTES, TreeChange, TreeEntry, git_blob_sha,
    noreply_email,
};
use texink_storage::{BlobHash, Storage};
use time::OffsetDateTime;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::routes::files::{MAX_DOC_BYTES, is_text_document, validate_entry_name};
use crate::{ApiContext, history};

/// Origin of the document updates a pull writes.
pub const PULL_ORIGIN: &str = "github-pull";
/// Longest a pull or push may hold the project.
const LEASE_SECS: i64 = 600;
const REGULAR: &str = "100644";
const EXECUTABLE: &str = "100755";

/// GitHub settings the API needs.
#[derive(Clone, Debug)]
pub struct GitHubService {
    pub client: GitHub,
    pub cipher: TokenCipher,
    pub webhook_secret: String,
    /// `<public_url>/api/v1/integrations/github/callback`.
    pub callback_url: String,
    /// The web app's origin, where the callback sends people back.
    pub public_url: String,
}

/// The GitHub service, or a clear refusal when this installation has none.
pub(crate) fn service(ctx: &ApiContext) -> Result<&GitHubService, ApiError> {
    ctx.github.as_ref().ok_or_else(|| {
        ApiError::new(
            ErrorCode::Unavailable,
            "GitHub is not set up on this installation",
        )
    })
}

/// Refusal that asks the person to connect GitHub (again).
pub(crate) fn reconnect(message: &str) -> ApiError {
    ApiError::limit(ErrorCode::Forbidden, "github_authorization", message)
}

pub(crate) fn map_error(error: GitHubError) -> ApiError {
    match error.status() {
        Some(401) => {
            reconnect("GitHub no longer accepts your authorization. Connect GitHub again.")
        }
        Some(403) => ApiError::new(
            ErrorCode::Forbidden,
            "GitHub refused: you or the TexInk app lack access to this repository",
        ),
        Some(404) => ApiError::new(
            ErrorCode::NotFound,
            "GitHub cannot find this repository or branch, or the TexInk app is not installed on it",
        ),
        Some(409) => ApiError::new(
            ErrorCode::Conflict,
            "the repository is empty: add a first commit on GitHub, such as a README, then try again",
        ),
        Some(422) => ApiError::new(
            ErrorCode::Conflict,
            "GitHub refused the change because the branch moved; pull first",
        ),
        _ => match error {
            GitHubError::Authorization(_) => {
                reconnect("GitHub refused the authorization. Connect GitHub again.")
            }
            GitHubError::Decode(message) if message.contains("too many files") => {
                ApiError::new(ErrorCode::PayloadTooLarge, message)
            }
            other => {
                tracing::warn!(error = %other, "GitHub request failed");
                ApiError::new(
                    ErrorCode::Unavailable,
                    "GitHub could not be reached; try again",
                )
            }
        },
    }
}

/// The person's GitHub identity and a valid token, refreshed when it is
/// about to expire.
pub(crate) struct UserToken {
    pub token: String,
    pub user: GitHubUser,
}

impl std::fmt::Debug for UserToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UserToken")
            .field("login", &self.user.login)
            .finish_non_exhaustive()
    }
}

pub(crate) fn access_context(user_id: Uuid) -> String {
    format!("github:access:{user_id}")
}

pub(crate) fn refresh_context(user_id: Uuid) -> String {
    format!("github:refresh:{user_id}")
}

/// Stores tokens from an exchange or a refresh, encrypted.
pub(crate) async fn store_tokens(
    db: &Db,
    gh: &GitHubService,
    user_id: Uuid,
    user: &GitHubUser,
    tokens: &texink_integrations::github::UserTokens,
) -> Result<(), ApiError> {
    let access = gh
        .cipher
        .encrypt_str(&access_context(user_id), &tokens.access_token)
        .map_err(ApiError::internal)?;
    let refresh = match &tokens.refresh_token {
        Some(t) => Some(
            gh.cipher
                .encrypt_str(&refresh_context(user_id), t)
                .map_err(ApiError::internal)?,
        ),
        None => None,
    };
    db.github()
        .save_account(texink_db::github::NewAccount {
            user_id,
            github_id: user.id,
            login: &user.login,
            name: user.name.as_deref(),
            access_token: &access,
            access_expires_at: tokens.access_expires_at,
            refresh_token: refresh.as_deref(),
            refresh_expires_at: tokens.refresh_expires_at,
        })
        .await?;
    Ok(())
}

pub(crate) async fn user_token(ctx: &ApiContext, user_id: Uuid) -> Result<UserToken, ApiError> {
    let gh = service(ctx)?;
    let Some(account) = ctx.db.github().account(user_id).await? else {
        return Err(reconnect("Connect your GitHub account first."));
    };
    let user = GitHubUser {
        id: account.github_id,
        login: account.login.clone(),
        name: account.name.clone(),
    };
    let now = OffsetDateTime::now_utc();
    let fresh = account
        .access_expires_at
        .is_none_or(|at| at > now + time::Duration::seconds(60));
    if fresh {
        let token = gh
            .cipher
            .decrypt_str(&access_context(user_id), &account.access_token)
            .map_err(|_| reconnect("Connect GitHub again."))?;
        return Ok(UserToken { token, user });
    }
    let refresh = account
        .refresh_token
        .as_deref()
        .filter(|_| account.refresh_expires_at.is_none_or(|at| at > now))
        .and_then(|t| gh.cipher.decrypt_str(&refresh_context(user_id), t).ok());
    let Some(refresh) = refresh else {
        ctx.db.github().delete_account(user_id).await?;
        return Err(reconnect(
            "Your GitHub authorization expired. Connect GitHub again.",
        ));
    };
    match gh.client.refresh(&refresh).await {
        Ok(tokens) => {
            store_tokens(&ctx.db, gh, user_id, &user, &tokens).await?;
            Ok(UserToken {
                token: tokens.access_token,
                user,
            })
        }
        Err(GitHubError::Authorization(_)) => {
            ctx.db.github().delete_account(user_id).await?;
            Err(reconnect(
                "Your GitHub authorization expired. Connect GitHub again.",
            ))
        }
        Err(other) => Err(map_error(other)),
    }
}

/// What a path's content is, on one side.
#[derive(Debug, Clone)]
pub(crate) enum LocalContent {
    Text {
        entry_id: Uuid,
        body: String,
    },
    Blob {
        entry_id: Uuid,
        sha256: String,
        size: i64,
    },
}

#[derive(Debug, Clone)]
pub(crate) struct LocalFile {
    pub git_sha: String,
    pub content: LocalContent,
}

/// The project as Git sees it: path to Git blob id and content.
pub(crate) async fn local_files(
    db: &Db,
    storage: &Storage,
    project_id: Uuid,
) -> Result<BTreeMap<String, LocalFile>, ApiError> {
    let (entries, _) = history::current(db, project_id).await?;
    let wanted: Vec<String> = entries
        .iter()
        .filter_map(|e| match &e.content {
            VersionContent::Blob { sha256 } => Some(sha256.clone()),
            VersionContent::Text { .. } => None,
        })
        .collect();
    let mut known = db.github().git_blob_ids(&wanted).await?;
    let mut out = BTreeMap::new();
    for entry in entries {
        let file = match entry.content {
            VersionContent::Text { body, .. } => LocalFile {
                git_sha: git_blob_sha(body.as_bytes()),
                content: LocalContent::Text {
                    entry_id: entry.entry_id,
                    body,
                },
            },
            VersionContent::Blob { sha256 } => {
                let git_sha = match known.get(&sha256) {
                    Some(g) => g.clone(),
                    None => {
                        let hash = BlobHash::parse(&sha256).map_err(ApiError::internal)?;
                        let data = storage.get(&hash).await.map_err(ApiError::internal)?;
                        let g = git_blob_sha(&data);
                        db.github().save_git_blob_id(&sha256, &g).await?;
                        known.insert(sha256.clone(), g.clone());
                        g
                    }
                };
                LocalFile {
                    git_sha,
                    content: LocalContent::Blob {
                        entry_id: entry.entry_id,
                        sha256,
                        size: entry.size,
                    },
                }
            }
        };
        out.insert(entry.path, file);
    }
    Ok(out)
}

/// The branch on GitHub.
#[derive(Debug, Clone)]
pub(crate) struct Remote {
    pub head: String,
    pub tree: String,
    /// Blobs TexInk syncs.
    pub files: BTreeMap<String, BaseFile>,
    /// Paths TexInk leaves alone (links, submodules, too large, bad names).
    pub skipped: Vec<String>,
}

pub(crate) async fn remote(gh: &GitHub, token: &str, link: &Link) -> Result<Remote, ApiError> {
    let head = gh
        .head(token, &link.owner, &link.repo, &link.branch)
        .await
        .map_err(map_error)?;
    let tree = gh
        .commit_tree(token, &link.owner, &link.repo, &head)
        .await
        .map_err(map_error)?;
    let entries = gh
        .tree(token, &link.owner, &link.repo, &tree)
        .await
        .map_err(map_error)?;
    let (files, skipped) = split_tree(entries);
    Ok(Remote {
        head,
        tree,
        files,
        skipped,
    })
}

/// Keeps the blobs TexInk can hold as project files.
pub(crate) fn split_tree(entries: Vec<TreeEntry>) -> (BTreeMap<String, BaseFile>, Vec<String>) {
    let mut files = BTreeMap::new();
    let mut skipped = Vec::new();
    for entry in entries {
        if entry.kind == "tree" {
            continue;
        }
        let syncable = entry.kind == "blob"
            && (entry.mode == REGULAR || entry.mode == EXECUTABLE)
            && entry.size.is_none_or(|s| s <= MAX_FILE_BYTES as u64)
            && valid_path(&entry.path);
        if syncable {
            files.insert(
                entry.path,
                BaseFile {
                    git_sha: entry.sha,
                    mode: entry.mode,
                },
            );
        } else {
            skipped.push(entry.path);
        }
    }
    (files, skipped)
}

pub(crate) fn valid_path(path: &str) -> bool {
    path.split('/')
        .all(|part| validate_entry_name(part).is_ok())
        && !path.split('/').any(|p| p == ".git")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum ChangeKind {
    Added,
    Modified,
    Deleted,
}

/// Which way a change goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    /// Changed in the project: a push sends it.
    Push,
    /// Changed on GitHub: a pull takes it.
    Pull,
    /// Changed on both sides.
    Conflict,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Change {
    pub path: String,
    pub direction: Direction,
    /// What happened in the project since the base, if anything.
    pub local: Option<ChangeKind>,
    /// What happened on GitHub since the base, if anything.
    pub remote: Option<ChangeKind>,
}

fn kind(base: Option<&str>, side: Option<&str>) -> Option<ChangeKind> {
    match (base, side) {
        (None, None) => None,
        (None, Some(_)) => Some(ChangeKind::Added),
        (Some(_), None) => Some(ChangeKind::Deleted),
        (Some(b), Some(s)) if b == s => None,
        (Some(_), Some(_)) => Some(ChangeKind::Modified),
    }
}

/// The three-way comparison of every path.
pub(crate) fn compare(
    local: &BTreeMap<String, String>,
    base: &HashMap<String, BaseFile>,
    remote: &BTreeMap<String, BaseFile>,
) -> Vec<Change> {
    let paths: BTreeSet<&String> = local
        .keys()
        .chain(base.keys())
        .chain(remote.keys())
        .collect();
    let mut out = Vec::new();
    for path in paths {
        let l = local.get(path).map(String::as_str);
        let b = base.get(path).map(|f| f.git_sha.as_str());
        let r = remote.get(path).map(|f| f.git_sha.as_str());
        if l == r {
            continue;
        }
        let direction = if l == b {
            Direction::Pull
        } else if r == b {
            Direction::Push
        } else {
            Direction::Conflict
        };
        out.push(Change {
            path: path.clone(),
            direction,
            local: kind(b, l),
            remote: kind(b, r),
        });
    }
    out
}

/// Takes the link for one pull or push, and gives it back when dropped
/// through [`Lease::release`].
pub(crate) struct Lease<'a> {
    db: &'a Db,
    project_id: Uuid,
}

impl<'a> Lease<'a> {
    pub async fn take(db: &'a Db, project_id: Uuid) -> Result<Self, ApiError> {
        if db.github().lease(project_id, LEASE_SECS).await? {
            Ok(Self { db, project_id })
        } else {
            Err(ApiError::new(
                ErrorCode::Conflict,
                "another pull or push of this project is running",
            ))
        }
    }

    pub async fn release(self) {
        if let Err(error) = self.db.github().release(self.project_id).await {
            tracing::warn!(%error, "could not release the GitHub sync lease");
        }
    }
}

/// How a conflict is settled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Resolution {
    /// Keep the project's version; it is pushed later.
    Mine,
    /// Take GitHub's version.
    Theirs,
}

#[derive(Debug, Default, Serialize, ToSchema)]
pub struct PullResult {
    /// The commit the project is now synced with.
    pub commit: String,
    /// Paths changed in the project.
    pub updated: Vec<String>,
    /// Conflicts where the project's version was kept.
    pub kept: Vec<String>,
    /// Paths on GitHub that TexInk does not sync.
    pub skipped: Vec<String>,
    /// Number of the version saved before the pull, if one was needed.
    pub version: Option<i32>,
}

/// Brings GitHub's changes into the project.
pub(crate) async fn pull(
    ctx: &ApiContext,
    project: &texink_db::projects::MemberProject,
    link: &Link,
    me: Uuid,
    resolutions: &HashMap<String, Resolution>,
) -> Result<PullResult, ApiError> {
    let gh = service(ctx)?;
    let auth = user_token(ctx, me).await?;
    let lease = Lease::take(&ctx.db, project.id).await?;
    let result = pull_locked(ctx, gh, &auth, project, link, me, resolutions).await;
    lease.release().await;
    result
}

async fn pull_locked(
    ctx: &ApiContext,
    gh: &GitHubService,
    auth: &UserToken,
    project: &texink_db::projects::MemberProject,
    link: &Link,
    me: Uuid,
    resolutions: &HashMap<String, Resolution>,
) -> Result<PullResult, ApiError> {
    let remote = remote(&gh.client, &auth.token, link).await?;
    let base = ctx.db.github().base(project.id).await?;
    let local = local_files(&ctx.db, &ctx.storage, project.id).await?;
    let shas: BTreeMap<String, String> = local
        .iter()
        .map(|(p, f)| (p.clone(), f.git_sha.clone()))
        .collect();
    let changes = compare(&shas, &base, &remote.files);

    let unresolved: Vec<&str> = changes
        .iter()
        .filter(|c| c.direction == Direction::Conflict && !resolutions.contains_key(&c.path))
        .map(|c| c.path.as_str())
        .collect();
    if !unresolved.is_empty() {
        return Err(ApiError::new(
            ErrorCode::Conflict,
            format!(
                "choose a version for each conflicting file first: {}",
                unresolved.join(", ")
            ),
        ));
    }

    let mut out = PullResult {
        commit: remote.head.clone(),
        skipped: remote.skipped.clone(),
        ..PullResult::default()
    };
    // What to write: GitHub's side of every pulled change and of conflicts
    // settled for GitHub.
    let mut take: Vec<&Change> = Vec::new();
    for change in &changes {
        match change.direction {
            Direction::Pull => take.push(change),
            Direction::Conflict => match resolutions.get(&change.path) {
                Some(Resolution::Theirs) => take.push(change),
                _ => out.kept.push(change.path.clone()),
            },
            Direction::Push => {}
        }
    }

    if !take.is_empty() {
        // Fetch everything before touching the project.
        let mut incoming: Vec<(&str, Option<Vec<u8>>)> = Vec::with_capacity(take.len());
        let mut adding: i64 = 0;
        for change in &take {
            match remote.files.get(&change.path) {
                Some(file) => {
                    let data = gh
                        .client
                        .blob(&auth.token, &link.owner, &link.repo, &file.git_sha)
                        .await
                        .map_err(map_error)?;
                    if data.len() > MAX_FILE_BYTES {
                        out.skipped.push(change.path.clone());
                        continue;
                    }
                    adding += data.len() as i64;
                    incoming.push((change.path.as_str(), Some(data)));
                }
                None => incoming.push((change.path.as_str(), None)),
            }
        }
        let ent = texink_entitlements::resolve_for_workspace(&ctx.db, project.workspace_id).await?;
        let used = ctx.db.files().workspace_usage(project.workspace_id).await?;
        ent.check_limit("storage", used, adding, Some(ent.storage_bytes))?;

        let label = format!("Before pull from {}/{}", link.owner, link.repo);
        if let Some(v) = history::save(
            &ctx.db,
            project.id,
            VersionKind::Pull,
            Some(&label),
            Some(me),
            false,
        )
        .await?
        {
            out.version = Some(v.number);
        }
        ctx.db.history().note_edit(project.id, &[me]).await?;

        for (path, data) in incoming {
            write_path(
                ctx,
                project.id,
                path,
                local.get(path),
                data,
                me,
                PULL_ORIGIN,
            )
            .await?;
            out.updated.push(path.to_owned());
        }
    }

    // The new base is the branch as pulled (minus what was skipped for size).
    let files: Vec<(String, BaseFile)> = remote
        .files
        .iter()
        .filter(|(p, _)| !out.skipped.contains(p))
        .map(|(p, f)| (p.clone(), f.clone()))
        .collect();
    ctx.db
        .github()
        .record_sync(project.id, &remote.head, &files, false)
        .await?;
    Ok(out)
}

/// Writes content of a path into the project (GitHub's on a pull, a
/// Zotero export on a sync), or removes it.
pub(crate) async fn write_path(
    ctx: &ApiContext,
    project_id: Uuid,
    path: &str,
    existing: Option<&LocalFile>,
    data: Option<Vec<u8>>,
    by: Uuid,
    origin: &str,
) -> Result<(), ApiError> {
    let db = &ctx.db;
    let Some(data) = data else {
        if let Some(file) = existing {
            let id = match &file.content {
                LocalContent::Text { entry_id, .. } | LocalContent::Blob { entry_id, .. } => {
                    *entry_id
                }
            };
            db.files().delete(project_id, id).await?;
        }
        return Ok(());
    };
    let name = path.rsplit('/').next().unwrap_or(path);
    let as_text = match existing {
        Some(LocalFile {
            content: LocalContent::Text { .. },
            ..
        }) => {
            data.len() <= MAX_DOC_BYTES && std::str::from_utf8(&data).is_ok() && !data.contains(&0)
        }
        Some(_) => false,
        None => is_text_document(name, &data),
    };
    match (existing, as_text) {
        (
            Some(LocalFile {
                content: LocalContent::Text { entry_id, body },
                ..
            }),
            true,
        ) => {
            let target = String::from_utf8_lossy(&data).into_owned();
            let (doc, _) = texink_collab::load_project_doc(db, project_id).await?;
            let applied = texink_collab::live::apply(&doc, *entry_id, body, &target, false);
            if !applied.updates.is_empty() {
                db.collab()
                    .append(project_id, &applied.updates, origin)
                    .await?;
            }
        }
        (
            Some(LocalFile {
                content: LocalContent::Blob { entry_id, .. },
                ..
            }),
            false,
        ) => {
            let hash = ctx
                .storage
                .put(data.clone().into())
                .await
                .map_err(ApiError::internal)?;
            db.files()
                .replace_blob(project_id, *entry_id, hash.as_str(), data.len() as i64)
                .await?;
            db.github()
                .save_git_blob_id(hash.as_str(), &git_blob_sha(&data))
                .await?;
        }
        (existing, as_text) => {
            // New path, or the kind changed (text became binary or back).
            if let Some(file) = existing {
                let id = match &file.content {
                    LocalContent::Text { entry_id, .. } | LocalContent::Blob { entry_id, .. } => {
                        *entry_id
                    }
                };
                db.files().delete(project_id, id).await?;
            }
            let parent = history::ensure_folders(db, project_id, path, by).await?;
            let id = texink_contracts::new_id();
            if as_text {
                let text = String::from_utf8_lossy(&data).into_owned();
                let update = texink_collab::text::new_document_update(id, &text);
                db.files()
                    .create(
                        id,
                        project_id,
                        parent,
                        name,
                        by,
                        NewEntry::Doc {
                            update: &update,
                            size: text.len() as i64,
                        },
                    )
                    .await?;
            } else {
                let hash = ctx
                    .storage
                    .put(data.clone().into())
                    .await
                    .map_err(ApiError::internal)?;
                db.github()
                    .save_git_blob_id(hash.as_str(), &git_blob_sha(&data))
                    .await?;
                db.files()
                    .create(
                        id,
                        project_id,
                        parent,
                        name,
                        by,
                        NewEntry::File {
                            sha256: hash.as_str(),
                            size: data.len() as i64,
                        },
                    )
                    .await?;
            }
        }
    }
    Ok(())
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PushResult {
    /// The new commit on the branch.
    pub commit: String,
    /// Paths written or deleted by the commit.
    pub files: Vec<String>,
    /// Files too large for GitHub, left out of the commit.
    pub skipped: Vec<String>,
}

/// Writes the project's changes to the branch as one commit.
pub(crate) async fn push(
    ctx: &ApiContext,
    project_id: Uuid,
    link: &Link,
    me: Uuid,
    message: &str,
) -> Result<PushResult, ApiError> {
    let gh = service(ctx)?;
    let auth = user_token(ctx, me).await?;
    let lease = Lease::take(&ctx.db, project_id).await?;
    let result = push_locked(ctx, gh, &auth, project_id, link, message).await;
    lease.release().await;
    result
}

async fn push_locked(
    ctx: &ApiContext,
    gh: &GitHubService,
    auth: &UserToken,
    project_id: Uuid,
    link: &Link,
    message: &str,
) -> Result<PushResult, ApiError> {
    let remote = remote(&gh.client, &auth.token, link).await?;
    if link.base_commit.as_deref() != Some(remote.head.as_str()) {
        return Err(ApiError::limit(
            ErrorCode::Conflict,
            "github_behind",
            "the branch has commits the project does not have yet; pull first",
        ));
    }
    let base = ctx.db.github().base(project_id).await?;
    let local = local_files(&ctx.db, &ctx.storage, project_id).await?;
    let shas: BTreeMap<String, String> = local
        .iter()
        .map(|(p, f)| (p.clone(), f.git_sha.clone()))
        .collect();
    let changes = compare(&shas, &base, &remote.files);

    let mut tree = Vec::new();
    let mut files = Vec::new();
    let mut skipped = Vec::new();
    for change in &changes {
        // With the branch at the base, every change is the project's.
        let Some(file) = local.get(&change.path) else {
            tree.push(TreeChange {
                path: change.path.clone(),
                mode: base
                    .get(&change.path)
                    .map_or_else(|| REGULAR.to_owned(), |f| f.mode.clone()),
                kind: "blob",
                sha: None,
            });
            files.push(change.path.clone());
            continue;
        };
        let data: Vec<u8> = match &file.content {
            LocalContent::Text { body, .. } => body.clone().into_bytes(),
            LocalContent::Blob { sha256, size, .. } => {
                if *size as usize > MAX_FILE_BYTES {
                    skipped.push(change.path.clone());
                    continue;
                }
                let hash = BlobHash::parse(sha256).map_err(ApiError::internal)?;
                ctx.storage
                    .get(&hash)
                    .await
                    .map_err(ApiError::internal)?
                    .to_vec()
            }
        };
        let sha = gh
            .client
            .create_blob(&auth.token, &link.owner, &link.repo, &data)
            .await
            .map_err(map_error)?;
        tree.push(TreeChange {
            path: change.path.clone(),
            mode: base
                .get(&change.path)
                .map_or_else(|| REGULAR.to_owned(), |f| f.mode.clone()),
            kind: "blob",
            sha: Some(sha),
        });
        files.push(change.path.clone());
    }
    if tree.is_empty() {
        return Err(ApiError::new(
            ErrorCode::BadRequest,
            "nothing to push: the project matches the branch",
        ));
    }
    let new_tree = gh
        .client
        .create_tree(&auth.token, &link.owner, &link.repo, &remote.tree, &tree)
        .await
        .map_err(map_error)?;
    let author = Author {
        name: auth
            .user
            .name
            .clone()
            .unwrap_or_else(|| auth.user.login.clone()),
        email: noreply_email(&auth.user),
    };
    let commit = gh
        .client
        .create_commit(
            &auth.token,
            &link.owner,
            &link.repo,
            message,
            &new_tree,
            &remote.head,
            &author,
        )
        .await
        .map_err(map_error)?;
    gh.client
        .update_branch(&auth.token, &link.owner, &link.repo, &link.branch, &commit)
        .await
        .map_err(map_error)?;

    // The new base: the old one with the pushed paths replaced.
    let mut next: HashMap<String, BaseFile> = remote.files.into_iter().collect();
    for change in &tree {
        match &change.sha {
            Some(sha) => {
                next.insert(
                    change.path.clone(),
                    BaseFile {
                        git_sha: local
                            .get(&change.path)
                            .map_or_else(|| sha.clone(), |f| f.git_sha.clone()),
                        mode: change.mode.clone(),
                    },
                );
            }
            None => {
                next.remove(&change.path);
            }
        }
    }
    let next: Vec<(String, BaseFile)> = next.into_iter().collect();
    ctx.db
        .github()
        .record_sync(project_id, &commit, &next, true)
        .await?;
    Ok(PushResult {
        commit,
        files,
        skipped,
    })
}

/// The project's text and GitHub's text of one path, for a diff.
pub(crate) async fn texts_of(
    ctx: &ApiContext,
    project_id: Uuid,
    link: &Link,
    token: &str,
    path: &str,
) -> Result<(Option<Vec<u8>>, Option<Vec<u8>>), ApiError> {
    let gh = service(ctx)?;
    let local = local_files(&ctx.db, &ctx.storage, project_id).await?;
    let mine = match local.get(path).map(|f| &f.content) {
        Some(LocalContent::Text { body, .. }) => Some(body.clone().into_bytes()),
        Some(LocalContent::Blob { sha256, .. }) => {
            let hash = BlobHash::parse(sha256).map_err(ApiError::internal)?;
            Some(
                ctx.storage
                    .get(&hash)
                    .await
                    .map_err(ApiError::internal)?
                    .to_vec(),
            )
        }
        None => None,
    };
    let remote = remote(&gh.client, token, link).await?;
    let theirs = match remote.files.get(path) {
        Some(file) => Some(
            gh.client
                .blob(token, &link.owner, &link.repo, &file.git_sha)
                .await
                .map_err(map_error)?,
        ),
        None => None,
    };
    Ok((mine, theirs))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    fn bf(sha: &str) -> BaseFile {
        BaseFile {
            git_sha: sha.into(),
            mode: REGULAR.into(),
        }
    }

    #[test]
    fn three_way_comparison() {
        let local: BTreeMap<String, String> = [
            ("same.tex", "s"),
            ("mine.tex", "m2"),
            ("theirs.tex", "t1"),
            ("both.tex", "b2"),
            ("converged.tex", "c2"),
            ("new-local.tex", "n"),
            ("deleted-remote.tex", "d1"),
        ]
        .into_iter()
        .map(|(a, b)| (a.to_owned(), b.to_owned()))
        .collect();
        let base: HashMap<String, BaseFile> = [
            ("same.tex", "s"),
            ("mine.tex", "m1"),
            ("theirs.tex", "t1"),
            ("both.tex", "b1"),
            ("converged.tex", "c1"),
            ("deleted-remote.tex", "d1"),
            ("deleted-local.tex", "x"),
        ]
        .into_iter()
        .map(|(a, b)| (a.to_owned(), bf(b)))
        .collect();
        let remote: BTreeMap<String, BaseFile> = [
            ("same.tex", "s"),
            ("mine.tex", "m1"),
            ("theirs.tex", "t2"),
            ("both.tex", "b3"),
            ("converged.tex", "c2"),
            ("deleted-local.tex", "x"),
            ("new-remote.tex", "r"),
        ]
        .into_iter()
        .map(|(a, b)| (a.to_owned(), bf(b)))
        .collect();
        let changes = compare(&local, &base, &remote);
        let get = |p: &str| changes.iter().find(|c| c.path == p).cloned();
        assert!(get("same.tex").is_none());
        assert!(get("converged.tex").is_none());
        let c = get("mine.tex").unwrap();
        assert_eq!(
            (c.direction, c.local, c.remote),
            (Direction::Push, Some(ChangeKind::Modified), None)
        );
        let c = get("theirs.tex").unwrap();
        assert_eq!(
            (c.direction, c.remote),
            (Direction::Pull, Some(ChangeKind::Modified))
        );
        let c = get("both.tex").unwrap();
        assert_eq!(c.direction, Direction::Conflict);
        let c = get("new-local.tex").unwrap();
        assert_eq!(
            (c.direction, c.local),
            (Direction::Push, Some(ChangeKind::Added))
        );
        let c = get("new-remote.tex").unwrap();
        assert_eq!(
            (c.direction, c.remote),
            (Direction::Pull, Some(ChangeKind::Added))
        );
        let c = get("deleted-remote.tex").unwrap();
        assert_eq!(
            (c.direction, c.remote),
            (Direction::Pull, Some(ChangeKind::Deleted))
        );
        let c = get("deleted-local.tex").unwrap();
        assert_eq!(
            (c.direction, c.local),
            (Direction::Push, Some(ChangeKind::Deleted))
        );
        assert_eq!(changes.len(), 7);
    }

    #[test]
    fn first_sync_with_no_base() {
        let local: BTreeMap<String, String> = [("main.tex".to_owned(), "a".to_owned())]
            .into_iter()
            .collect();
        let remote: BTreeMap<String, BaseFile> = [
            ("main.tex".to_owned(), bf("b")),
            ("README.md".to_owned(), bf("r")),
        ]
        .into_iter()
        .collect();
        let changes = compare(&local, &HashMap::new(), &remote);
        assert_eq!(changes.len(), 2);
        assert_eq!(changes[0].path, "README.md");
        assert_eq!(changes[0].direction, Direction::Pull);
        assert_eq!(changes[1].direction, Direction::Conflict);
        assert_eq!(changes[1].local, Some(ChangeKind::Added));
        assert_eq!(changes[1].remote, Some(ChangeKind::Added));
    }

    #[test]
    fn tree_filtering() {
        let e = |path: &str, mode: &str, kind: &str, size: Option<u64>| TreeEntry {
            path: path.into(),
            mode: mode.into(),
            kind: kind.into(),
            sha: "s".into(),
            size,
        };
        let (files, skipped) = split_tree(vec![
            e("figs", "040000", "tree", None),
            e("figs/a.png", REGULAR, "blob", Some(10)),
            e("run.sh", EXECUTABLE, "blob", Some(10)),
            e("link", "120000", "blob", Some(4)),
            e("vendor/lib", "160000", "commit", None),
            e("big.bin", REGULAR, "blob", Some(MAX_FILE_BYTES as u64 + 1)),
            e("bad\u{1}name", REGULAR, "blob", Some(1)),
        ]);
        assert_eq!(files.keys().collect::<Vec<_>>(), ["figs/a.png", "run.sh"]);
        assert_eq!(skipped, ["link", "vendor/lib", "big.bin", "bad\u{1}name"]);
    }
}
