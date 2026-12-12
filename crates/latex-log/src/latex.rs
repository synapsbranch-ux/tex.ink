//! The TeX `.log`.

use std::sync::LazyLock;

use regex::Regex;

use crate::{Entry, Level, Tool, normalize_path};

#[derive(Debug, Clone, Copy)]
pub struct LatexOptions {
    /// TeX breaks log lines at `max_print_line` characters (79 by default).
    /// Lines of exactly this length are joined with the next one. `None`
    /// when the build raised `max_print_line` so nothing is wrapped.
    pub wrap_width: Option<usize>,
}

impl Default for LatexOptions {
    fn default() -> Self {
        Self {
            wrap_width: Some(79),
        }
    }
}

pub fn parse_latex(log: &str) -> Vec<Entry> {
    parse_latex_with(log, LatexOptions::default())
}

static FILE_LINE_ERROR: LazyLock<Regex> = LazyLock::new(|| {
    re(r"^((?:\.{1,2}/|/|[A-Za-z]:[\\/])?[^:\s()]+\.[A-Za-z][A-Za-z0-9]*):(\d+): (.*)$")
});
static LINE_MARK: LazyLock<Regex> = LazyLock::new(|| re(r"^l\.(\d+) ?(.*)$"));
static WARNING: LazyLock<Regex> =
    LazyLock::new(|| re(r"^((?:LaTeX|Package|Class|Module)(?: [^\s:]+)*) Warning: (.*)$"));
static INFO: LazyLock<Regex> =
    LazyLock::new(|| re(r"^((?:LaTeX|Package|Class|Module)(?: [^\s:]+)*) Info: "));
static ENGINE_WARNING: LazyLock<Regex> = LazyLock::new(|| {
    re(r"^(?:pdfTeX|LuaTeX|XeTeX|luaotfload|pdftex)(?: warning)?(?: \([^)]*\))?: ?(.*)$")
});
static ENGINE_WARNING_PREFIX: LazyLock<Regex> =
    LazyLock::new(|| re(r"^(?:pdfTeX|LuaTeX|XeTeX) warning"));
static BADBOX: LazyLock<Regex> =
    LazyLock::new(|| re(r"^((?:Over|Under)full \\[hv]box \([^)]*\)) (.*)$"));
static LINES_RANGE: LazyLock<Regex> = LazyLock::new(|| re(r"at lines? (\d+)(?:--(\d+))?"));
static INPUT_LINE: LazyLock<Regex> = LazyLock::new(|| re(r"\s*on input line (\d+)\.?"));
static MISSING_FILE: LazyLock<Regex> = LazyLock::new(|| re(r"File `([^']+)' not found"));

/// Builds a pattern written in this file. The tests force every pattern,
/// so a typo fails them rather than a compile in production.
pub(crate) fn re(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap_or_else(|error| panic!("invalid built-in pattern: {error}"))
}

pub fn parse_latex_with(log: &str, options: LatexOptions) -> Vec<Entry> {
    let lines = unwrap_lines(log, options.wrap_width);
    let mut parser = Parser {
        lines: &lines,
        files: Vec::new(),
        entries: Vec::new(),
    };
    parser.run();
    parser.entries
}

