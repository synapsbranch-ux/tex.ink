//! A document's text lives in a `yrs` document under one shared text type.
//! These helpers build a document state from plain text and read it back.

use yrs::updates::decoder::Decode;
use yrs::{Doc, GetString, ReadTxn, StateVector, Text, Transact, Update};

/// Name of the shared text that holds a document's content. The browser's
/// Yjs binding uses the same name.
pub const CONTENT: &str = "content";

#[derive(Debug, thiserror::Error)]
pub enum TextError {
    #[error("invalid document state: {0}")]
    Decode(String),
}

/// Encodes `text` as the full state of a new document.
pub fn state_from_text(text: &str) -> Vec<u8> {
    let doc = Doc::new();
    let content = doc.get_or_insert_text(CONTENT);
    let mut txn = doc.transact_mut();
    if !text.is_empty() {
        content.insert(&mut txn, 0, text);
    }
    txn.encode_state_as_update_v1(&StateVector::default())
}

/// Loads a document state into a fresh `Doc`.
pub fn load(state: &[u8]) -> Result<Doc, TextError> {
    let doc = Doc::new();
    let update = Update::decode_v1(state).map_err(|e| TextError::Decode(e.to_string()))?;
    doc.transact_mut()
        .apply_update(update)
        .map_err(|e| TextError::Decode(e.to_string()))?;
    Ok(doc)
}

/// Reads the text of a document state.
pub fn text_from_state(state: &[u8]) -> Result<String, TextError> {
    let doc = load(state)?;
    let content = doc.get_or_insert_text(CONTENT);
    let txn = doc.transact();
    Ok(content.get_string(&txn))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_unicode_text() {
        let source = "\\documentclass{article}\n\\begin{document}\nÉté — ∑ 🎓\n\\end{document}\n";
        assert_eq!(text_from_state(&state_from_text(source)).unwrap(), source);
        assert_eq!(text_from_state(&state_from_text("")).unwrap(), "");
        assert!(text_from_state(b"\xff\xff garbage").is_err());
    }
}
