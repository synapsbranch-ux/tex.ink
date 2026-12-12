//! SyncTeX reader for jumps between the source and the PDF.
//!
//! Reads the `.synctex.gz` file a build writes and answers two questions:
//! where in the PDF a source line was typeset ([`Synctex::forward`]), and
//! which source line produced a point of the PDF ([`Synctex::inverse`]).
//! Positions are in PDF points (1/72 inch) from the top-left corner of the
//! page, as PDF viewers in the browser use them.
//!
//! Input file names in SyncTeX are absolute paths on the build machine;
//! [`project_path`] maps them back to project paths.

use std::collections::HashMap;
use std::io::Read;

use serde::Serialize;
use utoipa::ToSchema;

/// Scaled points per PDF point: 65536 sp per TeX point, 72.27 TeX points
/// per 72 PDF points.
const SP_PER_BP: f64 = 65536.0 * 72.27 / 72.0;
/// Largest decompressed file read, against a gzip bomb.
const MAX_SIZE: u64 = 256 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum SynctexError {
    #[error("unreadable SyncTeX file: {0}")]
    Io(#[from] std::io::Error),
    #[error("not a SyncTeX file")]
    Format,
    #[error("SyncTeX file too large")]
    TooLarge,
}

/// A rectangle on a page, in PDF points from the page's top-left corner.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, ToSchema)]
pub struct Rect {
    pub page: u32,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// A source position: the input's name as SyncTeX recorded it and a
/// 1-based line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    pub input: String,
    pub line: u32,
}

#[derive(Debug, Clone, Copy)]
struct Record {
    tag: u32,
    line: u32,
    h: f64,
}

#[derive(Debug, Clone)]
struct HBox {
    tag: u32,
    line: u32,
    h: f64,
    /// Baseline.
    v: f64,
    width: f64,
    height: f64,
    depth: f64,
    /// Leaf nodes directly inside the box, left to right.
    records: Vec<Record>,
}

impl HBox {
    fn rect(&self, page: u32) -> Rect {
        Rect {
            page,
            x: self.h,
            y: self.v - self.height,
            width: self.width,
            height: self.height + self.depth,
        }
    }

    /// Distance from a point to the box, 0 inside. Vertical distance
    /// weighs more: lines are what a click aims at.
    fn distance(&self, x: f64, y: f64) -> f64 {
        let dx = if x < self.h {
            self.h - x
        } else if x > self.h + self.width {
            x - self.h - self.width
        } else {
            0.0
        };
        let (top, bottom) = (self.v - self.height, self.v + self.depth);
        let dy = if y < top {
            top - y
        } else if y > bottom {
            y - bottom
        } else {
            0.0
        };
        dy * 4.0 + dx
    }

    fn mentions(&self, tag: u32, line: u32) -> bool {
        (self.tag == tag && self.line == line)
            || self.records.iter().any(|r| r.tag == tag && r.line == line)
    }
}

#[derive(Debug, Default)]
pub struct Synctex {
    inputs: HashMap<u32, String>,
    /// Page number to its horizontal boxes.
    pages: HashMap<u32, Vec<HBox>>,
}

struct Scale {
    unit: f64,
    magnification: f64,
    x_offset: f64,
    y_offset: f64,
}

impl Scale {
    fn x(&self, raw: f64) -> f64 {
        (raw * self.unit * self.magnification + self.x_offset) / SP_PER_BP
    }
    fn y(&self, raw: f64) -> f64 {
        (raw * self.unit * self.magnification + self.y_offset) / SP_PER_BP
    }
    fn len(&self, raw: f64) -> f64 {
        raw * self.unit * self.magnification / SP_PER_BP
    }
}

/// `tag,line[,column]` then `:h,v` then optionally `:W,H,D` or `:W`.
fn fields(rest: &str) -> Option<(u32, u32, Vec<f64>)> {
    let mut parts = rest.split(':');
    let mut link = parts.next()?.split(',');
    let tag = link.next()?.parse().ok()?;
    let line = link.next()?.parse().ok()?;
    let mut numbers = Vec::with_capacity(5);
    for part in parts {
        for n in part.split(',') {
            numbers.push(n.trim().parse::<f64>().ok()?);
        }
    }
    Some((tag, line, numbers))
}

impl Synctex {
    /// Reads a gzip-compressed SyncTeX file.
    pub fn from_gzip(data: &[u8]) -> Result<Self, SynctexError> {
        let mut text = Vec::new();
        flate2::read::GzDecoder::new(data)
            .take(MAX_SIZE + 1)
            .read_to_end(&mut text)?;
        if text.len() as u64 > MAX_SIZE {
            return Err(SynctexError::TooLarge);
        }
        Self::parse(&String::from_utf8_lossy(&text))
    }

    /// Reads an uncompressed SyncTeX file.
    pub fn parse(text: &str) -> Result<Self, SynctexError> {
        let mut lines = text.lines();
        if !lines
            .next()
            .is_some_and(|l| l.starts_with("SyncTeX Version:"))
        {
            return Err(SynctexError::Format);
        }
        let mut synctex = Synctex::default();
        let mut scale = Scale {
            unit: 1.0,
            magnification: 1.0,
            x_offset: 0.0,
            y_offset: 0.0,
        };
        let mut page: Option<u32> = None;
        // Open boxes: `Some(index)` for an hbox of the current page, `None`
        // for a vbox.
        let mut stack: Vec<Option<usize>> = Vec::new();
        let mut in_content = false;

        for line in lines {
            if let Some(input) = line.strip_prefix("Input:") {
                if let Some((tag, name)) = input.split_once(':')
                    && let Ok(tag) = tag.parse()
                {
                    synctex.inputs.insert(tag, name.to_owned());
                }
                continue;
            }
            if !in_content {
                let number = |s: &str| s.trim().parse::<f64>().ok();
                if let Some(v) = line.strip_prefix("Unit:").and_then(number) {
                    scale.unit = v;
                } else if let Some(v) = line.strip_prefix("Magnification:").and_then(number) {
                    scale.magnification = if v > 0.0 { v / 1000.0 } else { 1.0 };
                } else if let Some(v) = line.strip_prefix("X Offset:").and_then(number) {
                    scale.x_offset = v;
                } else if let Some(v) = line.strip_prefix("Y Offset:").and_then(number) {
                    scale.y_offset = v;
                } else if line.starts_with("Content:") {
                    in_content = true;
                }
                continue;
            }
            if line.starts_with("Postamble:") {
                break;
            }
            let Some(kind) = line.chars().next() else {
                continue;
            };
            let rest = &line[kind.len_utf8()..];
            match kind {
                '{' => {
                    page = rest.trim().parse().ok();
                    stack.clear();
                }
                '}' => {
                    page = None;
                    stack.clear();
                }
                '[' => stack.push(None),
                ']' | ')' => {
                    stack.pop();
                }
                '(' => {
                    let Some(number) = page else { continue };
                    let Some((tag, line, n)) = fields(rest) else {
                        stack.push(None);
                        continue;
                    };
                    let boxes = synctex.pages.entry(number).or_default();
                    if n.len() >= 5 {
                        boxes.push(HBox {
                            tag,
                            line,
                            h: scale.x(n[0]),
                            v: scale.y(n[1]),
                            width: scale.len(n[2]),
                            height: scale.len(n[3]),
                            depth: scale.len(n[4]),
                            records: Vec::new(),
                        });
                        stack.push(Some(boxes.len() - 1));
                    } else {
                        stack.push(None);
                    }
                }
                'x' | 'g' | 'k' | '$' | 'h' | 'v' | 'r' => {
                    let (Some(number), Some(Some(open))) = (page, stack.last().copied()) else {
                        continue;
                    };
                    let Some((tag, line, n)) = fields(rest) else {
                        continue;
                    };
                    let Some(h) = n.first() else { continue };
                    if let Some(hbox) = synctex.pages.get_mut(&number).and_then(|b| b.get_mut(open))
                    {
                        hbox.records.push(Record {
                            tag,
                            line,
                            h: scale.x(*h),
                        });
                    }
                }
                _ => {}
            }
        }
        if !in_content {
            return Err(SynctexError::Format);
        }
        Ok(synctex)
    }

    /// Input tags and names as SyncTeX recorded them.
    pub fn inputs(&self) -> impl Iterator<Item = (u32, &str)> {
        self.inputs.iter().map(|(t, n)| (*t, n.as_str()))
    }

    /// Where `line` (1-based) of the input `tag` was typeset: one rectangle
    /// per line box, in page order. A line that produced nothing maps to
    /// the next line that did, or else the last one before it.
    pub fn forward(&self, tag: u32, line: u32) -> Vec<Rect> {
        let mut lines: Vec<u32> = self
            .pages
            .values()
            .flatten()
            .flat_map(|b| {
                b.records
                    .iter()
                    .map(|r| (r.tag, r.line))
                    .chain([(b.tag, b.line)])
            })
            .filter(|(t, l)| *t == tag && *l > 0)
            .map(|(_, l)| l)
            .collect();
        lines.sort_unstable();
        lines.dedup();
        let target = match lines.iter().find(|l| **l >= line) {
            Some(l) => *l,
            None => match lines.last() {
                Some(l) => *l,
                None => return Vec::new(),
            },
        };
        let mut rects: Vec<Rect> = self
            .pages
            .iter()
            .flat_map(|(page, boxes)| {
                boxes
                    .iter()
                    .filter(|b| b.mentions(tag, target))
                    .map(|b| b.rect(*page))
            })
            .collect();
        rects.sort_by(|a, b| {
            (a.page, a.y, a.x)
                .partial_cmp(&(b.page, b.y, b.x))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        rects.dedup();
        rects
    }

    /// The source line typeset nearest to a point of a page.
    pub fn inverse(&self, page: u32, x: f64, y: f64) -> Option<Location> {
        let boxes = self.pages.get(&page)?;
        let nearest = boxes
            .iter()
            .filter(|b| !b.records.is_empty())
            .min_by(|a, b| {
                let key = |h: &HBox| (h.distance(x, y), h.width * (h.height + h.depth));
                key(a)
                    .partial_cmp(&key(b))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })?;
        let record = nearest
            .records
            .iter()
            .filter(|r| r.h <= x && r.line > 0 && self.inputs.contains_key(&r.tag))
            .max_by(|a, b| a.h.partial_cmp(&b.h).unwrap_or(std::cmp::Ordering::Equal))
            .or_else(|| {
                nearest
                    .records
                    .iter()
                    .find(|r| r.line > 0 && self.inputs.contains_key(&r.tag))
            });
        let (tag, line) = match record {
            Some(r) => (r.tag, r.line),
            None => (nearest.tag, nearest.line),
        };
        Some(Location {
            input: self.inputs.get(&tag)?.clone(),
            line,
        })
    }

    /// The tag of the input that is the project file `path`.
    pub fn tag_for<'a>(
        &self,
        path: &str,
        project_paths: impl IntoIterator<Item = &'a str>,
    ) -> Option<u32> {
        let paths: Vec<&str> = project_paths.into_iter().collect();
        self.inputs
            .iter()
            .filter(|(_, name)| project_path(name, paths.iter().copied()) == Some(path))
            .map(|(tag, _)| *tag)
            .min()
    }
}

/// The project path an input name refers to: the longest project path the
/// normalized name ends with, on a path boundary. `None` for files outside
/// the project, such as class files.
pub fn project_path<'a>(
    input: &str,
    project_paths: impl IntoIterator<Item = &'a str>,
) -> Option<&'a str> {
    let normalized = input.replace("/./", "/");
    let normalized = normalized.strip_prefix("./").unwrap_or(&normalized);
    project_paths
        .into_iter()
        .filter(|p| {
            normalized == *p
                || normalized
                    .strip_suffix(p)
                    .is_some_and(|before| before.ends_with('/'))
        })
        .max_by_key(|p| p.len())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn fields_parse() {
        assert_eq!(fields("1,3:10,20").unwrap(), (1, 3, vec![10.0, 20.0]));
        assert_eq!(
            fields("6,2:1,2:3,4,5").unwrap(),
            (6, 2, vec![1.0, 2.0, 3.0, 4.0, 5.0])
        );
        assert_eq!(fields("1,4,7:10,20").unwrap().1, 4);
        assert!(fields("x").is_none());
    }

    #[test]
    fn paths_map_on_boundaries() {
        let paths = ["main.tex", "chap/one.tex", "one.tex"];
        assert_eq!(
            project_path("/project/./chap/one.tex", paths),
            Some("chap/one.tex")
        );
        assert_eq!(project_path("/project/./one.tex", paths), Some("one.tex"));
        assert_eq!(project_path("./main.tex", paths), Some("main.tex"));
        assert_eq!(project_path("/x/notmain.tex", paths), None);
        assert_eq!(project_path("/usr/share/texlive/article.cls", paths), None);
    }

    #[test]
    fn rejects_other_files() {
        assert!(Synctex::parse("hello").is_err());
        assert!(Synctex::from_gzip(b"not gzip").is_err());
    }
}
