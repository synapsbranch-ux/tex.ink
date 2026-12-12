//! Direct edits by the server (the AI agent in live mode, and undoing its
//! turn): the difference between two versions of a document is applied to
//! the live text, moved past what people typed meanwhile, as a series of
//! small updates so editors watch the text appear.

use uuid::Uuid;
use yrs::{Doc, ReadTxn, Text, Transact, WriteTxn};

use crate::suggestions::{Hunk, hunks};
use crate::text::text_name;

/// Most updates one change is split into when it is typed out.
const MAX_CHUNKS: usize = 24;

#[derive(Debug, Default)]
pub struct Applied {
    /// Updates to append to the collaboration log, in order.
    pub updates: Vec<Vec<u8>>,
    /// Changes left out because people edited the same lines meanwhile.
    pub conflicts: usize,
    /// Where the first applied change starts in the new text (bytes).
    pub first: Option<u32>,
    /// Changed hunks applied.
    pub applied: usize,
}

/// Moves `from..to` of `base` past the `concurrent` changes that turned
/// `base` into the current text; `None` when the range touches one of them.
pub fn place(concurrent: &[Hunk], from: u32, to: u32) -> Option<(u32, u32)> {
    let mut shift: i64 = 0;
    for c in concurrent {
        let touches = if from == to {
            c.from < from && from < c.to
        } else {
            c.from < to && from < c.to || (c.from == c.to && from < c.from && c.from < to)
        };
        if touches {
            return None;
        }
        if c.to <= from && !(c.from == c.to && c.from == from && from != to) {
            shift += i64::from(u32::try_from(c.insert.len()).unwrap_or(u32::MAX))
                - i64::from(c.to - c.from);
        }
    }
    let f = u32::try_from(i64::from(from) + shift).ok()?;
    let t = u32::try_from(i64::from(to) + shift).ok()?;
    Some((f, t))
}

/// Pieces of `insert` to type one after another: whole lines, grouped so
/// there are at most [`MAX_CHUNKS`].
fn chunks(insert: &str) -> Vec<&str> {
    let lines: Vec<&str> = insert.split_inclusive('\n').collect();
    if lines.len() <= MAX_CHUNKS {
        return lines;
    }
    let per = lines.len().div_ceil(MAX_CHUNKS);
    let mut out = Vec::new();
    let mut start = 0usize;
    for group in lines.chunks(per) {
        let len: usize = group.iter().map(|l| l.len()).sum();
        out.push(&insert[start..start + len]);
        start += len;
    }
    out
}

/// Applies the change from `base` to `target` to the document's live text.
/// With `typed`, insertions arrive line by line as separate updates.
pub fn apply(doc: &Doc, file: Uuid, base: &str, target: &str, typed: bool) -> Applied {
    let current = crate::text::read(doc, file);
    let concurrent = if current == base {
        Vec::new()
    } else {
        hunks(base, &current)
    };
    let mut out = Applied::default();
    // Offsets move as earlier changes land.
    let mut delta: i64 = 0;
    let name = text_name(file);
    for hunk in hunks(base, target) {
        let Some((from, to)) = place(&concurrent, hunk.from, hunk.to) else {
            out.conflicts += 1;
            continue;
        };
        let (Ok(from), Ok(to)) = (
            u32::try_from(i64::from(from) + delta),
            u32::try_from(i64::from(to) + delta),
        ) else {
            out.conflicts += 1;
            continue;
        };
        out.first.get_or_insert(from);
        out.applied += 1;
        let pieces = if typed {
            chunks(&hunk.insert)
        } else {
            vec![hunk.insert.as_str()]
        };
        let mut at = from;
        let mut removed = to == from;
        for piece in pieces {
            let before = doc.transact().state_vector();
            {
                let mut txn = doc.transact_mut();
                let text = txn.get_or_insert_text(name.as_str());
                if !removed {
                    text.remove_range(&mut txn, from, to - from);
                    removed = true;
                }
                if !piece.is_empty() {
                    text.insert(&mut txn, at, piece);
                }
            }
            at += u32::try_from(piece.len()).unwrap_or(0);
            out.updates
                .push(doc.transact().encode_state_as_update_v1(&before));
        }
        if !removed {
            let before = doc.transact().state_vector();
            {
                let mut txn = doc.transact_mut();
                let text = txn.get_or_insert_text(name.as_str());
                text.remove_range(&mut txn, from, to - from);
            }
            out.updates
                .push(doc.transact().encode_state_as_update_v1(&before));
        }
        delta += i64::try_from(hunk.insert.len()).unwrap_or(0) - i64::from(to - from);
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use yrs::Update;
    use yrs::updates::decoder::Decode;

    fn doc_from(update: &[u8]) -> Doc {
        let doc = Doc::new();
        let mut txn = doc.transact_mut();
        txn.apply_update(Update::decode_v1(update).unwrap())
            .unwrap();
        drop(txn);
        doc
    }

    fn doc_with(file: Uuid, text: &str) -> Doc {
        doc_from(&crate::text::new_document_update(file, text))
    }

    #[test]
    fn applies_changes_line_by_line() {
        let file = Uuid::now_v7();
        let base = "a\nb\nc\n";
        let start = crate::text::new_document_update(file, base);
        let doc = doc_from(&start);
        let target = "a\nB1\nB2\nB3\nc\nd\n";
        let applied = apply(&doc, file, base, target, true);
        assert_eq!(crate::text::read(&doc, file), target);
        assert_eq!(applied.applied, 2);
        assert_eq!(applied.first, Some(2));
        // b replaced (delete + 3 lines), d appended.
        assert_eq!(applied.updates.len(), 4);
        // The updates replay to the same text on another copy.
        let other = doc_from(&start);
        for u in &applied.updates {
            let mut txn = other.transact_mut();
            txn.apply_update(Update::decode_v1(u).unwrap()).unwrap();
        }
        assert_eq!(crate::text::read(&other, file), target);
    }

    #[test]
    fn moves_past_concurrent_edits_and_skips_conflicts() {
        let file = Uuid::now_v7();
        let base = "one\ntwo\nthree\nfour\n";
        // Someone added a line at the top and changed "four" meanwhile.
        let doc = doc_with(file, "zero\none\ntwo\nthree\nFOUR\n");
        let target = "one\n2\nthree\nfour!\n";
        let applied = apply(&doc, file, base, target, false);
        assert_eq!(applied.conflicts, 1);
        assert_eq!(crate::text::read(&doc, file), "zero\none\n2\nthree\nFOUR\n");
    }

    #[test]
    fn many_lines_are_grouped() {
        let text: String = (0..100).map(|i| format!("line {i}\n")).collect();
        let pieces = chunks(&text);
        assert!(pieces.len() <= MAX_CHUNKS);
        assert_eq!(pieces.concat(), text);
    }
}
