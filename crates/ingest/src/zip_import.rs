//! Reads a zip archive defensively. Every check runs on the central
//! directory before any byte is extracted, and extraction re-checks sizes
//! while reading, because entry headers can lie.

use std::io::{Read, Seek};

use zip::ZipArchive;

/// Limits applied to an imported archive.
#[derive(Debug, Clone, Copy)]
pub struct ZipLimits {
    /// Size of the archive itself.
    pub max_archive_bytes: u64,
    pub max_entries: usize,
    pub max_file_bytes: u64,
    /// Sum of uncompressed sizes.
    pub max_total_bytes: u64,
    /// Largest uncompressed/compressed ratio for entries over 1 MiB.
    pub max_ratio: u64,
    pub max_depth: usize,
}

impl Default for ZipLimits {
    fn default() -> Self {
        Self {
            max_archive_bytes: 500 * 1024 * 1024,
            max_entries: 10_000,
            max_file_bytes: 100 * 1024 * 1024,
            max_total_bytes: 1024 * 1024 * 1024,
            max_ratio: 100,
            max_depth: 20,
        }
    }
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ImportError {
    #[error("the file is not a valid zip archive")]
    NotZip,
    #[error("the archive is larger than {0} bytes")]
    ArchiveTooLarge(u64),
    #[error("the archive has more than {0} entries")]
    TooManyEntries(usize),
    #[error("{path} is larger than {limit} bytes")]
    FileTooLarge { path: String, limit: u64 },
    #[error("the archive expands to more than {0} bytes")]
    TotalTooLarge(u64),
    #[error("{0} is compressed suspiciously well (possible zip bomb)")]
    CompressionRatio(String),
    #[error("{0} points outside the project")]
    PathTraversal(String),
    #[error("{path} has an invalid name: {reason}")]
    BadName { path: String, reason: &'static str },
    #[error("{0} is nested too deeply")]
    TooDeep(String),
    #[error("{0} appears twice")]
    Duplicate(String),
    #[error("encrypted entries are not supported ({0})")]
    Encrypted(String),
    #[error("the archive contains no files")]
    Empty,
    #[error("could not read {0}")]
    Read(String),
}

/// A file found in the archive, after validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZipItem {
    /// Path components below the project root.
    pub path: Vec<String>,
    pub size: u64,
    index: usize,
}

impl ZipItem {
    pub fn path_string(&self) -> String {
        self.path.join("/")
    }
}

/// Junk that archivers add and that never belongs in a project.
fn is_junk(components: &[&str]) -> bool {
    components.iter().any(|c| *c == "__MACOSX" || *c == ".git")
        || components
            .last()
            .is_some_and(|n| *n == ".DS_Store" || *n == "Thumbs.db" || n.starts_with("._"))
}

fn check_component(path: &str, name: &str) -> Result<(), ImportError> {
    let bad = |reason| {
        Err(ImportError::BadName {
            path: path.to_owned(),
            reason,
        })
    };
    if name.len() > 255 {
        return bad("a name is longer than 255 bytes");
    }
    if name.chars().any(char::is_control) {
        return bad("a name contains control characters");
    }
    if name.contains('\\') || name.contains(':') {
        return bad("a name contains a backslash or a colon");
    }
    Ok(())
}

pub struct ScannedZip<R: Read + Seek> {
    archive: ZipArchive<R>,
    pub items: Vec<ZipItem>,
    pub total_bytes: u64,
}

/// Opens and validates an archive. `archive_len` is the archive's size.
pub fn scan<R: Read + Seek>(
    reader: R,
    archive_len: u64,
    limits: &ZipLimits,
) -> Result<ScannedZip<R>, ImportError> {
    if archive_len > limits.max_archive_bytes {
        return Err(ImportError::ArchiveTooLarge(limits.max_archive_bytes));
    }
    let mut archive = ZipArchive::new(reader).map_err(|_| ImportError::NotZip)?;
    if archive.len() > limits.max_entries {
        return Err(ImportError::TooManyEntries(limits.max_entries));
    }
    let mut items = Vec::new();
    let mut total: u64 = 0;
    let mut seen = std::collections::HashSet::new();
    for index in 0..archive.len() {
        let entry = archive
            .by_index_raw(index)
            .map_err(|_| ImportError::NotZip)?;
        let raw_name = entry.name().map_err(|_| ImportError::NotZip)?.to_string();
        if entry.encrypted() {
            return Err(ImportError::Encrypted(raw_name));
        }
        let normalized = raw_name.replace('\\', "/");
        if normalized.starts_with('/')
            || normalized.split('/').any(|c| c == "..")
            || entry.enclosed_name().is_none()
        {
            return Err(ImportError::PathTraversal(raw_name));
        }
        let components: Vec<&str> = normalized
            .split('/')
            .filter(|c| !c.is_empty() && *c != ".")
            .collect();
        if components.is_empty() || is_junk(&components) {
            continue;
        }
        if entry.is_symlink() {
            // A symlink could point anywhere once extracted: never import it.
            continue;
        }
        if entry.is_dir() {
            continue;
        }
        if components.len() > limits.max_depth {
            return Err(ImportError::TooDeep(raw_name));
        }
        for c in &components {
            check_component(&raw_name, c)?;
        }
        let size = entry.size();
        if size > limits.max_file_bytes {
            return Err(ImportError::FileTooLarge {
                path: raw_name,
                limit: limits.max_file_bytes,
            });
        }
        let compressed = entry.compressed_size().max(1);
        if size > 1024 * 1024 && size / compressed > limits.max_ratio {
            return Err(ImportError::CompressionRatio(raw_name));
        }
        total = total.saturating_add(size);
        if total > limits.max_total_bytes {
            return Err(ImportError::TotalTooLarge(limits.max_total_bytes));
        }
        let key = components.join("/").to_lowercase();
        if !seen.insert(key) {
            return Err(ImportError::Duplicate(raw_name));
        }
        items.push(ZipItem {
            path: components.iter().map(|c| (*c).to_owned()).collect(),
            size,
            index,
        });
    }
    if items.is_empty() {
        return Err(ImportError::Empty);
    }
    strip_common_root(&mut items);
    Ok(ScannedZip {
        archive,
        items,
        total_bytes: total,
    })
}

/// A zip of a folder puts everything under one directory: drop it.
fn strip_common_root(items: &mut [ZipItem]) {
    let Some(first) = items.first().and_then(|i| i.path.first()).cloned() else {
        return;
    };
    if items.iter().all(|i| i.path.len() > 1 && i.path[0] == first) {
        for item in items.iter_mut() {
            item.path.remove(0);
        }
    }
}

impl<R: Read + Seek> ScannedZip<R> {
    /// Extracts one item, reading at most its declared size. A body longer
    /// than declared is an error, so lying headers cannot exhaust memory.
    pub fn read(&mut self, item: &ZipItem) -> Result<Vec<u8>, ImportError> {
        let entry = self
            .archive
            .by_index(item.index)
            .map_err(|_| ImportError::Read(item.path_string()))?;
        let mut data = Vec::with_capacity(item.size.min(16 * 1024 * 1024) as usize);
        entry
            .take(item.size + 1)
            .read_to_end(&mut data)
            .map_err(|_| ImportError::Read(item.path_string()))?;
        if data.len() as u64 != item.size {
            return Err(ImportError::Read(item.path_string()));
        }
        Ok(data)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::io::{Cursor, Write};

    use zip::write::SimpleFileOptions;
    use zip::{CompressionMethod, ZipWriter};

    use super::*;

    fn build(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for (name, data) in files {
            writer.start_file(*name, options).unwrap();
            writer.write_all(data).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    fn scan_bytes(
        bytes: Vec<u8>,
        limits: &ZipLimits,
    ) -> Result<ScannedZip<Cursor<Vec<u8>>>, ImportError> {
        let len = bytes.len() as u64;
        scan(Cursor::new(bytes), len, limits)
    }

    #[test]
    fn reads_a_normal_project_and_strips_the_root_folder() {
        let bytes = build(&[
            ("paper/main.tex", b"\\documentclass{article}"),
            ("paper/figs/plot.png", b"png"),
            ("__MACOSX/paper/._main.tex", b"junk"),
            ("paper/.DS_Store", b"junk"),
        ]);
        let mut zip = scan_bytes(bytes, &ZipLimits::default()).unwrap();
        let paths: Vec<_> = zip.items.iter().map(ZipItem::path_string).collect();
        assert_eq!(paths, ["main.tex", "figs/plot.png"]);
        let item = zip.items[0].clone();
        assert_eq!(zip.read(&item).unwrap(), b"\\documentclass{article}");
    }

    #[test]
    fn rejects_traversal_and_bad_names() {
        for name in ["../evil.tex", "/etc/passwd", "a/../../b"] {
            let bytes = build(&[(name, b"x")]);
            assert!(
                matches!(
                    scan_bytes(bytes, &ZipLimits::default()),
                    Err(ImportError::PathTraversal(_))
                ),
                "{name}"
            );
        }
        let bytes = build(&[("a\u{1}b.tex", b"x")]);
        assert!(matches!(
            scan_bytes(bytes, &ZipLimits::default()),
            Err(ImportError::BadName { .. })
        ));
        let bytes = build(&[("A.tex", b"x"), ("a.tex", b"y")]);
        assert!(matches!(
            scan_bytes(bytes, &ZipLimits::default()),
            Err(ImportError::Duplicate(_))
        ));
    }

    #[test]
    fn enforces_size_count_and_ratio_limits() {
        let limits = ZipLimits {
            max_entries: 2,
            ..ZipLimits::default()
        };
        let bytes = build(&[("a", b"1"), ("b", b"2"), ("c", b"3")]);
        assert_eq!(
            scan_bytes(bytes, &limits).err(),
            Some(ImportError::TooManyEntries(2))
        );

        let bomb = vec![0u8; 8 * 1024 * 1024];
        let bytes = build(&[("zeros.bin", &bomb)]);
        assert!(matches!(
            scan_bytes(bytes, &ZipLimits::default()),
            Err(ImportError::CompressionRatio(_))
        ));

        let limits = ZipLimits {
            max_file_bytes: 4,
            ..ZipLimits::default()
        };
        let bytes = build(&[("big.txt", b"12345")]);
        assert!(matches!(
            scan_bytes(bytes, &limits),
            Err(ImportError::FileTooLarge { .. })
        ));

        let limits = ZipLimits {
            max_total_bytes: 5,
            ..ZipLimits::default()
        };
        let bytes = build(&[("a", b"123"), ("b", b"456")]);
        assert_eq!(
            scan_bytes(bytes, &limits).err(),
            Some(ImportError::TotalTooLarge(5))
        );

        let limits = ZipLimits {
            max_archive_bytes: 10,
            ..ZipLimits::default()
        };
        assert_eq!(
            scan_bytes(build(&[("a", b"1")]), &limits).err(),
            Some(ImportError::ArchiveTooLarge(10))
        );
        assert_eq!(
            scan_bytes(b"not a zip".to_vec(), &ZipLimits::default()).err(),
            Some(ImportError::NotZip)
        );
        assert_eq!(
            scan_bytes(build(&[("__MACOSX/x", b"1")]), &ZipLimits::default()).err(),
            Some(ImportError::Empty)
        );
    }

    #[test]
    fn skips_symlinks() {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        writer
            .add_symlink("link.tex", "/etc/passwd", SimpleFileOptions::default())
            .unwrap();
        writer
            .start_file("main.tex", SimpleFileOptions::default())
            .unwrap();
        writer.write_all(b"x").unwrap();
        let bytes = writer.finish().unwrap().into_inner();
        let zip = scan_bytes(bytes, &ZipLimits::default()).unwrap();
        assert_eq!(zip.items.len(), 1);
        assert_eq!(zip.items[0].path_string(), "main.tex");
    }
}
