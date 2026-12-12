//! Everything sharing remembers, in `<data>/sharing/state.json`: the
//! username, friends, packs shared and packs received. The secret key is not
//! here (the shell keeps it in the OS keychain).
//!
//! [`State::receive`] is the whole protocol on the receiving side, as a pure
//! function of the state and a message, so it's unit-tested without a network.

use super::message::{clean_username, Blob, Body, Changes, Offer};
use super::snapshot::Snapshot;
use crate::error::IoCtx;
use crate::paths::{ensure_parent, Paths};
use crate::Result;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Gift wraps are dated up to two days in the past (NIP-59), so a catch-up
/// asks for this much more than the time since we were last online.
pub const CATCH_UP_SECS: i64 = 3 * 86400;
/// Processed message ids are kept this long, to ignore relays' repeats.
const SEEN_SECS: i64 = 10 * 86400;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Friend {
    /// Hex public key.
    pub pubkey: String,
    /// Their name, once their hello arrived.
    #[serde(default)]
    pub username: Option<String>,
    /// They added us too (their hello arrived). Until then nothing they send counts.
    #[serde(default)]
    pub mutual: bool,
    pub added: i64,
    /// When the friendship became mutual (set once, for the inbox).
    #[serde(default)]
    pub mutual_at: Option<i64>,
}

/// Someone who added this person as a friend (their hello arrived) but isn't a friend here yet.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Request {
    /// Hex public key.
    pub pubkey: String,
    /// The name their hello carried ("" when it had none).
    #[serde(default)]
    pub username: String,
    /// When their first hello arrived.
    pub at: i64,
}

/// Friend requests kept at most (the oldest go first).
pub const MAX_REQUESTS: usize = 20;
/// Ignored keys remembered at most.
const MAX_IGNORED: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecipientStatus {
    /// Offered, no answer yet.
    Sent,
    /// Has the newest version.
    Accepted,
    /// Has an older version; the newest was sent.
    UpdateSent,
    Declined,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Recipient {
    pub pubkey: String,
    /// The newest version sent to them, and when.
    pub offered: u32,
    pub offered_at: i64,
    /// The version they installed, if they accepted one.
    #[serde(default)]
    pub accepted: Option<u32>,
    /// They declined (this version).
    #[serde(default)]
    pub declined: Option<u32>,
}

impl Recipient {
    pub fn status(&self) -> RecipientStatus {
        match (self.accepted, self.declined) {
            (_, Some(d)) if d >= self.offered => RecipientStatus::Declined,
            (Some(a), _) if a >= self.offered => RecipientStatus::Accepted,
            (Some(_), _) => RecipientStatus::UpdateSent,
            _ => RecipientStatus::Sent,
        }
    }
}

/// An instance this person shares.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct OutShare {
    pub share_id: String,
    pub instance: String,
    /// Last pushed version (0: never pushed).
    pub version: u32,
    #[serde(default)]
    pub pushed_at: i64,
    /// Top-level folders/files sent with the content (see `export::share_entries`).
    pub folders: Vec<String>,
    /// The content at each pushed version still useful for a change summary
    /// (the newest, and any a friend still has).
    #[serde(default)]
    pub history: BTreeMap<u32, Snapshot>,
    /// Where the newest version is.
    #[serde(default)]
    pub blob: Option<Blob>,
    #[serde(default)]
    pub recipients: Vec<Recipient>,
}

