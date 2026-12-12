//! Suggestions (tracked changes) live in the project document, in the shared
//! map `suggestions`: one entry per suggestion, keyed by its id, holding a
//! JSON string. The text itself is untouched until an editor accepts.
//!
//! A suggestion replaces the range `start..end` of one document with
//! `insert`. A pure insertion has an empty range; a pure deletion has an
//! empty `insert`. `start` and `end` are Yjs relative positions (base64 of
//! the v1 encoding), so the range follows the text as others edit it.
//!
//! Editors write entries directly through Yjs. Reviewers cannot change the
//! document, so they send `suggest` and `unsuggest` events and the server
//! writes the entry for them, after checking it ([`upsert`]). The AI agent
//! and MCP use [`create`] on the server.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use yrs::updates::decoder::Decode;
use yrs::updates::encoder::Encode;
use yrs::{
    Assoc, Doc, IndexedSequence, Map, MapRef, Out, ReadTxn, StateVector, StickyIndex, Text,
    Transact, WriteTxn,
};

use crate::text::text_name;

/// Name of the shared map holding suggestions.
pub const MAP: &str = "suggestions";
/// Longest proposed text.
pub const MAX_INSERT_CHARS: usize = 100_000;
/// Most suggestions in one project.
pub const MAX_SUGGESTIONS: u32 = 10_000;

/// One suggestion as stored (JSON) and sent in events.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Suggestion {
    pub id: Uuid,
    /// The document (entry id) it applies to.
    pub file: Uuid,
    /// Relative position of the range start, base64.
    pub start: String,
    /// Relative position of the range end, base64.
    pub end: String,
    /// Proposed replacement text.
    pub insert: String,
    pub author_id: Uuid,
    pub author_name: String,
    /// Milliseconds since the epoch.
    pub created_at: i64,
    /// `ai` for suggestions made by the AI agent for `author_id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SuggestionError {
    #[error("the document does not exist")]
    NoDocument,
    #[error("the position is not in that document")]
    BadPosition,
    #[error("the suggestion's end is before its start")]
    Reversed,
    #[error("the proposed text is too long")]
    TooLong,
    #[error("the suggestion belongs to someone else")]
    NotYours,
    #[error("this project has too many open suggestions")]
    TooMany,
    #[error("a suggestion must change something")]
    Empty,
}

fn encode_index(index: &StickyIndex) -> String {
    STANDARD.encode(index.encode_v1())
}

fn decode_index(value: &str) -> Result<StickyIndex, SuggestionError> {
    let bytes = STANDARD
        .decode(value)
        .map_err(|_| SuggestionError::BadPosition)?;
    StickyIndex::decode_v1(&bytes).map_err(|_| SuggestionError::BadPosition)
}

/// Where a suggestion's range is now, as character offsets in its document.
pub fn resolve<T: ReadTxn>(
    txn: &T,
    suggestion: &Suggestion,
) -> Result<(u32, u32), SuggestionError> {
    let text = txn
        .get_text(text_name(suggestion.file).as_str())
        .ok_or(SuggestionError::NoDocument)?;
    let branch = yrs::branch::BranchPtr::from(AsRef::<yrs::branch::Branch>::as_ref(&text));
    let offset = |value: &str| -> Result<u32, SuggestionError> {
        let index = decode_index(value)?;
        let offset = index.get_offset(txn).ok_or(SuggestionError::BadPosition)?;
        if offset.branch != branch {
            return Err(SuggestionError::BadPosition);
        }
        Ok(offset.index)
    };
    let (from, to) = (offset(&suggestion.start)?, offset(&suggestion.end)?);
    if to < from {
        return Err(SuggestionError::Reversed);
    }
    Ok((from, to))
}

/// Every suggestion in the project.
pub fn list(doc: &Doc) -> Vec<Suggestion> {
    let txn = doc.transact();
    let Some(map) = txn.get_map(MAP) else {
        return Vec::new();
    };
    let mut all: Vec<Suggestion> = map
        .iter(&txn)
        .filter_map(|(_, value)| match value {
            Out::Any(yrs::Any::String(json)) => serde_json::from_str(&json).ok(),
            _ => None,
        })
        .collect();
    all.sort_by_key(|s| (s.created_at, s.id));
    all
}

fn get(map: &MapRef, txn: &impl ReadTxn, id: Uuid) -> Option<Suggestion> {
    match map.get(txn, &id.to_string()) {
        Some(Out::Any(yrs::Any::String(json))) => serde_json::from_str(&json).ok(),
        _ => None,
    }
}

