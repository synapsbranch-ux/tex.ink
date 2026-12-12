//! Saving and restoring project versions (R4).
//!
//! A version is read from the stored project document (snapshot and log)
//! and the file tree. Automatic versions are saved by a scheduled job once
//! people stop editing for a while; labels, restores and Git pulls save one
//! on the spot.

use std::collections::{HashMap, HashSet};

use sha2::{Digest, Sha256};
use texink_contracts::ApiError;
use texink_db::Db;
use texink_db::files::{EntryKind, NewEntry};
use texink_db::history::{NewVersion, NewVersionEntry, Version, VersionContent, VersionKind};
use uuid::Uuid;

use crate::routes::compile::paths;

/// An automatic version is saved after this many seconds without edits...
pub const IDLE_SECS: i64 = 120;
/// ...or when the oldest unsaved edit is this old.
pub const MAX_AGE_SECS: i64 = 1800;
/// Origin of the updates a restore writes into the document.
pub const RESTORE_ORIGIN: &str = "history-restore";

pub(crate) fn sha256_hex(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

/// The project as it is now, as version entries, and its digest.
pub async fn current(
    db: &Db,
    project_id: Uuid,
) -> Result<(Vec<NewVersionEntry>, String), ApiError> {
    let entries = db.files().list(project_id).await?;
    let paths = paths(&entries);
    let (doc, _) = texink_collab::load_project_doc(db, project_id).await?;
    let mut out = Vec::with_capacity(entries.len());
    for entry in &entries {
        let Some(path) = paths.get(&entry.id) else {
            continue;
        };
        let content = match entry.kind {
            EntryKind::Folder => continue,
            EntryKind::Doc => {
                let body = texink_collab::text::read(&doc, entry.id);
                VersionContent::Text {
                    sha256: sha256_hex(body.as_bytes()),
                    body,
                }
            }
            EntryKind::File => VersionContent::Blob {
                sha256: entry.blob_sha256.clone().unwrap_or_default(),
            },
        };
        let size = match &content {
            VersionContent::Text { body, .. } => body.len() as i64,
            VersionContent::Blob { .. } => entry.size,
        };
        out.push(NewVersionEntry {
            path: path.clone(),
            entry_id: entry.id,
            content,
            size,
        });
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    let digest = digest(&out);
    Ok((out, digest))
}

fn digest(entries: &[NewVersionEntry]) -> String {
    let mut hasher = Sha256::new();
    for entry in entries {
        let (kind, sha) = match &entry.content {
            VersionContent::Text { sha256, .. } => ("d", sha256),
            VersionContent::Blob { sha256 } => ("f", sha256),
        };
        hasher.update(entry.path.as_bytes());
        hasher.update([0]);
        hasher.update(kind.as_bytes());
        hasher.update(sha.as_bytes());
        hasher.update([0]);
    }
    hex::encode(hasher.finalize())
}

/// Saves a version of the project as it is now.
pub async fn save(
    db: &Db,
    project_id: Uuid,
    kind: VersionKind,
    label: Option<&str>,
    by: Option<Uuid>,
    force: bool,
) -> Result<Option<Version>, ApiError> {
    let (entries, digest) = current(db, project_id).await?;
    Ok(db
        .history()
        .create(NewVersion {
            project_id,
            kind,
            label,
            created_by: by,
            digest: &digest,
            force,
            entries: &entries,
        })
        .await?)
}

/// Saves version 1 of a new project. A failure is logged and does not
/// undo the creation.
pub async fn first_version(db: &Db, project_id: Uuid, by: Uuid) {
    if let Err(error) = save(db, project_id, VersionKind::Import, None, Some(by), true).await {
        tracing::warn!(%project_id, ?error, "could not save the first version");
    }
}

/// Saves automatic versions of the projects that are due. Returns how many
/// were saved.
pub async fn auto_save(db: &Db, limit: i64) -> Result<usize, ApiError> {
    let mut saved = 0;
    for project_id in db.history().due(IDLE_SECS, MAX_AGE_SECS, limit).await? {
        match save(db, project_id, VersionKind::Auto, None, None, false).await {
            Ok(Some(_)) => saved += 1,
            Ok(None) => {}
            Err(error) => tracing::warn!(%project_id, ?error, "automatic version failed"),
        }
    }
    Ok(saved)
}

/// What a restore changed.
#[derive(Debug, Default)]
pub struct Restored {
    pub files: Vec<String>,
    pub conflicts: usize,
}

/// Puts files of a version back: every file of the version when `only` is
/// `None`, which also removes documents and files the version did not have.
/// The project is saved as a version before and after.
pub async fn restore(
    db: &Db,
    project_id: Uuid,
    version: &Version,
    only: Option<&str>,
    by: Uuid,
) -> Result<Restored, ApiError> {
    // Whatever was there before is kept as a version.
    save(db, project_id, VersionKind::Auto, None, Some(by), false).await?;
    db.history().note_edit(project_id, &[by]).await?;

    let wanted: Vec<_> = db
        .history()
        .entries(version.id)
        .await?
        .into_iter()
        .filter(|e| only.is_none_or(|p| e.path == p))
        .collect();
    if wanted.is_empty() {
        return Err(ApiError::new(
            texink_contracts::ErrorCode::NotFound,
            "this version has no such file",
        ));
    }
    let hashes: Vec<String> = wanted
        .iter()
        .filter_map(|e| e.text_sha256.clone())
        .collect();
    let texts = db.history().texts(&hashes).await?;

    let entries = db.files().list(project_id).await?;
    let paths = paths(&entries);
    let by_path: HashMap<&str, Uuid> = paths.iter().map(|(id, p)| (p.as_str(), *id)).collect();
    let kinds: HashMap<Uuid, EntryKind> = entries.iter().map(|e| (e.id, e.kind)).collect();
    let (doc, _) = texink_collab::load_project_doc(db, project_id).await?;

    let mut out = Restored::default();
    let mut kept = HashSet::new();
    for entry in &wanted {
        // The same file if it still exists (even renamed), else whatever has
        // its path now.
        let existing = kinds
            .get(&entry.entry_id)
            .map(|k| (entry.entry_id, *k))
            .or_else(|| {
                by_path
                    .get(entry.path.as_str())
                    .and_then(|id| kinds.get(id).map(|k| (*id, *k)))
            })
            .filter(|(_, k)| *k == entry.kind);
        let changed = match entry.kind {
            EntryKind::Doc => {
                let target = entry
                    .text_sha256
                    .as_ref()
                    .and_then(|s| texts.get(s))
                    .cloned()
                    .unwrap_or_default();
                match existing {
                    Some((id, _)) => {
                        kept.insert(id);
                        let now = texink_collab::text::read(&doc, id);
                        if now == target {
                            false
                        } else {
                            let applied =
                                texink_collab::live::apply(&doc, id, &now, &target, false);
                            out.conflicts += applied.conflicts;
                            if !applied.updates.is_empty() {
                                db.collab()
                                    .append(project_id, &applied.updates, RESTORE_ORIGIN)
                                    .await?;
                            }
                            true
                        }
                    }
                    None => {
                        let parent = ensure_folders(db, project_id, &entry.path, by).await?;
                        let id = texink_contracts::new_id();
                        let update = texink_collab::text::new_document_update(id, &target);
                        db.files()
                            .create(
                                id,
                                project_id,
                                parent,
                                file_name(&entry.path),
                                by,
                                NewEntry::Doc {
                                    update: &update,
                                    size: target.len() as i64,
                                },
                            )
                            .await?;
                        kept.insert(id);
                        true
                    }
                }
            }
            EntryKind::File => {
                let sha = entry.blob_sha256.clone().unwrap_or_default();
                match existing {
                    Some((id, _)) => {
                        kept.insert(id);
                        let same = entries
                            .iter()
                            .any(|e| e.id == id && e.blob_sha256.as_deref() == Some(sha.as_str()));
                        if !same {
                            db.files()
                                .replace_blob(project_id, id, &sha, entry.size)
                                .await?;
                        }
                        !same
                    }
                    None => {
                        let parent = ensure_folders(db, project_id, &entry.path, by).await?;
                        let id = texink_contracts::new_id();
                        db.files()
                            .create(
                                id,
                                project_id,
                                parent,
                                file_name(&entry.path),
                                by,
                                NewEntry::File {
                                    sha256: &sha,
                                    size: entry.size,
                                },
                            )
                            .await?;
                        kept.insert(id);
                        true
                    }
                }
            }
            EntryKind::Folder => false,
        };
        if changed {
            out.files.push(entry.path.clone());
        }
    }

    if only.is_none() {
        // The whole project: what the version did not have goes.
        for entry in &entries {
            if entry.kind != EntryKind::Folder && !kept.contains(&entry.id) {
                db.files().delete(project_id, entry.id).await?;
                if let Some(path) = paths.get(&entry.id) {
                    out.files.push(path.clone());
                }
            }
        }
    }

    let label = match only {
        Some(path) => format!("Restored {path} from version {}", version.number),
        None => format!("Restored version {}", version.number),
    };
    save(
        db,
        project_id,
        VersionKind::Restore,
        Some(&label),
        Some(by),
        true,
    )
    .await?;
    Ok(out)
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Creates the folders of `path` that are missing and returns the parent
/// folder of the file.
pub(crate) async fn ensure_folders(
    db: &Db,
    project_id: Uuid,
    path: &str,
    by: Uuid,
) -> Result<Option<Uuid>, ApiError> {
    let mut parent = None;
    let mut parts: Vec<&str> = path.split('/').collect();
    parts.pop();
    for name in parts {
        parent = Some(
            match db.files().find_child(project_id, parent, name).await? {
                Some(folder) if folder.kind == EntryKind::Folder => folder.id,
                Some(_) => {
                    return Err(ApiError::new(
                        texink_contracts::ErrorCode::Conflict,
                        "a file is in the way of a folder to restore",
                    ));
                }
                None => {
                    db.files()
                        .create(
                            texink_contracts::new_id(),
                            project_id,
                            parent,
                            name,
                            by,
                            NewEntry::Folder,
                        )
                        .await?
                        .id
                }
            },
        );
    }
    Ok(parent)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(path: &str, body: &str) -> NewVersionEntry {
        NewVersionEntry {
            path: path.into(),
            entry_id: Uuid::nil(),
            content: VersionContent::Text {
                sha256: sha256_hex(body.as_bytes()),
                body: body.into(),
            },
            size: body.len() as i64,
        }
    }

    #[test]
    fn the_digest_follows_paths_and_contents() {
        let a = digest(&[text("main.tex", "x")]);
        assert_eq!(a, digest(&[text("main.tex", "x")]));
        assert_ne!(a, digest(&[text("main.tex", "y")]));
        assert_ne!(a, digest(&[text("intro.tex", "x")]));
    }
}