impl OutShare {
    pub fn latest(&self) -> Option<&Snapshot> { self.history.get(&self.version) }
    /// Forget snapshots no friend has any more.
    pub fn prune_history(&mut self) {
        let keep: Vec<u32> = self.recipients.iter().filter_map(|r| r.accepted).chain([self.version]).collect();
        self.history.retain(|v, _| keep.contains(v));
    }
    /// What `pubkey` gets told changed in the newest version.
    pub fn changes_for(&self, pubkey: &str) -> Option<Changes> {
        let new = self.latest()?;
        let had = self.recipients.iter().find(|r| r.pubkey == pubkey)?.accepted?;
        Some(super::snapshot::diff(self.history.get(&had), new, &self.folders))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InStatus {
    /// Waiting for Accept or Decline (shown grayed in the Library).
    Pending,
    /// Hidden until the friend shares it again.
    Declined,
    /// Installed as `instance`.
    Accepted,
    /// Installed, but the friend stopped sharing it: no more updates.
    Revoked,
}

/// A pack a friend shared with this person.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct InShare {
    pub share_id: String,
    /// The friend's hex public key.
    pub from: String,
    /// The newest offer.
    pub offer: Offer,
    pub status: InStatus,
    #[serde(default)]
    pub instance: Option<String>,
    /// The version installed.
    #[serde(default)]
    pub installed: Option<u32>,
    /// "Don't ask again" was chosen for this version.
    #[serde(default)]
    pub dismissed: Option<u32>,
    pub received_at: i64,
    /// When the friend stopped sharing it (set once, for the inbox).
    #[serde(default)]
    pub revoked_at: Option<i64>,
}

/// Whether an accepted pack has an update, and whether to ask about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateState { None, Ask, Quiet }

impl InShare {
    pub fn update_state(&self) -> UpdateState {
        if self.status != InStatus::Accepted || self.installed.is_none_or(|v| v >= self.offer.version) { return UpdateState::None; }
        if self.dismissed.is_some_and(|d| d >= self.offer.version) { UpdateState::Quiet } else { UpdateState::Ask }
    }
}

/// What handling a message asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// Nothing (a stranger, a repeat, nothing new).
    None,
    /// Something changed; save and tell the UI.
    Changed,
    /// Changed, and answer `to` with a hello carrying our name.
    Ack { to: String },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct State {
    pub username: Option<String>,
    /// The identity's hex public key, to notice an imported key.
    pub pubkey: Option<String>,
    /// The first-launch question about sharing was answered or put off.
    pub onboarded: bool,
    /// Unix seconds when messages were last fetched.
    pub last_seen: i64,
    /// Message (gift wrap) ids handled, with their dates.
    pub seen: Vec<(String, i64)>,
    pub friends: Vec<Friend>,
    pub outgoing: Vec<OutShare>,
    pub incoming: Vec<InShare>,
    /// People who added this person but aren't friends here (newest last, at most [`MAX_REQUESTS`]).
    pub requests: Vec<Request>,
    /// Keys whose friend requests were ignored: their hellos stay silent.
    pub ignored: Vec<String>,
}

fn file(paths: &Paths) -> PathBuf { paths.sharing().join("state.json") }

impl State {
    pub fn load(paths: &Paths) -> Self {
        std::fs::read(file(paths)).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default()
    }
    pub fn save(&self, paths: &Paths) -> Result<()> {
        let f = file(paths);
        ensure_parent(&f).at(&f)?;
        let tmp = f.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self).unwrap()).at(&tmp)?;
        std::fs::rename(&tmp, &f).at(&f)
    }

    pub fn friend(&self, pubkey: &str) -> Option<&Friend> { self.friends.iter().find(|f| f.pubkey == pubkey) }
    /// A friend's name for the UI ("" until their hello arrives).
    pub fn name_of(&self, pubkey: &str) -> String { self.friend(pubkey).and_then(|f| f.username.clone()).unwrap_or_default() }

    /// Add a friend (hex key). False when they're already there. Someone who
    /// sent a friend request is mutual at once (with the name their hello had):
    /// answer them with an acknowledging hello.
    pub fn add_friend(&mut self, pubkey: &str, now: i64) -> bool {
        if self.friend(pubkey).is_some() { return false; }
        let request = self.requests.iter().position(|r| r.pubkey == pubkey).map(|i| self.requests.remove(i));
        self.ignored.retain(|k| k != pubkey);
        let friend = match request {
            Some(r) => Friend { pubkey: pubkey.into(), username: Some(r.username).filter(|n| !n.is_empty()), mutual: true, added: now, mutual_at: Some(now) },
            None => Friend { pubkey: pubkey.into(), username: None, mutual: false, added: now, mutual_at: None },
        };
        self.friends.push(friend);
        true
    }
    /// Ignore a friend request: it goes away and later hellos from that key stay silent.
    pub fn ignore_request(&mut self, pubkey: &str) {
        self.requests.retain(|r| r.pubkey != pubkey);
        if !self.ignored.iter().any(|k| k == pubkey) { self.ignored.push(pubkey.to_string()); }
        if self.ignored.len() > MAX_IGNORED { let n = self.ignored.len() - MAX_IGNORED; self.ignored.drain(..n); }
    }
    /// Remove a friend and stop sharing with them; packs they shared stay installed but get no updates.
    pub fn remove_friend(&mut self, pubkey: &str, now: i64) {
        self.friends.retain(|f| f.pubkey != pubkey);
        for o in &mut self.outgoing { o.recipients.retain(|r| r.pubkey != pubkey); o.prune_history(); }
        self.incoming.retain(|i| i.from != pubkey || i.instance.is_some());
        for i in self.incoming.iter_mut().filter(|i| i.from == pubkey) { i.status = InStatus::Revoked; i.revoked_at.get_or_insert(now); }
    }

    /// Remember a message id; false when it was handled before.
    pub fn mark_seen(&mut self, id: &str, created_at: i64, now: i64) -> bool {
        if self.seen.iter().any(|(s, _)| s == id) { return false; }
        self.seen.push((id.to_string(), created_at));
        let cutoff = now - SEEN_SECS;
        self.seen.retain(|(_, t)| *t >= cutoff);
        true
    }
    /// Where a catch-up fetch starts.
    pub fn catch_up_since(&self) -> i64 { if self.last_seen == 0 { 0 } else { (self.last_seen - CATCH_UP_SECS).max(0) } }

    pub fn outgoing_for(&self, instance: &str) -> Option<&OutShare> { self.outgoing.iter().find(|o| o.instance == instance) }
    pub fn incoming_for(&self, instance: &str) -> Option<&InShare> { self.incoming.iter().find(|i| i.instance.as_deref() == Some(instance)) }

    /// Drop shares whose instance is gone (deleted). `exists` tells whether an instance id still is shared/linked.
    pub fn prune(&mut self, exists: impl Fn(&str) -> bool) -> bool {
        let before = (self.outgoing.len(), self.incoming.len());
        self.outgoing.retain(|o| exists(&o.instance));
        self.incoming.retain(|i| i.instance.as_deref().is_none_or(&exists));
        before != (self.outgoing.len(), self.incoming.len())
    }

    /// Handle a message from `sender` (hex key). Only friends count; packs and
    /// replies only from friends who added us back. A stranger's first hello
    /// becomes a friend request (unanswered until the person adds them back).
    pub fn receive(&mut self, sender: &str, body: Body, now: i64) -> Effect {
        let Some(friend) = self.friends.iter_mut().find(|f| f.pubkey == sender) else {
            return match body {
                Body::Hello { username, ack: false } => self.note_request(sender, &username, now),
                _ => Effect::None,
            };
        };
        match body {
            Body::Hello { username, ack } => {
                let name = clean_username(&username);
                let changed = !friend.mutual || (!name.is_empty() && friend.username.as_deref() != Some(name.as_str()));
                friend.mutual = true;
                friend.mutual_at.get_or_insert(now);
                if !name.is_empty() { friend.username = Some(name); }
                match (ack, changed) {
                    (false, _) => Effect::Ack { to: sender.to_string() },
                    (true, true) => Effect::Changed,
                    (true, false) => Effect::None,
                }
            }
            _ if !friend.mutual => Effect::None,
            Body::Pack(offer) => {
                match self.incoming.iter_mut().find(|i| i.share_id == offer.share_id && i.from == sender) {
                    None => self.incoming.push(InShare {
                        share_id: offer.share_id.clone(), from: sender.into(), offer, status: InStatus::Pending,
                        instance: None, installed: None, dismissed: None, received_at: now, revoked_at: None,
                    }),
                    Some(i) => {
                        if offer.version < i.offer.version { return Effect::None; }
                        i.offer = offer;
                        i.received_at = now;
                        match i.status {
                            // Shared again: it shows up again.
                            InStatus::Declined => i.status = InStatus::Pending,
                            InStatus::Revoked if i.instance.is_some() => i.status = InStatus::Accepted,
                            InStatus::Revoked => i.status = InStatus::Pending,
                            _ => {}
                        }
                    }
                }
                Effect::Changed
            }
            Body::Reply { share_id, version, accepted } => {
                let Some(r) = self.outgoing.iter_mut().filter(|o| o.share_id == share_id)
                    .flat_map(|o| o.recipients.iter_mut()).find(|r| r.pubkey == sender) else { return Effect::None };
                if accepted {
                    r.accepted = Some(r.accepted.map_or(version, |a| a.max(version)));
                    if r.declined.is_some_and(|d| d <= version) { r.declined = None; }
                } else {
                    r.declined = Some(version);
                }
                for o in self.outgoing.iter_mut().filter(|o| o.share_id == share_id) { o.prune_history(); }
                Effect::Changed
            }
            Body::Revoke { share_id } => {
                let Some(pos) = self.incoming.iter().position(|i| i.share_id == share_id && i.from == sender) else { return Effect::None };
                if self.incoming[pos].instance.is_some() {
                    self.incoming[pos].status = InStatus::Revoked;
                    self.incoming[pos].revoked_at.get_or_insert(now);
                } else { self.incoming.remove(pos); }
                Effect::Changed
            }
        }
    }

    /// A hello from someone who isn't a friend: remember it as a friend request
    /// (no answer goes out). Ignored keys stay silent.
    fn note_request(&mut self, sender: &str, username: &str, now: i64) -> Effect {
        if self.ignored.iter().any(|k| k == sender) || self.pubkey.as_deref() == Some(sender) { return Effect::None; }
        let name = clean_username(username);
        if let Some(r) = self.requests.iter_mut().find(|r| r.pubkey == sender) {
            if name.is_empty() || r.username == name { return Effect::None; }
            r.username = name;
            return Effect::Changed;
        }
        self.requests.push(Request { pubkey: sender.to_string(), username: name, at: now });
        if self.requests.len() > MAX_REQUESTS {
            // The oldest request goes.
            if let Some(i) = self.requests.iter().enumerate().min_by_key(|(_, r)| r.at).map(|(i, _)| i) { self.requests.remove(i); }
        }
        Effect::Changed
    }

    /// Record that `offer` went to `pubkey` (first share, retry or update).
    pub fn record_offer(&mut self, share_id: &str, pubkey: &str, version: u32, now: i64) {
        let Some(o) = self.outgoing.iter_mut().find(|o| o.share_id == share_id) else { return };
        match o.recipients.iter_mut().find(|r| r.pubkey == pubkey) {
            Some(r) => { r.offered = version; r.offered_at = now; if r.declined.is_some() { r.declined = None; } }
            None => o.recipients.push(Recipient { pubkey: pubkey.into(), offered: version, offered_at: now, accepted: None, declined: None }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::share::message::Blob;

    const A: &str = "aaaa";
    fn offer(id: &str, version: u32) -> Offer {
        Offer { share_id: id.into(), name: "Pack".into(), version, minecraft: "1.21.4".into(), loader: "fabric 0.16.14".into(),
            blob: Blob { sha256: "00".into(), size: 1, servers: vec![], key: "k".into() }, changes: None, sent_at: 0 }
    }
    fn befriended() -> State {
        let mut s = State::default();
        s.add_friend(A, 1);
        assert_eq!(s.receive(A, Body::Hello { username: "Ana".into(), ack: false }, 2), Effect::Ack { to: A.into() });
        s
    }

    #[test]
    fn a_strangers_hello_is_a_request_without_reply_and_their_packs_are_dropped() {
        let mut s = State::default();
        // Recorded, but no answer goes out (Changed, not Ack).
        assert_eq!(s.receive("zz", Body::Hello { username: "Eve".into(), ack: false }, 1), Effect::Changed);
        assert_eq!(s.requests, vec![Request { pubkey: "zz".into(), username: "Eve".into(), at: 1 }]);
        // A repeat changes nothing; a new name updates it.
        assert_eq!(s.receive("zz", Body::Hello { username: "Eve".into(), ack: false }, 2), Effect::None);
        assert_eq!(s.receive("zz", Body::Hello { username: "Eve 2".into(), ack: false }, 3), Effect::Changed);
        assert_eq!(s.requests[0].at, 1);
        // Answers (ack) and packs from strangers still count for nothing.
        assert_eq!(s.receive("yy", Body::Hello { username: "Mal".into(), ack: true }, 1), Effect::None);
        assert_eq!(s.receive("zz", Body::Pack(offer("x", 1)), 1), Effect::None);
        assert!(s.friends.is_empty() && s.incoming.is_empty());
        assert_eq!(s.requests.len(), 1);
    }

    #[test]
    fn requests_are_capped_oldest_first() {
        let mut s = State::default();
        for i in 0..(MAX_REQUESTS as i64 + 3) { s.receive(&format!("k{i}"), Body::Hello { username: format!("P{i}"), ack: false }, 100 + i); }
        assert_eq!(s.requests.len(), MAX_REQUESTS);
        assert_eq!(s.requests[0].pubkey, "k3");
    }

    #[test]
    fn ignored_requests_stay_silent() {
        let mut s = State::default();
        s.receive("zz", Body::Hello { username: "Eve".into(), ack: false }, 1);
        s.ignore_request("zz");
        assert!(s.requests.is_empty());
        assert_eq!(s.receive("zz", Body::Hello { username: "Eve".into(), ack: false }, 5), Effect::None);
        assert!(s.requests.is_empty());
        // Adding them by key anyway still works (and un-ignores them).
        assert!(s.add_friend("zz", 6));
        assert!(s.ignored.is_empty());
    }

    #[test]
    fn adding_a_requester_is_mutual_with_their_name() {
        let mut s = State::default();
        s.receive(A, Body::Hello { username: "Ana".into(), ack: false }, 1);
        assert!(s.add_friend(A, 7));
        let f = s.friend(A).unwrap();
        assert!(f.mutual);
        assert_eq!((f.username.as_deref(), f.mutual_at), (Some("Ana"), Some(7)));
        assert!(s.requests.is_empty());
        // Their pack counts right away.
        assert_eq!(s.receive(A, Body::Pack(offer("p", 1)), 8), Effect::Changed);
    }

    #[test]
    fn mutual_and_revoked_times_are_set_once() {
        let mut s = befriended();
        assert_eq!(s.friend(A).unwrap().mutual_at, Some(2));
        s.receive(A, Body::Hello { username: "Ana".into(), ack: false }, 9);
        assert_eq!(s.friend(A).unwrap().mutual_at, Some(2));
        s.receive(A, Body::Pack(offer("q", 1)), 5);
        s.incoming[0].status = InStatus::Accepted; s.incoming[0].instance = Some("q".into());
        s.receive(A, Body::Revoke { share_id: "q".into() }, 10);
        assert_eq!(s.incoming[0].revoked_at, Some(10));
        s.receive(A, Body::Pack(offer("q", 2)), 11);
        s.receive(A, Body::Revoke { share_id: "q".into() }, 12);
        assert_eq!(s.incoming[0].revoked_at, Some(10));
    }

    #[test]
    fn friendship_is_mutual_and_hellos_get_one_answer() {
        let mut s = State::default();
        s.add_friend(A, 1);
        assert!(!s.add_friend(A, 2));
        // Before their hello, nothing they send counts.
        assert_eq!(s.receive(A, Body::Pack(offer("x", 1)), 1), Effect::None);
        assert_eq!(s.receive(A, Body::Hello { username: " Ana ".into(), ack: false }, 2), Effect::Ack { to: A.into() });
        assert!(s.friend(A).unwrap().mutual);
        assert_eq!(s.name_of(A), "Ana");
        // An answer isn't answered again.
        assert_eq!(s.receive(A, Body::Hello { username: "Ana".into(), ack: true }, 3), Effect::None);
        assert_eq!(s.receive(A, Body::Hello { username: "Ana B".into(), ack: true }, 3), Effect::Changed);
        assert_eq!(s.name_of(A), "Ana B");
    }

    #[test]
    fn offers_show_up_and_declines_hide_until_shared_again() {
        let mut s = befriended();
        assert_eq!(s.receive(A, Body::Pack(offer("p", 1)), 5), Effect::Changed);
        assert_eq!(s.incoming[0].status, InStatus::Pending);
        s.incoming[0].status = InStatus::Declined;
        // A stale repeat of an older version changes nothing.
        assert_eq!(s.receive(A, Body::Pack(offer("p", 0)), 6), Effect::None);
        assert_eq!(s.incoming[0].status, InStatus::Declined);
        assert_eq!(s.receive(A, Body::Pack(offer("p", 1)), 7), Effect::Changed);
        assert_eq!(s.incoming[0].status, InStatus::Pending);
    }

    #[test]
    fn updates_ask_until_dont_ask_again_then_ask_for_newer() {
        let mut s = befriended();
        s.receive(A, Body::Pack(offer("p", 1)), 5);
        let i = &mut s.incoming[0];
        i.status = InStatus::Accepted; i.instance = Some("pack".into()); i.installed = Some(1);
        assert_eq!(i.update_state(), UpdateState::None);
        s.receive(A, Body::Pack(offer("p", 2)), 6);
        assert_eq!(s.incoming[0].update_state(), UpdateState::Ask);
        s.incoming[0].dismissed = Some(2);
        assert_eq!(s.incoming[0].update_state(), UpdateState::Quiet);
        s.receive(A, Body::Pack(offer("p", 3)), 7);
        assert_eq!(s.incoming[0].update_state(), UpdateState::Ask);
        s.incoming[0].installed = Some(3);
        assert_eq!(s.incoming[0].update_state(), UpdateState::None);
    }

    #[test]
    fn revoke_removes_pending_and_freezes_installed() {
        let mut s = befriended();
        s.receive(A, Body::Pack(offer("p", 1)), 5);
        s.receive(A, Body::Pack(offer("q", 1)), 5);
        s.incoming[1].status = InStatus::Accepted; s.incoming[1].instance = Some("q".into()); s.incoming[1].installed = Some(1);
        assert_eq!(s.receive(A, Body::Revoke { share_id: "p".into() }, 6), Effect::Changed);
        assert_eq!(s.receive(A, Body::Revoke { share_id: "q".into() }, 6), Effect::Changed);
        assert_eq!(s.incoming.len(), 1);
        assert_eq!(s.incoming[0].status, InStatus::Revoked);
        assert_eq!(s.receive(A, Body::Pack(offer("q", 2)), 7), Effect::Changed);
        assert_eq!(s.incoming[0].status, InStatus::Accepted);
        assert_eq!(s.incoming[0].update_state(), UpdateState::Ask);
    }

    #[test]
    fn replies_set_recipient_status() {
        let mut s = befriended();
        s.outgoing.push(OutShare { share_id: "p".into(), instance: "mine".into(), version: 2, pushed_at: 0, folders: vec![], history: BTreeMap::new(), blob: None, recipients: vec![] });
        s.record_offer("p", A, 1, 1);
        assert_eq!(s.outgoing[0].recipients[0].status(), RecipientStatus::Sent);
        s.receive(A, Body::Reply { share_id: "p".into(), version: 1, accepted: false }, 2);
        assert_eq!(s.outgoing[0].recipients[0].status(), RecipientStatus::Declined);
        s.record_offer("p", A, 1, 3); // Retry
        assert_eq!(s.outgoing[0].recipients[0].status(), RecipientStatus::Sent);
        s.receive(A, Body::Reply { share_id: "p".into(), version: 1, accepted: true }, 4);
        assert_eq!(s.outgoing[0].recipients[0].status(), RecipientStatus::Accepted);
        s.record_offer("p", A, 2, 5);
        assert_eq!(s.outgoing[0].recipients[0].status(), RecipientStatus::UpdateSent);
        // Replies from someone it wasn't shared with don't count.
        s.add_friend("bbbb", 1);
        s.receive("bbbb", Body::Hello { username: "Bo".into(), ack: true }, 1);
        assert_eq!(s.receive("bbbb", Body::Reply { share_id: "p".into(), version: 2, accepted: true }, 6), Effect::None);
    }

    #[test]
    fn change_summary_is_per_friend_and_history_is_pruned() {
        use crate::share::snapshot::SnapItem;
        let snap = |items: &[&str]| Snapshot { minecraft: "1.21.4".into(), loader: "vanilla".into(),
            items: items.iter().map(|t| SnapItem { key: format!("modrinth:{t}"), title: t.to_string(), path: format!("mods/{t}.jar"), enabled: true, size: 1, modified: 1 }).collect() };
        let mut o = OutShare { share_id: "p".into(), instance: "mine".into(), version: 3, pushed_at: 0, folders: vec!["config".into()],
            history: BTreeMap::from([(1, snap(&["A"])), (2, snap(&["A", "B"])), (3, snap(&["A", "B", "C"]))]), blob: None,
            recipients: vec![Recipient { pubkey: "x".into(), offered: 3, offered_at: 0, accepted: Some(1), declined: None },
                             Recipient { pubkey: "y".into(), offered: 3, offered_at: 0, accepted: None, declined: None }] };
        assert_eq!(o.changes_for("x").unwrap().added, vec!["B", "C"]);
        assert!(o.changes_for("y").is_none());
        o.prune_history();
        assert_eq!(o.history.keys().copied().collect::<Vec<_>>(), vec![1, 3]);
    }

    #[test]
    fn seen_ids_dedupe_and_catch_up_goes_back_three_days() {
        let mut s = State::default();
        assert!(s.mark_seen("e1", 100, 100));
        assert!(!s.mark_seen("e1", 100, 100));
        assert_eq!(s.catch_up_since(), 0);
        s.last_seen = 10 * 86400;
        assert_eq!(s.catch_up_since(), 7 * 86400);
    }

    #[test]
    fn removing_a_friend_keeps_installed_packs() {
        let mut s = befriended();
        s.receive(A, Body::Pack(offer("p", 1)), 5);
        s.receive(A, Body::Pack(offer("q", 1)), 5);
        s.incoming[1].status = InStatus::Accepted; s.incoming[1].instance = Some("q".into());
        s.remove_friend(A, 9);
        assert!(s.friends.is_empty());
        assert_eq!(s.incoming.len(), 1);
        assert_eq!(s.incoming[0].status, InStatus::Revoked);
    }

    #[test]
    fn state_saves_and_loads() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path());
        let mut s = befriended();
        s.username = Some("Me".into());
        s.save(&paths).unwrap();
        assert_eq!(State::load(&paths), s);
    }
}
