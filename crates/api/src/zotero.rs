//! Zotero (I5): syncing a linked library or collection into a `.bib` file
//! of the project with citation keys that never change, on a schedule with
//! backoff and on demand.
//!
//! A project reads Zotero with the key of the member who linked it. Keys
//! are handed out once per item: Zotero's pinned key (`Citation Key:` in
//! Extra) when there is one, otherwise the key of Zotero's BibTeX export,
//! made unique in the project. Renaming an item in Zotero never breaks a
//! `\cite` already written.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::Serialize;
use serde_json::json;
use texink_contracts::{ApiError, ErrorCode};
use texink_db::zotero::Link;
use texink_integrations::crypto::TokenCipher;
use texink_integrations::zotero::{
    Item, Items, Library, LibraryKind, Zotero, ZoteroError, bibtex_key, valid_citekey, with_key,
};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::ApiContext;
use crate::github::{local_files, write_path};
use crate::routes::files::MAX_DOC_BYTES;

/// Origin of the document updates a sync writes.
pub const SYNC_ORIGIN: &str = "zotero-sync";
/// Longest a sync may hold the link.
const LEASE_SECS: i64 = 300;
/// First retry after a failed scheduled sync; doubles up to a day.
const RETRY_BASE_SECS: i64 = 300;
const RETRY_MAX_SECS: i64 = 86_400;

/// Zotero settings the API needs.
#[derive(Clone, Debug)]
pub struct ZoteroService {
    pub client: Zotero,
    pub cipher: TokenCipher,
    /// `<public_url>/api/v1/integrations/zotero/callback`.
    pub callback_url: String,
    pub public_url: String,
    /// Seconds between scheduled refreshes.
    pub refresh_secs: i64,
}

pub(crate) fn service(ctx: &ApiContext) -> Result<&ZoteroService, ApiError> {
    ctx.zotero.as_ref().ok_or_else(|| {
        ApiError::new(
            ErrorCode::Unavailable,
            "Zotero is not set up on this installation",
        )
    })
}

pub(crate) fn reconnect(message: &str) -> ApiError {
    ApiError::limit(ErrorCode::Forbidden, "zotero_authorization", message)
}

pub(crate) fn map_error(error: ZoteroError) -> ApiError {
    match &error {
        ZoteroError::Status { status: 403, .. } => {
            reconnect("Zotero refused the key for this library. Connect Zotero again.")
        }
        ZoteroError::Status { status: 404, .. } => ApiError::new(
            ErrorCode::NotFound,
            "Zotero cannot find this library or collection any more",
        ),
        ZoteroError::Status {
            status: 429 | 503,
            retry_after,
            ..
        } => ApiError::new(
            ErrorCode::Unavailable,
            match retry_after {
                Some(s) => format!("Zotero is busy; try again in {s} seconds"),
                None => "Zotero is busy; try again in a minute".into(),
            },
        ),
        ZoteroError::TooMany => ApiError::new(
            ErrorCode::PayloadTooLarge,
            "this selection has more than 5000 items; pick a collection",
        ),
        ZoteroError::Authorization(_) => reconnect("Zotero refused the sign-in. Try again."),
        _ => {
            tracing::warn!(%error, "Zotero request failed");
            ApiError::new(
                ErrorCode::Unavailable,
                "Zotero could not be reached; try again",
            )
        }
    }
}

pub(crate) fn key_context(user_id: Uuid) -> String {
    format!("zotero:key:{user_id}")
}

pub(crate) fn secret_context(user_id: Uuid) -> String {
    format!("zotero:request:{user_id}")
}

/// A person's Zotero key in clear, with their Zotero user id.
pub(crate) struct UserKey {
    pub key: String,
    pub zotero_user_id: i64,
}

impl std::fmt::Debug for UserKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UserKey")
            .field("zotero_user_id", &self.zotero_user_id)
            .finish_non_exhaustive()
    }
}

pub(crate) async fn user_key(ctx: &ApiContext, user_id: Uuid) -> Result<UserKey, ApiError> {
    let z = service(ctx)?;
    let Some(account) = ctx.db.zotero().account(user_id).await? else {
        return Err(reconnect("Connect your Zotero account first."));
    };
    let key = z
        .cipher
        .decrypt_str(&key_context(user_id), &account.api_key)
        .map_err(|_| reconnect("Your Zotero key cannot be read. Connect Zotero again."))?;
    Ok(UserKey {
        key,
        zotero_user_id: account.zotero_user_id,
    })
}