/// Writes a suggestion sent by `user` (a reviewer's `suggest` event) after
/// checking it: its positions lie in its document, the range is ordered,
/// the text is not too long, and an existing entry with this id is the
/// user's own. Returns the update to store and broadcast.
pub fn upsert(
    doc: &Doc,
    user: Uuid,
    mut suggestion: Suggestion,
) -> Result<Vec<u8>, SuggestionError> {
    if suggestion.insert.chars().count() > MAX_INSERT_CHARS {
        return Err(SuggestionError::TooLong);
    }
    suggestion.author_id = user;
    suggestion.author_name = suggestion.author_name.chars().take(100).collect();
    suggestion.origin = suggestion.origin.filter(|o| o == "ai");
    let before = doc.transact().state_vector();
    {
        let mut txn = doc.transact_mut();
        let map = txn.get_or_insert_map(MAP);
        let (from, to) = resolve(&txn, &suggestion)?;
        if from == to && suggestion.insert.is_empty() {
            return Err(SuggestionError::Empty);
        }
        match get(&map, &txn, suggestion.id) {
            Some(existing) if existing.author_id != user => return Err(SuggestionError::NotYours),
            Some(existing) => suggestion.created_at = existing.created_at,
            None if map.len(&txn) >= MAX_SUGGESTIONS => return Err(SuggestionError::TooMany),
            None => {}
        }
        let json = serde_json::to_string(&suggestion).unwrap_or_default();
        map.insert(&mut txn, suggestion.id.to_string(), json);
    }
    Ok(doc.transact().encode_state_as_update_v1(&before))
}

/// Removes `user`'s own suggestion (a reviewer withdrawing it). Returns the
/// update, or `None` when there was nothing of theirs to remove.
pub fn withdraw(doc: &Doc, user: Uuid, id: Uuid) -> Result<Option<Vec<u8>>, SuggestionError> {
    let before = doc.transact().state_vector();
    {
        let mut txn = doc.transact_mut();
        let map = txn.get_or_insert_map(MAP);
        match get(&map, &txn, id) {
            None => return Ok(None),
            Some(existing) if existing.author_id != user => return Err(SuggestionError::NotYours),
            Some(_) => {
                map.remove(&mut txn, &id.to_string());
            }
        }
    }
    Ok(Some(doc.transact().encode_state_as_update_v1(&before)))
}

/// What a new server-side suggestion proposes.
#[derive(Debug, Clone)]
pub struct NewSuggestion<'a> {
    pub file: Uuid,
    /// Offsets of the replaced range in the document's units (UTF-8 bytes).
    pub from: u32,
    pub to: u32,
    pub insert: &'a str,
    pub author_id: Uuid,
    pub author_name: &'a str,
    pub origin: Option<&'a str>,
}

/// Creates a suggestion from character offsets (AI agent, MCP). Returns its
/// id and the update.
pub fn create(doc: &Doc, new: &NewSuggestion<'_>) -> Result<(Uuid, Vec<u8>), SuggestionError> {
    let (start, end) = {
        let txn = doc.transact();
        let text = txn
            .get_text(text_name(new.file).as_str())
            .ok_or(SuggestionError::NoDocument)?;
        let len = text.len(&txn);
        if new.from > new.to {
            return Err(SuggestionError::Reversed);
        }
        if new.to > len {
            return Err(SuggestionError::BadPosition);
        }
        // An empty range sticks to the character before it, so text typed
        // right after does not slip inside; a range sticks to its own text.
        let start_assoc = if new.from == new.to {
            Assoc::Before
        } else {
            Assoc::After
        };
        let start = text
            .sticky_index(&txn, new.from, start_assoc)
            .ok_or(SuggestionError::BadPosition)?;
        let end = text
            .sticky_index(&txn, new.to, Assoc::Before)
            .ok_or(SuggestionError::BadPosition)?;
        (encode_index(&start), encode_index(&end))
    };
    let id = Uuid::now_v7();
    let suggestion = Suggestion {
        id,
        file: new.file,
        start,
        end,
        insert: new.insert.to_owned(),
        author_id: new.author_id,
        author_name: new.author_name.to_owned(),
        created_at: time::OffsetDateTime::now_utc().unix_timestamp() * 1000,
        origin: new.origin.map(str::to_owned),
    };
    let update = upsert(doc, new.author_id, suggestion)?;
    Ok((id, update))
}

/// One changed region between two texts: `from..to` (offsets in the
/// document's units, UTF-8 bytes here) of the old text becomes `insert`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hunk {
    pub from: u32,
    pub to: u32,
    pub insert: String,
}

