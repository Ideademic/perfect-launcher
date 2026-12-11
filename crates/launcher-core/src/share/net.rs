//! The Nostr side: a relay pool (rust-nostr's `nostr-sdk`) that sends
//! gift-wrapped messages to friends and receives the ones addressed to us.

use super::message::{Message, RUMOR_KIND};
use crate::{Error, Result};
use nostr_sdk::prelude::*;
use std::time::Duration;

/// Relays keep our gift wraps this long (NIP-40), longer than any pack stays on Blossom.
const WRAP_TTL: Duration = Duration::from_secs(30 * 86400);

/// A message that arrived.
#[derive(Debug, Clone)]
pub struct Incoming {
    /// The gift wrap's id (for de-duplication).
    pub id: String,
    /// The gift wrap's (randomized) date.
    pub wrapped_at: i64,
    /// The sender's hex key (from the seal, which they signed).
    pub sender: String,
    /// The rumor's date: when it was written.
    pub sent_at: i64,
    pub message: Message,
}

#[derive(Clone)]
pub struct Net {
    client: Client,
    keys: Keys,
}

/// Parse an npub (or a 64-char hex key) into a public key.
pub fn parse_pubkey(s: &str) -> Option<PublicKey> {
    let s = s.trim().trim_start_matches("nostr:");
    if s.starts_with("npub1") { PublicKey::from_bech32(s).ok() } else if s.len() == 64 { PublicKey::from_hex(s).ok() } else { None }
}

pub fn npub(pk: &PublicKey) -> String { pk.to_bech32().unwrap_or_else(|_| pk.to_hex()) }

/// The secret key as an nsec, for the keychain and a backup the person asked for.
pub fn nsec(keys: &Keys) -> String { keys.secret_key().to_bech32().unwrap_or_else(|_| keys.secret_key().to_secret_hex()) }

/// "wss://host" relay URLs only (ws:// for localhost tests).
pub fn normalize_relay(s: &str) -> Option<String> {
    let u = RelayUrl::parse(s.trim()).ok()?;
    let s = u.to_string();
    let local = s.contains("://localhost") || s.contains("://127.0.0.1");
    (s.starts_with("wss://") || local).then(|| s.trim_end_matches('/').to_string())
}

impl Net {
    /// A pool over `relays`, connecting in the background.
    pub async fn connect(keys: Keys, relays: &[String]) -> Net {
        // nostr-sdk's websockets build both of rustls's crypto backends in, so
        // rustls can't pick one by itself: use aws-lc-rs, like reqwest does.
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let client = Client::builder().build();
        for r in relays.iter().filter_map(|r| normalize_relay(r)) {
            let _ = client.add_relay(r.as_str()).await;
        }
        client.connect().await;
        Net { client, keys }
    }

    pub fn keys(&self) -> &Keys { &self.keys }

    /// Wait up to `timeout` for at least one relay to be up.
    pub async fn wait_connected(&self, timeout: Duration) { self.client.connect().and_wait(timeout).await; }

    /// How many relays are connected now.
    pub async fn connected(&self) -> usize {
        self.client.relays().await.values().filter(|r| r.status() == RelayStatus::Connected).count()
    }

    /// Send `msg` to `to`, gift-wrapped. Ok with the number of relays that took it.
    pub async fn send(&self, to: &str, msg: &Message) -> Result<usize> {
        let to = PublicKey::from_hex(to).map_err(|_| Error::Other("That friend's key isn't valid.".into()))?;
        let rumor = EventBuilder::new(Kind::Custom(RUMOR_KIND), msg.to_json()).tag(Tag::public_key(to)).finalize_unsigned(self.keys.public_key());
        let wrap = GiftWrapBuilder::new(to, rumor).expiration(WRAP_TTL).finalize(&self.keys)
            .map_err(|e| Error::Other(format!("Couldn't encrypt the message: {e}")))?;
        let out = self.client.send_event(&wrap).await.map_err(|e| Error::Other(format!("Couldn't reach the Nostr relays: {e}")))?;
        if out.success.is_empty() {
            let why = out.failed.values().next().cloned().unwrap_or_else(|| "no relay is connected".into());
            return Err(Error::Other(format!("No Nostr relay took the message ({why}). Check your internet connection.")));
        }
        Ok(out.success.len())
    }

    /// Publish our profile (kind 0) with `username`, so the name is also visible to other Nostr apps.
    pub async fn publish_profile(&self, username: &str) -> Result<()> {
        let ev = Metadata::new().name(username).display_name(username).into_event_builder().finalize(&self.keys)
            .map_err(|e| Error::Other(e.to_string()))?;
        self.client.send_event(&ev).await.map_err(|e| Error::Other(format!("Couldn't reach the Nostr relays: {e}")))?;
        Ok(())
    }

