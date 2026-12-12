//! Writes a project as a zip archive.

use std::io::{Seek, Write};

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

/// Streams files `(path, bytes)` into a zip. Already-compressed formats are
/// stored without recompression.
pub struct ZipBuilder<W: Write + Seek> {
    writer: ZipWriter<W>,
}

impl<W: Write + Seek> ZipBuilder<W> {
    pub fn new(inner: W) -> Self {
        Self {
            writer: ZipWriter::new(inner),
        }
    }

    pub fn add_dir(&mut self, path: &str) -> zip::result::ZipResult<()> {
        self.writer
            .add_directory(path, SimpleFileOptions::default())
    }

    pub fn add_file(&mut self, path: &str, data: &[u8]) -> zip::result::ZipResult<()> {
        let lower = path.to_ascii_lowercase();
        let stored = [
            ".png", ".jpg", ".jpeg", ".gif", ".pdf", ".zip", ".gz", ".webp",
        ]
        .iter()
        .any(|e| lower.ends_with(e));
        let method = if stored {
            CompressionMethod::Stored
        } else {
            CompressionMethod::Deflated
        };
        let options = SimpleFileOptions::default()
            .compression_method(method)
            .large_file(data.len() as u64 > u32::MAX as u64);
        self.writer.start_file(path, options)?;
        self.writer.write_all(data)?;
        Ok(())
    }

    pub fn finish(self) -> zip::result::ZipResult<W> {
        self.writer.finish()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::io::Cursor;

    use super::*;
    use crate::zip_import::{ZipLimits, scan};

    #[test]
    fn exported_zip_imports_back() {
        let mut builder = ZipBuilder::new(Cursor::new(Vec::new()));
        builder
            .add_file("main.tex", b"\\documentclass{article}")
            .unwrap();
        builder.add_dir("figs/").unwrap();
        builder.add_file("figs/a.png", b"png").unwrap();
        let bytes = builder.finish().unwrap().into_inner();
        let len = bytes.len() as u64;
        let zip = scan(Cursor::new(bytes), len, &ZipLimits::default()).unwrap();
        let paths: Vec<_> = zip.items.iter().map(|i| i.path_string()).collect();
        assert_eq!(paths, ["main.tex", "figs/a.png"]);
    }
}
