//! The per-project cache: the project's files as of the last build, plus
//! everything LaTeX generated (aux files, bibliography, indexes), so a
//! second build of the same project starts warm and only changed files are
//! downloaded.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use futures_util::{StreamExt, TryStreamExt};
use sha2::{Digest, Sha256};
use texink_contracts::worker::{ManifestFile, Presigned};
use uuid::Uuid;

/// Files downloaded at the same time.
const PARALLEL_DOWNLOADS: usize = 8;

#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error("unsafe path in manifest: {0}")]
    UnsafePath(String),
    #[error("download of {path} failed: {reason}")]
    Download { path: String, reason: String },
    #[error("{path} does not match its hash")]
    HashMismatch { path: String },
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone)]
pub struct ProjectCache {
    root: PathBuf,
}

impl ProjectCache {
    pub fn new(cache_dir: &Path, project_id: Uuid) -> Self {
        Self {
            root: cache_dir.join("projects").join(project_id.to_string()),
        }
    }

    /// The project's files, which LaTeX runs in.
    pub fn files(&self) -> PathBuf {
        self.root.join("files")
    }

    fn manifest_path(&self) -> PathBuf {
        self.root.join("manifest.json")
    }

    pub fn clear(&self) -> std::io::Result<()> {
        match std::fs::remove_dir_all(&self.root) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// Brings the files in line with `files`: deletes project files that
    /// are gone, downloads new and changed ones, and leaves generated files
    /// in place. Returns how many files were downloaded.
    pub async fn sync(
        &self,
        http: &reqwest::Client,
        files: &[ManifestFile],
    ) -> Result<u32, SyncError> {
        let mut wanted = BTreeMap::new();
        for file in files {
            let relative = safe_path(&file.path)?;
            wanted.insert(relative, file);
        }
        let dir = self.files();
        std::fs::create_dir_all(&dir)?;
        let previous = self.read_manifest();
        for path in previous.keys() {
            if let Ok(relative) = safe_path(path)
                && !wanted.contains_key(&relative)
            {
                remove_file(&dir.join(&relative))?;
            }
        }
        let missing: Vec<(PathBuf, ManifestFile)> = wanted
            .iter()
            .filter(|(relative, file)| {
                previous.get(&file.path) != Some(&file.hash)
                    || !std::fs::symlink_metadata(dir.join(relative))
                        .is_ok_and(|m| m.file_type().is_file())
            })
            .map(|(relative, file)| (relative.clone(), (*file).clone()))
            .collect();
        let fetched = missing.len() as u32;
        // Record nothing until every download succeeded, so a failed sync
        // never leaves a manifest that claims files we do not have.
        let _ = std::fs::remove_file(self.manifest_path());
        futures_util::stream::iter(missing)
            .map(|(relative, file)| {
                let target = dir.join(relative);
                let dir = dir.clone();
                let http = http.clone();
                async move { download(&http, &dir, &target, &file).await }
            })
            .buffer_unordered(PARALLEL_DOWNLOADS)
            .try_collect::<Vec<()>>()
            .await?;
        let manifest: BTreeMap<&str, &str> = files
            .iter()
            .map(|f| (f.path.as_str(), f.hash.as_str()))
            .collect();
        std::fs::write(
            self.manifest_path(),
            serde_json::to_vec(&manifest).unwrap_or_default(),
        )?;
        Ok(fetched)
    }

    fn read_manifest(&self) -> BTreeMap<String, String> {
        std::fs::read(self.manifest_path())
            .ok()
            .and_then(|data| serde_json::from_slice(&data).ok())
            .unwrap_or_default()
    }
}

/// Projects with a cache in `cache_dir`.
pub fn cached_projects(cache_dir: &Path) -> Vec<Uuid> {
    std::fs::read_dir(cache_dir.join("projects"))
        .map(|entries| {
            entries
                .filter_map(|e| e.ok()?.file_name().to_str()?.parse().ok())
                .collect()
        })
        .unwrap_or_default()
}

/// A manifest path as a relative path with only normal components.
pub fn safe_path(path: &str) -> Result<PathBuf, SyncError> {
    let unsafe_path = || SyncError::UnsafePath(path.to_owned());
    if path.is_empty() || path.len() > 1024 || path.contains(['\\', '\0']) {
        return Err(unsafe_path());
    }
    let mut out = PathBuf::new();
    for component in Path::new(path).components() {
        match component {
            Component::Normal(part) => out.push(part),
            _ => return Err(unsafe_path()),
        }
    }
    if out.as_os_str().is_empty() {
        return Err(unsafe_path());
    }
    Ok(out)
}

fn remove_file(path: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => Ok(()),
        Ok(_) => std::fs::remove_file(path),
        Err(_) => Ok(()),
    }
}

/// Creates the parent directories of `target` below `root`, replacing any
/// symlink a build may have left where a directory should be.
fn make_parents(root: &Path, target: &Path) -> std::io::Result<()> {
    let Some(parent) = target.parent() else {
        return Ok(());
    };
    let relative = parent.strip_prefix(root).unwrap_or(Path::new(""));
    let mut current = root.to_path_buf();
    for part in relative.components() {
        current.push(part);
        match std::fs::symlink_metadata(&current) {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => {
                std::fs::remove_file(&current)?;
                std::fs::create_dir(&current)?;
            }
            Err(_) => std::fs::create_dir(&current)?,
        }
    }
    Ok(())
}

async fn download(
    http: &reqwest::Client,
    root: &Path,
    target: &Path,
    file: &ManifestFile,
) -> Result<(), SyncError> {
    let failed = |reason: String| SyncError::Download {
        path: file.path.clone(),
        reason,
    };
    let response = request(http.get(&file.get.url), &file.get)
        .send()
        .await
        .map_err(|e| failed(e.to_string()))?;
    if !response.status().is_success() {
        return Err(failed(format!("HTTP {}", response.status())));
    }
    if response
        .content_length()
        .is_some_and(|len| len != file.size)
    {
        return Err(SyncError::HashMismatch {
            path: file.path.clone(),
        });
    }
    let data = response.bytes().await.map_err(|e| failed(e.to_string()))?;
    if data.len() as u64 != file.size || hex::encode(Sha256::digest(&data)) != file.hash {
        return Err(SyncError::HashMismatch {
            path: file.path.clone(),
        });
    }
    make_parents(root, target)?;
    remove_file(target)?;
    let temp = target.with_extension(format!("texink-{}", Uuid::now_v7()));
    tokio::fs::write(&temp, &data).await?;
    tokio::fs::rename(&temp, target).await?;
    Ok(())
}

pub(crate) fn request(
    builder: reqwest::RequestBuilder,
    presigned: &Presigned,
) -> reqwest::RequestBuilder {
    presigned
        .headers
        .iter()
        .fold(builder, |b, (name, value)| b.header(name, value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_paths_must_stay_inside_the_project() {
        assert!(safe_path("main.tex").is_ok());
        assert!(safe_path("chapters/intro.tex").is_ok());
        for bad in [
            "",
            "/etc/passwd",
            "../x.tex",
            "a/../../x",
            "./x",
            "a\\b",
            "a\0b",
        ] {
            assert!(safe_path(bad).is_err(), "{bad:?}");
        }
    }
}
