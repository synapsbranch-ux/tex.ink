//! A project's text is one `yrs` document. Each text document of the
//! project is a shared text named `doc:<entry id>` inside it.

use std::collections::HashMap;

use uuid::Uuid;
use yrs::updates::decoder::Decode;
use yrs::{Doc, GetString, ReadTxn, StateVector, Text, Transact, Update, WriteTxn};

#[derive(Debug, thiserror::Error)]
pub enum TextError {
    #[error("invalid document state: {0}")]
    Decode(String),
}

/// Name of the shared text holding one document's content. The browser
/// binds the same name.
pub fn text_name(doc_id: Uuid) -> String {
    format!("doc:{doc_id}")
}

/// An update that writes `text` as the content of a new document. Applied
/// to the project document it creates the document's text.
pub fn new_document_update(doc_id: Uuid, text: &str) -> Vec<u8> {
    let doc = Doc::new();
    let content = doc.get_or_insert_text(text_name(doc_id).as_str());
    let mut txn = doc.transact_mut();
    if !text.is_empty() {
        content.insert(&mut txn, 0, text);
    }
    txn.encode_state_as_update_v1(&StateVector::default())
}

/// Builds a project document from a snapshot and later updates.
pub fn load<'a>(
    snapshot: Option<&'a [u8]>,
    updates: impl IntoIterator<Item = &'a [u8]>,
) -> Result<Doc, TextError> {
    let doc = Doc::new();
    {
        let mut txn = doc.transact_mut();
        for data in snapshot.into_iter().chain(updates) {
            let update = Update::decode_v1(data).map_err(|e| TextError::Decode(e.to_string()))?;
            txn.apply_update(update)
                .map_err(|e| TextError::Decode(e.to_string()))?;
        }
    }
    Ok(doc)
}

/// The full state of a project document, for a snapshot.
pub fn encode_state(doc: &Doc) -> Vec<u8> {
    doc.transact()
        .encode_state_as_update_v1(&StateVector::default())
}

/// The current text of one document.
pub fn read(doc: &Doc, doc_id: Uuid) -> String {
    let name = text_name(doc_id);
    let txn = doc.transact();
    txn.get_text(name.as_str())
        .map(|t| t.get_string(&txn))
        .unwrap_or_default()
}

/// A new project state holding the texts of `pairs` (old id -> new id)
/// from `source`, used when copying a project.
pub fn copy_texts(source: &Doc, pairs: &HashMap<Uuid, Uuid>) -> Vec<u8> {
    let target = Doc::new();
    {
        let mut txn = target.transact_mut();
        for (old, new) in pairs {
            let text = read(source, *old);
            if text.is_empty()
                && source
                    .transact()
                    .get_text(text_name(*old).as_str())
                    .is_none()
            {
                continue;
            }
            let content = txn.get_or_insert_text(text_name(*new).as_str());
            content.insert(&mut txn, 0, &text);
        }
    }
    encode_state(&target)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn documents_live_side_by_side_in_one_project_doc() {
        let a = Uuid::now_v7();
        let b = Uuid::now_v7();
        let source = "\\documentclass{article}\nÉté — ∑ 🎓\n";
        let ua = new_document_update(a, source);
        let ub = new_document_update(b, "chapter");
        let doc = load(None, [ua.as_slice(), ub.as_slice()]).unwrap();
        assert_eq!(read(&doc, a), source);
        assert_eq!(read(&doc, b), "chapter");
        assert_eq!(read(&doc, Uuid::now_v7()), "");

        // Snapshot round trip.
        let state = encode_state(&doc);
        let again = load(Some(&state), []).unwrap();
        assert_eq!(read(&again, b), "chapter");
        assert!(load(Some(b"\xff\xff"), []).is_err());
    }

    #[test]
    fn copies_texts_under_new_ids() {
        let old = Uuid::now_v7();
        let new = Uuid::now_v7();
        let doc = load(None, [new_document_update(old, "hello").as_slice()]).unwrap();
        let copied = load(Some(&copy_texts(&doc, &HashMap::from([(old, new)]))), []).unwrap();
        assert_eq!(read(&copied, new), "hello");
        assert_eq!(read(&copied, old), "");
    }
}
