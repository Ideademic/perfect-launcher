//! What friends send each other. Each message is JSON in the content of a
//! NIP-59 gift-wrapped rumor (NIP-44 encrypted, sealed by the sender, wrapped
//! with a throwaway key), so relays see neither who talks to whom nor what's
//! said. The rumor uses Perfect Launcher's own kind ([`RUMOR_KIND`]) rather
//! than NIP-17's chat kind 14, so a Nostr chat app signed in with the same key
//! doesn't show JSON as chat lines.
//!
//! `{"v": 1, "type": "hello" | "pack" | "reply" | "revoke", ...}`. Unknown
//! types and newer versions are ignored, so older launchers keep working.

use serde::{Deserialize, Serialize};

/// The rumor kind inside the gift wrap.
pub const RUMOR_KIND: u16 = 7342;
/// The payload version this launcher writes.
pub const VERSION: u32 = 1;
/// Longest username we keep (in characters).
pub const MAX_NAME: usize = 32;
/// At most this many names in each list of a change summary.
pub const MAX_LISTED: usize = 200;

/// Where a pack is and how to open it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Blob {
    /// SHA-256 of the encrypted bytes (the Blossom address).
    pub sha256: String,
    /// Encrypted size in bytes.
    pub size: u64,
    /// Blossom servers that took the upload ("https://blossom.example").
    pub servers: Vec<String>,
    /// XChaCha20-Poly1305 key, hex. Only ever inside a gift wrap.
    pub key: String,
}

/// What changed in a pack since the version the receiver has.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Changes {
    /// Content names (mods, packs, shaders) added, removed, or at a new version.
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub updated: Vec<String>,
    /// Top-level folders sent with this version ("config").
    pub folders: Vec<String>,
    /// "1.21.1 → 1.21.4" style changes.
    pub minecraft: Option<(String, String)>,
    pub loader: Option<(String, String)>,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty() && self.updated.is_empty() && self.minecraft.is_none() && self.loader.is_none()
    }
    /// Keep lists short enough for a DM.
    pub fn capped(mut self) -> Self {
        for l in [&mut self.added, &mut self.removed, &mut self.updated, &mut self.folders] { l.truncate(MAX_LISTED); }
        self
    }
}

/// A pack offered to a friend: the first share or a newer version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    /// Stable id of the share (a UUID), the same for every version.
    pub share_id: String,
    /// The instance's name on the creator's side.
    pub name: String,
    /// 1, 2, 3, ... per push.
    pub version: u32,
    pub minecraft: String,
    /// "fabric 0.16.14", "vanilla".
    pub loader: String,
    pub blob: Blob,
    /// Since the version this friend has; None on a first share.
    #[serde(default)]
    pub changes: Option<Changes>,
    /// Unix seconds when sent (the rumor's time).
    #[serde(default)]
    pub sent_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
#[allow(clippy::large_enum_variant)] // Short-lived messages; boxing buys nothing.
pub enum Body {
    /// "I added you as a friend; this is my name." `ack` marks the answer to
    /// a hello, which isn't answered again.
    Hello { username: String, #[serde(default)] ack: bool },
    /// A pack (first share or update).
    Pack(Offer),
    /// The receiver accepted (installed `version`) or declined.
    Reply { share_id: String, version: u32, accepted: bool },
    /// The creator stopped sharing with this friend.
    Revoke { share_id: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub v: u32,
    #[serde(flatten)]
    pub body: Body,
}

impl Message {
    pub fn new(body: Body) -> Self { Message { v: VERSION, body } }
    pub fn to_json(&self) -> String { serde_json::to_string(self).unwrap() }
    /// None for anything this launcher doesn't understand (unknown type, newer major version, junk).
    pub fn parse(s: &str) -> Option<Self> {
        let m: Message = serde_json::from_str(s).ok()?;
        (m.v >= 1 && m.v <= VERSION).then_some(m)
    }
}

/// A username as kept and shown: trimmed, no control characters, at most [`MAX_NAME`] characters.
pub fn clean_username(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).collect::<String>().trim().chars().take(MAX_NAME).collect::<String>().trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn offer() -> Offer {
        Offer {
            share_id: "6f1c".into(), name: "Friends SMP".into(), version: 3, minecraft: "1.21.4".into(), loader: "fabric 0.16.14".into(),
            blob: Blob { sha256: "ab".repeat(32), size: 1234, servers: vec!["https://blossom.example".into()], key: "00".repeat(32) },
            changes: Some(Changes { added: vec!["Sodium".into()], folders: vec!["config".into()], ..Default::default() }), sent_at: 1_700_000_000,
        }
    }

    #[test]
    fn payloads_round_trip() {
        for body in [
            Body::Hello { username: "Ana".into(), ack: false },
            Body::Pack(offer()),
            Body::Reply { share_id: "6f1c".into(), version: 3, accepted: true },
            Body::Revoke { share_id: "6f1c".into() },
        ] {
            let m = Message::new(body);
            assert_eq!(Message::parse(&m.to_json()), Some(m));
        }
    }

    #[test]
    fn wire_shape_is_flat_and_versioned() {
        let v: serde_json::Value = serde_json::from_str(&Message::new(Body::Hello { username: "Ana".into(), ack: true }).to_json()).unwrap();
        assert_eq!(v, serde_json::json!({ "v": 1, "type": "hello", "username": "Ana", "ack": true }));
        let v: serde_json::Value = serde_json::from_str(&Message::new(Body::Pack(offer())).to_json()).unwrap();
        assert_eq!(v["type"], "pack");
        assert_eq!(v["share_id"], "6f1c");
        assert_eq!(v["blob"]["servers"][0], "https://blossom.example");
    }

    #[test]
    fn unknown_or_newer_messages_are_ignored() {
        assert!(Message::parse(r#"{"v":1,"type":"poke"}"#).is_none());
        assert!(Message::parse(r#"{"v":99,"type":"hello","username":"x"}"#).is_none());
        assert!(Message::parse("hello there").is_none());
        // An older hello without `ack` still reads.
        assert_eq!(Message::parse(r#"{"v":1,"type":"hello","username":"Bo"}"#).unwrap().body, Body::Hello { username: "Bo".into(), ack: false });
    }

    #[test]
    fn usernames_are_cleaned() {
        assert_eq!(clean_username("  Ana\u{7}  "), "Ana");
        assert_eq!(clean_username(&"x".repeat(50)).len(), MAX_NAME);
        assert_eq!(clean_username("\n\t"), "");
    }

    #[test]
    fn changes_are_capped() {
        let c = Changes { added: (0..500).map(|n| n.to_string()).collect(), ..Default::default() }.capped();
        assert_eq!(c.added.len(), MAX_LISTED);
        assert!(!c.is_empty());
        assert!(Changes { folders: vec!["config".into()], ..Default::default() }.is_empty());
    }
}
