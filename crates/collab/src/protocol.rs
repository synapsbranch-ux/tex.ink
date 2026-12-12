//! What travels over `/collab`: binary frames holding standard y-sync
//! messages (sync, awareness, auth, awareness query) and TexInk events.
//!
//! A TexInk event is a y-sync message with tag [`EVENT_TAG`] whose payload
//! is a JSON object with a `type` field. Clients written against
//! `y-protocols` ignore the tag; the TexInk client reads it.

use serde::{Deserialize, Serialize};
use texink_contracts::ProjectRole;
use uuid::Uuid;
use yrs::encoding::write::Write;
use yrs::sync::{AwarenessUpdate, Message, MessageReader, SyncMessage};
use yrs::updates::decoder::DecoderV1;
use yrs::updates::encoder::{Encode, Encoder, EncoderV1};

/// Message tag of a TexInk event.
pub const EVENT_TAG: u8 = 100;

/// Largest frame accepted from a client.
pub const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;

/// Largest awareness state (one client's presence JSON).
pub const MAX_AWARENESS_STATE_BYTES: usize = 16 * 1024;

/// Most awareness client ids one socket may claim.
pub const MAX_AWARENESS_CLIENTS: usize = 4;

/// WebSocket close codes used by the server.
pub mod close {
    /// The server is restarting; reconnect.
    pub const RESTART: u16 = 1012;
    /// The live document is being unloaded; reconnect.
    pub const TRY_AGAIN: u16 = 1013;
    /// The frame could not be decoded or applied.
    pub const BAD_MESSAGE: u16 = 4400;
    /// Access was revoked: removed from the project, account banned, or
    /// project deleted. Do not reconnect without a new token.
    pub const FORBIDDEN: u16 = 4403;
    /// The client did not keep up with the document's traffic.
    pub const TOO_SLOW: u16 = 4408;
}

/// Events the server sends.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerEvent {
    /// First message on every socket.
    Hello {
        user_id: Uuid,
        project_id: Uuid,
        role: ProjectRole,
        read_only: bool,
    },
    /// The member's role changed while connected.
    Role { role: ProjectRole, read_only: bool },
    /// A request was refused. The socket stays open unless a close follows.
    Error { code: &'static str, message: String },
    /// Answer to a client `save`: every edit the socket sent before it is
    /// stored (`ok`), so a compile started now includes them.
    Saved { id: u64, ok: bool },
}

/// Events a client sends.
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientEvent {
    /// Store this socket's edits now; answered with `saved`.
    Save { id: u64 },
    /// Create or change one's own suggestion (reviewers, who cannot write
    /// the document directly). The server checks it and writes it.
    Suggest {
        suggestion: crate::suggestions::Suggestion,
    },
    /// Withdraw one's own suggestion.
    Unsuggest { id: Uuid },
}

/// A message produced by a client frame.
pub type Incoming = Message;

/// Decodes every message in one frame.
pub fn decode_frame(data: &[u8]) -> Result<Vec<Incoming>, yrs::encoding::read::Error> {
    let mut decoder = DecoderV1::from(data);
    let reader = MessageReader::new(&mut decoder);
    let mut messages = Vec::new();
    for message in reader {
        messages.push(message?);
    }
    Ok(messages)
}

pub fn encode(message: &Message) -> Vec<u8> {
    let mut encoder = EncoderV1::new();
    message.encode(&mut encoder);
    encoder.to_vec()
}

pub fn sync_step1(state_vector: yrs::StateVector) -> Vec<u8> {
    encode(&Message::Sync(SyncMessage::SyncStep1(state_vector)))
}

pub fn sync_step2(update: Vec<u8>) -> Vec<u8> {
    encode(&Message::Sync(SyncMessage::SyncStep2(update)))
}

pub fn sync_update(update: Vec<u8>) -> Vec<u8> {
    encode(&Message::Sync(SyncMessage::Update(update)))
}

pub fn awareness(update: AwarenessUpdate) -> Vec<u8> {
    encode(&Message::Awareness(update))
}

pub fn event(event: &ServerEvent) -> Vec<u8> {
    raw_event(&serde_json::to_vec(event).unwrap_or_default())
}

/// Wraps an already serialized JSON event.
pub fn raw_event(json: &[u8]) -> Vec<u8> {
    let mut encoder = EncoderV1::new();
    encoder.write_u8(EVENT_TAG);
    encoder.write_buf(json);
    encoder.to_vec()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn frames_round_trip() {
        let mut frame = sync_step1(yrs::StateVector::default());
        frame.extend(event(&ServerEvent::Role {
            role: ProjectRole::Viewer,
            read_only: true,
        }));
        let messages = decode_frame(&frame).unwrap();
        assert_eq!(messages.len(), 2);
        assert!(matches!(
            messages[0],
            Message::Sync(SyncMessage::SyncStep1(_))
        ));
        let Message::Custom(tag, json) = &messages[1] else {
            panic!("expected an event");
        };
        assert_eq!(*tag, EVENT_TAG);
        let value: serde_json::Value = serde_json::from_slice(json).unwrap();
        assert_eq!(value["type"], "role");
        assert_eq!(value["role"], "viewer");
        assert!(decode_frame(&[0, 9]).is_err());
    }
}