fn unwrap_lines(log: &str, width: Option<usize>) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    for line in log.lines() {
        let line = line.strip_suffix('\r').unwrap_or(line);
        current.push_str(line);
        let wrapped = width.is_some_and(|w| line.len() == w || line.chars().count() == w);
        if !wrapped {
            out.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

struct Parser<'a> {
    lines: &'a [String],
    /// Open groups: `Some(file)` for a file TeX is reading, `None` for a
    /// parenthesis that is not a file.
    files: Vec<Option<String>>,
    entries: Vec<Entry>,
}

impl Parser<'_> {
    fn current_file(&self) -> Option<String> {
        self.files.iter().rev().find_map(Clone::clone)
    }

    fn run(&mut self) {
        let mut i = 0;
        while i < self.lines.len() {
            let line = self.lines[i].as_str();
            i = if let Some(message) = line.strip_prefix("! ") {
                self.error(i, message.trim(), None, None)
            } else if let Some(caps) = FILE_LINE_ERROR.captures(line) {
                let file = normalize_path(&caps[1]);
                let number = caps[2].parse().ok();
                self.error(i, caps[3].trim(), Some(file), number)
            } else if let Some(caps) = WARNING.captures(line) {
                self.warning(i, &caps[1], &caps[2])
            } else if let Some(caps) = INFO.captures(line) {
                let name = caps[1].to_owned();
                self.skip_continuation(i + 1, &name)
            } else if let Some(caps) = BADBOX.captures(line) {
                self.badbox(i, &caps[1], &caps[2])
            } else if ENGINE_WARNING_PREFIX.is_match(line) {
                self.engine_warning(line);
                i + 1
            } else {
                self.track_files(line);
                i + 1
            };
        }
    }

    /// Records an error starting at line `start` and returns the next line
    /// to read: after TeX's context and help text.
    fn error(
        &mut self,
        start: usize,
        message: &str,
        file: Option<String>,
        line: Option<u32>,
    ) -> usize {
        if message.is_empty()
            || message == "Emergency stop."
            || message.starts_with("==> Fatal error occurred")
        {
            return start + 1;
        }
        let message = message
            .strip_prefix("LaTeX Error: ")
            .unwrap_or(message)
            .to_owned();
        let mut entry = Entry::new(Level::Error, Tool::Latex, message);
        entry.missing_file = MISSING_FILE
            .captures(&entry.message)
            .map(|caps| caps[1].to_owned());
        entry.file = file.or_else(|| self.current_file());
        entry.line = line;

        // TeX prints context (`<inserted text>`, `<argument>` …), then the
        // `l.<n>` line with the source up to the error and the rest of the
        // source line under it, then help text up to a blank line.
        let mut context = Vec::new();
        let mut next = start + 1;
        let window = (start + 40).min(self.lines.len());
        let mut found = None;
        for j in start + 1..window {
            let text = self.lines[j].as_str();
            if text.starts_with("! ") || FILE_LINE_ERROR.is_match(text) {
                break;
            }
            if let Some(caps) = LINE_MARK.captures(text) {
                found = Some(j);
                if entry.line.is_none() {
                    entry.line = caps[1].parse().ok();
                }
                context.push(text.to_owned());
                if let Some(after) = self.lines.get(j + 1)
                    && !after.trim().is_empty()
                {
                    context.push(after.trim_end().to_owned());
                }
                break;
            }
            if text.starts_with('<') || text.starts_with("Runaway") {
                context.push(text.trim_end().to_owned());
            }
        }
        if let Some(j) = found {
            next = j + 2;
            // Help text runs to the next blank line.
            while next < self.lines.len() && !self.lines[next].trim().is_empty() {
                if self.lines[next].starts_with("! ") {
                    break;
                }
                next += 1;
            }
        }
        if !context.is_empty() {
            entry.context = Some(context.join("\n"));
        }
        self.entries.push(entry);
        next
    }

    fn warning(&mut self, start: usize, source: &str, first: &str) -> usize {
        let tag = source.rsplit(' ').next().unwrap_or(source).to_owned();
        let prefix = format!("({tag})");
        let mut text = first.trim().to_owned();
        let mut next = start + 1;
        while let Some(line) = self.lines.get(next) {
            match line.strip_prefix(&prefix) {
                Some(rest) => {
                    text.push(' ');
                    text.push_str(rest.trim());
                    next += 1;
                }
                None => break,
            }
        }
        let mut entry = Entry::new(Level::Warning, Tool::Latex, String::new());
        if let Some(caps) = INPUT_LINE.captures_iter(&text).last() {
            entry.line = caps[1].parse().ok();
        }
        let text = INPUT_LINE.replace_all(&text, "").trim().to_owned();
        let text = if text.ends_with('.') || text.ends_with('!') || text.ends_with('?') {
            text
        } else {
            format!("{text}.")
        };
        entry.message = match source
            .strip_prefix("Package ")
            .or_else(|| source.strip_prefix("Class "))
        {
            Some(name) => format!("{name}: {text}"),
            None => text,
        };
        entry.file = self.current_file();
        self.entries.push(entry);
        next
    }

    fn skip_continuation(&mut self, mut next: usize, source: &str) -> usize {
        let tag = source.rsplit(' ').next().unwrap_or(source);
        let prefix = format!("({tag})");
        while self
            .lines
            .get(next)
            .is_some_and(|line| line.starts_with(&prefix))
        {
            next += 1;
        }
        next
    }

    fn badbox(&mut self, start: usize, what: &str, rest: &str) -> usize {
        let mut entry = Entry::new(Level::Typesetting, Tool::Latex, what.to_owned());
        if let Some(caps) = LINES_RANGE.captures(rest) {
            entry.line = caps[1].parse().ok();
        }
        entry.file = self.current_file();
        // The box's content follows, up to a blank line. It is typeset
        // text, so its parentheses are not files.
        let mut next = start + 1;
        let mut context = Vec::new();
        while next < self.lines.len() && !self.lines[next].trim().is_empty() && next < start + 20 {
            let text = self.lines[next].trim_end();
            if text.starts_with("! ") || WARNING.is_match(text) || BADBOX.is_match(text) {
                break;
            }
            if text != " []" && text != "[]" {
                context.push(text.to_owned());
            }
            next += 1;
        }
        if !context.is_empty() {
            entry.context = Some(context.join("\n"));
        }
        self.entries.push(entry);
        next
    }

    fn engine_warning(&mut self, line: &str) {
        if let Some(caps) = ENGINE_WARNING.captures(line) {
            let mut entry = Entry::new(Level::Warning, Tool::Latex, caps[1].trim().to_owned());
            entry.file = self.current_file();
            self.entries.push(entry);
        }
    }

    /// Follows TeX's `(file … )` groups to know which file is being read.
    fn track_files(&mut self, line: &str) {
        let bytes = line.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                b'(' => {
                    let (name, used) = file_token(&line[i + 1..]);
                    if looks_like_file(name) {
                        self.files.push(Some(normalize_path(name)));
                    } else {
                        self.files.push(None);
                    }
                    i += 1 + used;
                }
                b')' => {
                    self.files.pop();
                    i += 1;
                }
                _ => i += 1,
            }
        }
    }
}