    /// The name in someone's profile (kind 0), if a relay has one.
    pub async fn fetch_username(&self, pubkey: &str) -> Option<String> {
        let pk = PublicKey::from_hex(pubkey).ok()?;
        let evs = self.client.fetch_events(Filter::new().kind(Kind::Metadata).author(pk).limit(1)).timeout(Duration::from_secs(8)).await.ok()?;
        let ev = evs.into_iter().max_by_key(|e| e.created_at)?;
        let m = Metadata::from_json(&ev.content).ok()?;
        m.name.or(m.display_name).filter(|n| !n.trim().is_empty())
    }

    fn inbox(&self, since: i64) -> Filter {
        Filter::new().kind(Kind::GiftWrap).pubkey(self.keys.public_key()).since(Timestamp::from_secs(since.max(0) as u64))
    }

    /// Everything addressed to us since `since` that relays still have.
    pub async fn fetch(&self, since: i64, timeout: Duration) -> Vec<Incoming> {
        let Ok(evs) = self.client.fetch_events(self.inbox(since)).timeout(timeout).await else { return vec![] };
        evs.into_iter().filter_map(|e| self.open(&e)).collect()
    }

    /// Keep receiving messages addressed to us (dated from `since` on) until the pool shuts down.
    pub async fn listen(&self, since: i64, mut on: impl FnMut(Incoming)) -> Result<()> {
        let mut notes = self.client.notifications();
        self.client.subscribe(self.inbox(since)).await.map_err(|e| Error::Other(format!("Couldn't reach the Nostr relays: {e}")))?;
        use futures::StreamExt as _;
        while let Some(n) = notes.next().await {
            match n {
                ClientNotification::Event { event, .. } => if let Some(m) = self.open(&event) { on(m) },
                ClientNotification::Shutdown => break,
                _ => {}
            }
        }
        Ok(())
    }

    /// Unwrap a gift wrap meant for us; None for anything else.
    pub fn open(&self, wrap: &Event) -> Option<Incoming> {
        if wrap.kind != Kind::GiftWrap { return None; }
        let g = UnwrappedGift::from_gift_wrap(&self.keys, wrap).ok()?;
        if g.rumor.kind != Kind::Custom(RUMOR_KIND) || g.rumor.pubkey != g.sender { return None; }
        let message = Message::parse(&g.rumor.content)?;
        Some(Incoming {
            id: wrap.id.to_hex(), wrapped_at: wrap.created_at.as_secs() as i64, sender: g.sender.to_hex(),
            sent_at: g.rumor.created_at.as_secs() as i64, message,
        })
    }

    pub async fn shutdown(&self) { self.client.shutdown().await; }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::share::message::Body;

    #[test]
    fn keys_parse_from_npub_or_hex() {
        let k = Keys::generate();
        let n = npub(&k.public_key());
        assert!(n.starts_with("npub1"));
        assert_eq!(parse_pubkey(&n), Some(k.public_key()));
        assert_eq!(parse_pubkey(&format!(" nostr:{n} ")), Some(k.public_key()));
        assert_eq!(parse_pubkey(&k.public_key().to_hex()), Some(k.public_key()));
        assert_eq!(parse_pubkey("npub1nope"), None);
        assert_eq!(parse_pubkey(""), None);
    }

    #[test]
    fn relays_must_be_wss() {
        assert_eq!(normalize_relay("wss://relay.damus.io").as_deref(), Some("wss://relay.damus.io"));
        assert_eq!(normalize_relay("ws://relay.example"), None);
        assert_eq!(normalize_relay("https://relay.example"), None);
    }

    #[tokio::test]
    async fn gift_wraps_open_only_for_the_receiver() {
        let (a, b, c) = (Keys::generate(), Keys::generate(), Keys::generate());
        let msg = Message::new(Body::Hello { username: "Ana".into(), ack: false });
        let rumor = EventBuilder::new(Kind::Custom(RUMOR_KIND), msg.to_json()).tag(Tag::public_key(b.public_key())).finalize_unsigned(a.public_key());
        let wrap = GiftWrapBuilder::new(b.public_key(), rumor).expiration(WRAP_TTL).finalize(&a).unwrap();
        // The outer event says nothing about the sender.
        assert_ne!(wrap.pubkey, a.public_key());
        let as_b = Net { client: Client::builder().build(), keys: b.clone() };
        let got = as_b.open(&wrap).unwrap();
        assert_eq!(got.sender, a.public_key().to_hex());
        assert_eq!(got.message, msg);
        let as_c = Net { client: Client::builder().build(), keys: c };
        assert!(as_c.open(&wrap).is_none());
    }
}
