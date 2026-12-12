//! BibTeX and Biber `.blg` files.

use std::sync::LazyLock;

use regex::Regex;

use crate::latex::re;
use crate::{Entry, Level, Tool, normalize_path};

static BIBTEX_LOCATION: LazyLock<Regex> =
    LazyLock::new(|| re(r"^(.*?)-{2,3}line (\d+) of file (.+)$"));
static BIBTEX_WHILE: LazyLock<Regex> = LazyLock::new(|| re(r"^(.*?)---while reading file (.+)$"));
static BIBTEX_MISSING: LazyLock<Regex> =
    LazyLock::new(|| re(r"I couldn't open (?:database |style |auxiliary )?file (\S+)"));
static BIBER: LazyLock<Regex> = LazyLock::new(|| re(r"^\[\d+\] [^>]*> (WARN|ERROR) - (.*)$"));
static BIBER_SOURCE: LazyLock<Regex> = LazyLock::new(|| {
    re(r"(?:BibTeX subsystem|Entry [^ ]+)?.*?([^/\s,]+?)(?:_\d+\.utf8)?, line (\d+)")
});

pub fn parse_bibtex(blg: &str) -> Vec<Entry> {
    let lines: Vec<&str> = blg.lines().map(|l| l.trim_end_matches('\r')).collect();
    let mut entries = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        if let Some(message) = line.strip_prefix("Warning--") {
            let mut entry = Entry::new(Level::Warning, Tool::Bibtex, message.trim());
            if let Some(caps) = lines.get(i + 1).and_then(|l| BIBTEX_LOCATION.captures(l))
                && caps[1].trim().is_empty()
            {
                entry.line = caps[2].parse().ok();
                entry.file = Some(normalize_path(&caps[3]));
                i += 1;
            }
            entries.push(entry);
        } else if let Some(caps) = BIBTEX_LOCATION.captures(line) {
            let own = caps[1].trim();
            // The message is either before the dashes or on the line above.
            let message = if own.is_empty() {
                i.checked_sub(1).map_or("", |p| lines[p].trim())
            } else {
                own
            };
            let mut entry = Entry::new(Level::Error, Tool::Bibtex, message);
            entry.line = caps[2].parse().ok();
            entry.file = Some(normalize_path(&caps[3]));
            entry.missing_file = BIBTEX_MISSING.captures(message).map(|m| m[1].to_owned());
            // TeX-style context follows as lines starting with " : ".
            let mut context = Vec::new();
            while let Some(next) = lines.get(i + 1)
                && next.starts_with(" : ")
            {
                context.push(next.to_string());
                i += 1;
            }
            if !context.is_empty() {
                entry.context = Some(context.join("\n"));
            }
            entries.push(entry);
        } else if let Some(caps) = BIBTEX_WHILE.captures(line) {
            let own = caps[1].trim();
            let message = if own.is_empty() {
                i.checked_sub(1).map_or("", |p| lines[p].trim())
            } else {
                own
            };
            let mut entry = Entry::new(Level::Error, Tool::Bibtex, message);
            entry.file = Some(normalize_path(&caps[2]));
            entry.missing_file = BIBTEX_MISSING.captures(message).map(|m| m[1].to_owned());
            entries.push(entry);
        }
        i += 1;
    }
    entries
}

pub fn parse_biber(blg: &str) -> Vec<Entry> {
    blg.lines()
        .filter_map(|line| BIBER.captures(line.trim_end_matches('\r')))
        .map(|caps| {
            let level = if &caps[1] == "ERROR" {
                Level::Error
            } else {
                Level::Warning
            };
            let message = caps[2].trim();
            let mut entry = Entry::new(level, Tool::Biber, message);
            if let Some(source) = BIBER_SOURCE.captures(message) {
                entry.file = Some(source[1].to_owned());
                entry.line = source[2].parse().ok();
            }
            entry
        })
        .collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn biber_syntax_errors_point_at_the_bib_file() {
        let blg = "[95] Utils.pm:209> ERROR - BibTeX subsystem: /tmp/biber_tmp_x/refs.bib_1234.utf8, line 4, syntax error: at end of input, expected end of entry (\"}\" or \")\") (skipping to next \"@\")\n";
        let entries = parse_biber(blg);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].level, Level::Error);
        assert_eq!(entries[0].file.as_deref(), Some("refs.bib"));
        assert_eq!(entries[0].line, Some(4));
    }

    #[test]
    fn bibtex_syntax_errors() {
        let blg = "I was expecting a `,' or a `}'---line 5 of file refs.bib\n :   title = {Missing comma}\n :   \n";
        let entries = parse_bibtex(blg);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].message, "I was expecting a `,' or a `}'");
        assert_eq!(entries[0].line, Some(5));
        assert_eq!(entries[0].file.as_deref(), Some("refs.bib"));
        assert!(
            entries[0]
                .context
                .as_deref()
                .unwrap()
                .contains("Missing comma")
        );
    }
}
