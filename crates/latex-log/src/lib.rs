//! Turns the logs of a LaTeX build into a list of problems the editor can
//! show and jump to: errors, warnings and box warnings, each with the file
//! and line it concerns when the log says so.
//!
//! [`parse_latex`] reads a `.log` from pdfTeX, XeTeX or LuaTeX, in normal or
//! `-file-line-error` mode. [`parse_bibtex`] reads a BibTeX `.blg` and
//! [`parse_biber`] a Biber `.blg`.

mod bib;
mod latex;

use serde::Serialize;
use utoipa::ToSchema;

pub use bib::{parse_biber, parse_bibtex};
pub use latex::{LatexOptions, parse_latex, parse_latex_with};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Error,
    Warning,
    /// Overfull and underfull boxes.
    Typesetting,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum Tool {
    Latex,
    Bibtex,
    Biber,
}

/// One problem found in a log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
pub struct Entry {
    pub level: Level,
    pub tool: Tool,
    /// The message, on one line.
    pub message: String,
    /// File the problem is in, relative to the project when it is a project
    /// file (`chapters/intro.tex`), absolute for TeX Live files.
    pub file: Option<String>,
    pub line: Option<u32>,
    /// Context lines TeX printed with the error, such as the source excerpt.
    pub context: Option<String>,
    /// A file TeX could not find, such as `tikz-cd.sty`, so the editor can
    /// suggest a package.
    pub missing_file: Option<String>,
}

impl Entry {
    fn new(level: Level, tool: Tool, message: impl Into<String>) -> Self {
        Self {
            level,
            tool,
            message: message.into(),
            file: None,
            line: None,
            context: None,
            missing_file: None,
        }
    }
}

/// Errors first, then warnings, then box warnings, each in log order.
pub fn sorted(mut entries: Vec<Entry>) -> Vec<Entry> {
    entries.sort_by_key(|e| e.level);
    entries
}

/// Removes `./` from project-relative paths.
fn normalize_path(path: &str) -> String {
    let path = path.trim().trim_matches('"');
    let mut path = path;
    while let Some(rest) = path.strip_prefix("./") {
        path = rest;
    }
    path.to_owned()
}