fn lines(text: &str) -> Vec<&str> {
    text.split_inclusive('\n').collect()
}

/// The changes, by whole lines, that turn `old` into `new`. Neighbouring
/// changed lines form one hunk.
pub fn hunks(old: &str, new: &str) -> Vec<Hunk> {
    use similar::{Algorithm, DiffTag, capture_diff_slices};
    let (a, b) = (lines(old), lines(new));
    let mut starts = Vec::with_capacity(a.len() + 1);
    let mut at = 0usize;
    for line in &a {
        starts.push(at);
        at += line.len();
    }
    starts.push(at);
    let mut out: Vec<Hunk> = Vec::new();
    let mut open: Option<(usize, usize, usize, usize)> = None;
    let flush = |open: &mut Option<(usize, usize, usize, usize)>, out: &mut Vec<Hunk>| {
        if let Some((a0, a1, b0, b1)) = open.take() {
            out.push(Hunk {
                from: u32::try_from(starts[a0]).unwrap_or(u32::MAX),
                to: u32::try_from(starts[a1]).unwrap_or(u32::MAX),
                insert: b[b0..b1].concat(),
            });
        }
    };
    for op in capture_diff_slices(Algorithm::Myers, &a, &b) {
        let (tag, old_range, new_range) = op.as_tag_tuple();
        if tag == DiffTag::Equal {
            flush(&mut open, &mut out);
            continue;
        }
        open = Some(match open {
            Some((a0, _, b0, _)) => (a0, old_range.end, b0, new_range.end),
            None => (
                old_range.start,
                old_range.end,
                new_range.start,
                new_range.end,
            ),
        });
    }
    flush(&mut open, &mut out);
    out
}

/// What [`propose`] did.
#[derive(Debug, Default)]
pub struct Proposed {
    pub ids: Vec<Uuid>,
    pub updates: Vec<Vec<u8>>,
    /// Changes left out because others edited the same lines meanwhile.
    pub conflicts: usize,
}