pub(crate) fn library_of(link: &Link) -> Library {
    Library {
        kind: LibraryKind::parse(&link.library_kind).unwrap_or(LibraryKind::User),
        id: link.library_id,
    }
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[schema(as = ZoteroSyncResult)]
pub struct SyncResult {
    /// The `.bib` file changed.
    pub changed: bool,
    /// Entries in the file.
    pub items: usize,
}

/// A key unique in the project for a new item.
fn new_citekey(item: &Item, used: &HashSet<String>) -> String {
    let base: String = item
        .pinned_key
        .clone()
        .or_else(|| bibtex_key(&item.bibtex).map(str::to_owned))
        .filter(|k| valid_citekey(k))
        .unwrap_or_else(|| format!("zotero_{}", item.key.to_ascii_lowercase()));
    if !used.contains(&base) {
        return base;
    }
    for suffix in 'a'..='z' {
        let candidate = format!("{base}{suffix}");
        if !used.contains(&candidate) {
            return candidate;
        }
    }
    format!("{base}_{}", item.key.to_ascii_lowercase())
}

/// Gives every item its project key, handing out new ones as needed.
/// Returns (item key, citation key) pairs that are new.
pub(crate) fn assign_keys(
    items: &[Item],
    known: &HashMap<String, (String, bool)>,
) -> (BTreeMap<String, String>, Vec<(String, String)>) {
    let mut used: HashSet<String> = known.values().map(|(c, _)| c.clone()).collect();
    let mut by_item = BTreeMap::new();
    let mut fresh = Vec::new();
    for item in items {
        let key = match known.get(&item.key) {
            Some((c, _)) => c.clone(),
            None => {
                let c = new_citekey(item, &used);
                used.insert(c.clone());
                fresh.push((item.key.clone(), c.clone()));
                c
            }
        };
        by_item.insert(item.key.clone(), key);
    }
    (by_item, fresh)
}

/// The `.bib` text: a header, then entries sorted by key.
pub(crate) fn render(link: &Link, items: &[Item], keys: &BTreeMap<String, String>) -> String {
    let source = match &link.collection_name {
        Some(c) => format!("{} / {c}", link.library_name),
        None => link.library_name.clone(),
    };
    let mut entries: Vec<(String, String)> = items
        .iter()
        .filter_map(|item| {
            let key = keys.get(&item.key)?;
            Some((key.clone(), with_key(&item.bibtex, key)?))
        })
        .collect();
    entries.sort();
    entries.dedup_by(|a, b| a.0 == b.0);
    let mut out = format!(
        "% Zotero: {source}. Kept in sync by TexInk.\n% Change entries in Zotero: edits made here are replaced on the next sync.\n"
    );
    for (_, entry) in entries {
        out.push('\n');
        out.push_str(&entry);
        out.push('\n');
    }
    out
}

/// Tells open editors that the Zotero state changed.
pub(crate) async fn announce(ctx: &ApiContext, project: Uuid) {
    if let Err(error) = ctx
        .db
        .comments()
        .notify(project, &json!({ "type": "zotero" }))
        .await
    {
        tracing::warn!(%error, "could not announce a Zotero change");
    }
}

/// Syncs a linked project now. `force` ignores Zotero's "not modified".
pub(crate) async fn sync(
    ctx: &ApiContext,
    project_id: Uuid,
    force: bool,
) -> Result<SyncResult, ApiError> {
    let db = &ctx.db;
    if !db.zotero().take_lease(project_id, LEASE_SECS).await? {
        return Err(ApiError::new(
            ErrorCode::Conflict,
            "a Zotero sync is already running for this project",
        ));
    }
    let result = sync_locked(ctx, project_id, force).await;
    if let Err(error) = db.zotero().release_lease(project_id).await {
        tracing::warn!(%error, "could not release a Zotero lease");
    }
    let z = service(ctx)?;
    match &result {
        Ok(r) => {
            db.zotero()
                .synced(project_id, None, Some(r.items as i32), z.refresh_secs)
                .await?;
            if r.changed {
                announce(ctx, project_id).await;
            }
        }
        Err(error) => {
            let failures = db
                .zotero()
                .link(project_id)
                .await?
                .map_or(0, |l| l.failures);
            let backoff = (RETRY_BASE_SECS << failures.clamp(0, 10) as u32).min(RETRY_MAX_SECS);
            let (message, unavailable) = match error {
                ApiError::Client { message, limit, .. } => (
                    message.clone(),
                    limit.as_deref() == Some("zotero_authorization"),
                ),
                ApiError::Internal(_) => ("TexInk could not finish the sync".to_owned(), false),
            };
            db.zotero()
                .failed(project_id, &message, backoff, unavailable)
                .await?;
            announce(ctx, project_id).await;
        }
    }
    result
}

async fn sync_locked(
    ctx: &ApiContext,
    project_id: Uuid,
    force: bool,
) -> Result<SyncResult, ApiError> {
    let z = service(ctx)?;
    let db = &ctx.db;
    let link = db.zotero().link(project_id).await?.ok_or_else(|| {
        ApiError::new(ErrorCode::NotFound, "this project is not linked to Zotero")
    })?;
    let Some(owner) = link.linked_by else {
        return Err(reconnect(
            "The member who linked Zotero left; link it again.",
        ));
    };
    let auth = user_key(ctx, owner).await?;
    let library = library_of(&link);
    let local = local_files(db, &ctx.storage, project_id).await?;
    let existing = local.get(&link.path);
    // A deleted file is written again even when Zotero has no news.
    let since = if force || existing.is_none() {
        None
    } else {
        link.library_version
    };
    let (version, mut items) = match z
        .client
        .items(&auth.key, library, link.collection_key.as_deref(), since)
        .await
    {
        Ok(Items::NotModified) => {
            return Ok(SyncResult {
                changed: false,
                items: link.item_count.max(0) as usize,
            });
        }
        Ok(Items::Changed { version, items }) => (version, items),
        Err(e) => return Err(map_error(e)),
    };
    let known = db.zotero().citekeys(project_id).await?;
    // Items cited from the search stay even outside the collection.
    let present: HashSet<&str> = items.iter().map(|i| i.key.as_str()).collect();
    let extra: Vec<String> = known
        .iter()
        .filter(|(item, (_, cited))| *cited && !present.contains(item.as_str()))
        .map(|(item, _)| item.clone())
        .collect();
    if !extra.is_empty() {
        let more = z
            .client
            .items_by_key(&auth.key, library, &extra)
            .await
            .map_err(map_error)?;
        items.extend(more);
    }
    let (keys, fresh) = assign_keys(&items, &known);
    db.zotero().add_citekeys(project_id, &fresh).await?;
    let text = render(&link, &items, &keys);
    if text.len() > MAX_DOC_BYTES {
        return Err(ApiError::new(
            ErrorCode::PayloadTooLarge,
            "the bibliography is too large for one file; pick a collection",
        ));
    }
    let current = match existing.map(|f| &f.content) {
        Some(crate::github::LocalContent::Text { body, .. }) => Some(body.as_str()),
        _ => None,
    };
    let changed = current != Some(text.as_str());
    let created = existing.is_none();
    if changed {
        write_path(
            ctx,
            project_id,
            &link.path,
            existing,
            Some(text.into_bytes()),
            owner,
            SYNC_ORIGIN,
        )
        .await?;
        if created {
            crate::routes::history::files_changed(ctx, project_id).await;
        }
    }
    db.zotero()
        .synced(
            project_id,
            Some(version),
            Some(keys.len() as i32),
            z.refresh_secs,
        )
        .await?;
    Ok(SyncResult {
        changed,
        items: keys.len(),
    })
}

/// The scheduled refresh: syncs projects whose time has come.
pub async fn sync_due(ctx: &ApiContext, batch: i64) -> Result<usize, ApiError> {
    if ctx.zotero.is_none() {
        return Ok(0);
    }
    let due = ctx.db.zotero().due(batch).await?;
    let mut done = 0;
    for project in due {
        match sync(ctx, project, false).await {
            Ok(_) => done += 1,
            Err(error) => tracing::info!(%project, %error, "scheduled Zotero sync failed"),
        }
    }
    let _ = ctx.db.zotero().purge_states().await;
    Ok(done)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;

    fn item(key: &str, bib_key: &str, pinned: Option<&str>) -> Item {
        Item {
            key: key.into(),
            version: 1,
            item_type: "journalArticle".into(),
            title: "T".into(),
            creators: "A".into(),
            year: Some("2020".into()),
            pinned_key: pinned.map(str::to_owned),
            bibtex: format!("\n@article{{{bib_key},\n\ttitle = {{T}},\n}}\n"),
        }
    }

    #[test]
    fn keys_are_stable_and_unique() {
        let items = vec![
            item("AAA", "smith_t_2020", None),
            item("BBB", "smith_t_2020", None),
            item("CCC", "x", Some("knuth84")),
        ];
        let (keys, fresh) = assign_keys(&items, &HashMap::new());
        assert_eq!(keys["AAA"], "smith_t_2020");
        assert_eq!(keys["BBB"], "smith_t_2020a");
        assert_eq!(keys["CCC"], "knuth84");
        assert_eq!(fresh.len(), 3);

        // Zotero renames the first item: its key stays.
        let known: HashMap<String, (String, bool)> =
            fresh.into_iter().map(|(i, c)| (i, (c, false))).collect();
        let renamed = vec![item("AAA", "smith_other_2021", None)];
        let (keys, fresh) = assign_keys(&renamed, &known);
        assert_eq!(keys["AAA"], "smith_t_2020");
        assert!(fresh.is_empty());
    }
}