/// The name right after an opening parenthesis: quoted, or up to a space
/// or parenthesis. Returns it and how many bytes it takes.
fn file_token(rest: &str) -> (&str, usize) {
    if let Some(quoted) = rest.strip_prefix('"') {
        return match quoted.find('"') {
            Some(end) => (&quoted[..end], end + 2),
            None => (quoted, rest.len()),
        };
    }
    let end = rest
        .find(|c: char| c.is_whitespace() || c == '(' || c == ')' || c == '[' || c == '{')
        .unwrap_or(rest.len());
    (&rest[..end], end)
}

fn looks_like_file(name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    let pathish = name.starts_with("./")
        || name.starts_with("../")
        || name.starts_with('/')
        || name.as_bytes().get(1..3) == Some(b":\\")
        || name.as_bytes().get(1..3) == Some(b":/");
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let has_extension = base.rsplit_once('.').is_some_and(|(stem, ext)| {
        !stem.is_empty()
            && ext.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
            && ext.chars().all(|c| c.is_ascii_alphanumeric())
    });
    pathish || has_extension
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn patterns_compile() {
        for re in [
            &FILE_LINE_ERROR,
            &LINE_MARK,
            &WARNING,
            &INFO,
            &ENGINE_WARNING,
            &ENGINE_WARNING_PREFIX,
            &BADBOX,
            &LINES_RANGE,
            &INPUT_LINE,
            &MISSING_FILE,
        ] {
            assert!(!re.as_str().is_empty());
        }
    }

    #[test]
    fn file_tokens() {
        assert!(looks_like_file("./main.aux"));
        assert!(looks_like_file("/usr/share/texlive/t1cmss.fd"));
        assert!(looks_like_file("chapters/intro.tex"));
        assert!(!looks_like_file("Font"));
        assert!(!looks_like_file("1.2"));
        assert!(!looks_like_file("see"));
        assert_eq!(file_token("\"./my file.tex\" rest"), ("./my file.tex", 15));
    }

    #[test]
    fn unwraps_lines_at_the_print_width() {
        let long = "x".repeat(79);
        let log = format!("{long}\nend\nnext");
        assert_eq!(
            unwrap_lines(&log, Some(79)),
            vec![format!("{long}end"), "next".into()]
        );
        assert_eq!(unwrap_lines(&log, None).len(), 3);
    }
}