/// Records the difference between `base` (a file's text when the agent read
/// it) and `proposed` (its working copy) as suggestions in `doc`. When the
/// document changed since `base`, each change is moved to where its lines
/// are now; a change whose lines were edited meanwhile is left out.
pub fn propose(
    doc: &Doc,
    file: Uuid,
    base: &str,
    proposed: &str,
    author_id: Uuid,
    author_name: &str,
    origin: Option<&str>,
) -> Result<Proposed, SuggestionError> {
    let current = crate::text::read(doc, file);
    let concurrent = if current == base {
        Vec::new()
    } else {
        hunks(base, &current)
    };
    // Moves an old offset past the concurrent changes before it; None when
    // the range touches one of them.
    let place = |from: u32, to: u32| -> Option<(u32, u32)> {
        let mut shift: i64 = 0;
        for c in &concurrent {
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
    };
    let mut out = Proposed::default();
    for hunk in hunks(base, proposed) {
        let Some((from, to)) = place(hunk.from, hunk.to) else {
            out.conflicts += 1;
            continue;
        };
        let (id, update) = create(
            doc,
            &NewSuggestion {
                file,
                from,
                to,
                insert: &hunk.insert,
                author_id,
                author_name,
                origin,
            },
        )?;
        out.ids.push(id);
        out.updates.push(update);
    }
    Ok(out)
}

/// Applies a suggestion to the text and removes it (an editor accepting).
pub fn accept(doc: &Doc, id: Uuid) -> Result<Option<Vec<u8>>, SuggestionError> {
    let before = doc.transact().state_vector();
    {
        let mut txn = doc.transact_mut();
        let map = txn.get_or_insert_map(MAP);
        let Some(suggestion) = get(&map, &txn, id) else {
            return Ok(None);
        };
        let (from, to) = resolve(&txn, &suggestion)?;
        let text = txn.get_or_insert_text(text_name(suggestion.file).as_str());
        if to > from {
            text.remove_range(&mut txn, from, to - from);
        }
        if !suggestion.insert.is_empty() {
            text.insert(&mut txn, from, &suggestion.insert);
        }
        map.remove(&mut txn, &id.to_string());
    }
    Ok(Some(doc.transact().encode_state_as_update_v1(&before)))
}

/// Encodes the whole state, for tests.
pub fn state(doc: &Doc) -> Vec<u8> {
    doc.transact()
        .encode_state_as_update_v1(&StateVector::default())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use yrs::GetString;

    fn doc_with(file: Uuid, text: &str) -> Doc {
        let doc = Doc::new();
        let t = doc.get_or_insert_text(text_name(file).as_str());
        t.insert(&mut doc.transact_mut(), 0, text);
        doc
    }

    fn read(doc: &Doc, file: Uuid) -> String {
        let txn = doc.transact();
        txn.get_text(text_name(file).as_str())
            .unwrap()
            .get_string(&txn)
    }

    fn new(file: Uuid, from: u32, to: u32, insert: &str, author: Uuid) -> NewSuggestion<'_> {
        NewSuggestion {
            file,
            from,
            to,
            insert,
            author_id: author,
            author_name: "Ada",
            origin: None,
        }
    }

    #[test]
    fn a_suggestion_follows_the_text_and_is_accepted() {
        let file = Uuid::now_v7();
        let ada = Uuid::now_v7();
        let doc = doc_with(file, "The answer is 41.");
        let (id, _) = create(&doc, &new(file, 14, 16, "42", ada)).unwrap();
        // Someone edits before the range: it moves along.
        let t = doc.get_or_insert_text(text_name(file).as_str());
        t.insert(&mut doc.transact_mut(), 0, "Really: ");
        let s = list(&doc).pop().unwrap();
        assert_eq!(resolve(&doc.transact(), &s).unwrap(), (22, 24));
        assert_eq!(s.author_id, ada);
        accept(&doc, id).unwrap().unwrap();
        assert_eq!(read(&doc, file), "Really: The answer is 42.");
        assert!(list(&doc).is_empty());
    }

    #[test]
    fn an_insertion_point_does_not_swallow_text_typed_after_it() {
        let file = Uuid::now_v7();
        let doc = doc_with(file, "ab");
        let (id, _) = create(&doc, &new(file, 1, 1, "X", Uuid::now_v7())).unwrap();
        let t = doc.get_or_insert_text(text_name(file).as_str());
        t.insert(&mut doc.transact_mut(), 1, "-");
        let s = list(&doc).pop().unwrap();
        assert_eq!(resolve(&doc.transact(), &s).unwrap(), (1, 1));
        accept(&doc, id).unwrap();
        assert_eq!(read(&doc, file), "aX-b");
    }

    #[test]
    fn reviewers_may_change_only_their_own_suggestions() {
        let file = Uuid::now_v7();
        let ada = Uuid::now_v7();
        let bob = Uuid::now_v7();
        let doc = doc_with(file, "hello");
        let (id, _) = create(&doc, &new(file, 0, 5, "hi", ada)).unwrap();
        let mut theirs = list(&doc).pop().unwrap();
        theirs.insert = "bye".into();
        assert_eq!(
            upsert(&doc, bob, theirs.clone()),
            Err(SuggestionError::NotYours)
        );
        assert_eq!(withdraw(&doc, bob, id), Err(SuggestionError::NotYours));
        // The author can change it; the server keeps the creation time and forces the author.
        theirs.author_id = bob;
        let created = theirs.created_at;
        upsert(&doc, ada, theirs).unwrap();
        let s = list(&doc).pop().unwrap();
        assert_eq!(
            (s.insert.as_str(), s.author_id, s.created_at),
            ("bye", ada, created)
        );
        assert!(withdraw(&doc, ada, id).unwrap().is_some());
        assert!(list(&doc).is_empty());
    }

    #[test]
    fn positions_must_be_in_the_named_document() {
        let a = Uuid::now_v7();
        let b = Uuid::now_v7();
        let doc = doc_with(a, "first");
        doc.get_or_insert_text(text_name(b).as_str())
            .insert(&mut doc.transact_mut(), 0, "second");
        create(&doc, &new(a, 0, 2, "F", Uuid::now_v7())).unwrap();
        let mut s = list(&doc).pop().unwrap();
        s.id = Uuid::now_v7();
        s.file = b;
        assert_eq!(
            upsert(&doc, s.author_id, s.clone()),
            Err(SuggestionError::BadPosition)
        );
        s.file = a;
        s.start = "not base64!".into();
        assert_eq!(
            upsert(&doc, s.author_id, s),
            Err(SuggestionError::BadPosition)
        );
        assert_eq!(
            create(&doc, &new(a, 0, 99, "x", Uuid::now_v7())).unwrap_err(),
            SuggestionError::BadPosition
        );
    }

    #[test]
    fn updates_replay_on_another_replica() {
        let file = Uuid::now_v7();
        let doc = doc_with(file, "abc");
        let other = Doc::new();
        other
            .transact_mut()
            .apply_update(yrs::Update::decode_v1(&state(&doc)).unwrap())
            .unwrap();
        let (_, update) = create(&doc, &new(file, 1, 2, "B", Uuid::now_v7())).unwrap();
        other
            .transact_mut()
            .apply_update(yrs::Update::decode_v1(&update).unwrap())
            .unwrap();
        let s = list(&other).pop().unwrap();
        assert_eq!(resolve(&other.transact(), &s).unwrap(), (1, 2));
    }

    /// Positions made by Yjs in the browser (`createRelativePositionFromTypeIndex`
    /// + `encodeRelativePosition`, client 4242) resolve the same way here.
    #[test]
    fn positions_from_yjs_resolve() {
        let file = Uuid::parse_str("0193b3a0-0000-7000-8000-000000000001").unwrap();
        let update = STANDARD
            .decode("AQGSIQAEAShkb2M6MDE5M2IzYTAtMDAwMC03MDAwLTgwMDAtMDAwMDAwMDAwMDAxC2hlbGxvIHdvcmxkAA==")
            .unwrap();
        let doc = Doc::new();
        doc.transact_mut()
            .apply_update(yrs::Update::decode_v1(&update).unwrap())
            .unwrap();
        assert_eq!(read(&doc, file), "hello world");
        let mut s = Suggestion {
            id: Uuid::now_v7(),
            file,
            start: "AJIhBgA=".into(),
            end: "AJIhCkE=".into(),
            insert: "there".into(),
            author_id: Uuid::now_v7(),
            author_name: "Ada".into(),
            created_at: 0,
            origin: None,
        };
        assert_eq!(resolve(&doc.transact(), &s).unwrap(), (6, 11));
        s.start = "AJIhBEE=".into();
        s.end = "AJIhBEE=".into();
        assert_eq!(resolve(&doc.transact(), &s).unwrap(), (5, 5));
    }

    fn accept_all(doc: &Doc, ids: &[Uuid]) {
        for id in ids.iter().rev() {
            accept(doc, *id).unwrap();
        }
    }

    #[test]
    fn a_working_copy_becomes_line_suggestions() {
        let file = Uuid::now_v7();
        let base =
            "\\documentclass{article}\n\\begin{document}\nHéllo wörld\nkeep\n\\end{document}\n";
        let proposed = "\\documentclass{article}\n\\usepackage{amsmath}\n\\begin{document}\nHello world\nkeep\n\\end{document}\n";
        let doc = doc_with(file, base);
        let me = Uuid::now_v7();
        let out = propose(&doc, file, base, proposed, me, "Ada", Some("ai")).unwrap();
        assert_eq!(out.ids.len(), 2);
        assert_eq!(out.conflicts, 0);
        // Nothing changes until accepted.
        assert_eq!(read(&doc, file), base);
        let listed = list(&doc);
        assert!(listed.iter().all(|s| s.origin.as_deref() == Some("ai")));
        accept_all(&doc, &out.ids);
        assert_eq!(read(&doc, file), proposed);
        assert!(list(&doc).is_empty());
    }

    #[test]
    fn concurrent_edits_move_or_drop_proposed_changes() {
        let file = Uuid::now_v7();
        let base = "a\nb\nc\nd\n";
        let doc = doc_with(file, base);
        // Someone edits line "b" and adds a line at the top meanwhile.
        {
            let mut txn = doc.transact_mut();
            let t = txn.get_or_insert_text(text_name(file).as_str());
            t.remove_range(&mut txn, 2, 1);
            t.insert(&mut txn, 2, "B");
            t.insert(&mut txn, 0, "top\n");
        }
        // The agent changed "b" (conflict) and "d" (moves down).
        let out = propose(
            &doc,
            file,
            base,
            "a\nbee\nc\ndee\n",
            Uuid::now_v7(),
            "Ada",
            None,
        )
        .unwrap();
        assert_eq!(out.conflicts, 1);
        assert_eq!(out.ids.len(), 1);
        accept_all(&doc, &out.ids);
        assert_eq!(read(&doc, file), "top\na\nB\nc\ndee\n");
    }

    #[test]
    fn hunks_cover_insertions_and_deletions() {
        assert_eq!(hunks("a\nb\n", "a\nb\n"), vec![]);
        assert_eq!(
            hunks("a\nb\n", "a\nx\nb\n"),
            vec![Hunk {
                from: 2,
                to: 2,
                insert: "x\n".into()
            }]
        );
        assert_eq!(
            hunks("a\nb\nc", "a\nc"),
            vec![Hunk {
                from: 2,
                to: 4,
                insert: String::new()
            }]
        );
    }
}
