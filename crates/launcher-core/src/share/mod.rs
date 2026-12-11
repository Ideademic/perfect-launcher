//! Sharing instances with friends over Nostr and Blossom, with no server of our own.
//!
//! - Identity: one Nostr key pair per install (the shell keeps the secret in
//!   the OS keychain), with a username published as profile metadata.
//! - Friends: both sides paste each other's npub. Each sends a gift-wrapped
//!   hello carrying its username; once both have, they're mutual friends.
//!   Messages from anyone else are dropped.
//! - Packs: the creator exports the instance as a `.mrpack`, encrypts it with a
//!   fresh key ([`crypto`]), uploads it to several Blossom servers
//!   ([`blossom`]), and sends each recipient an [`message::Offer`] (where it is
//!   and the key) in a gift wrap ([`net`]). Receivers accept or decline;
//!   accepting downloads, verifies, decrypts and imports it like any pack
//!   file. Later pushes are offers of a newer version, applied with the
//!   modpack update machinery so worlds, the person's own content and edited
//!   configs stay.
//! - State: [`state::State`] in `<data>/sharing/state.json`; each linked
//!   instance also has `.perfectlauncher/share.json` ([`Link`]), which a
//!   duplicate doesn't copy.

pub mod blossom;
pub mod crypto;
pub mod message;
pub mod net;
pub mod snapshot;
pub mod state;

use crate::content::export::{self, Skipped};
use crate::content::modpack::{self, Imported, PackUpdated};
use crate::content::Content;
use crate::error::IoCtx;
use crate::http::Http;
use crate::instance::Instance;
use crate::paths::{ensure_parent, Paths};
use crate::{Error, Result};
use message::{Blob, Offer};
use serde::{Deserialize, Serialize};
use state::OutShare;
use std::path::PathBuf;

pub use nostr::prelude::Keys;

/// Public relays used unless the person changes them (Settings → Sharing → Advanced).
pub const DEFAULT_RELAYS: &[&str] = &["wss://nos.lol", "wss://relay.primal.net", "wss://relay.snort.social", "wss://offchain.pub", "wss://relay.nostr.net"];
/// Public Blossom servers that take uploads without payment.
pub const DEFAULT_SERVERS: &[&str] = &["https://nostr.download", "https://blossom.yakihonne.com", "https://blossom.ditto.pub", "https://files.sovbit.host", "https://blossom.data.haus"];

/// The error when no server has a pack any more. The UI turns it into
/// "ask <name> to share it again"; the engine's text stays English.
pub const GONE: &str = "SHARE_GONE";

/// A new share id.
pub fn new_share_id() -> String { uuid::Uuid::new_v4().to_string() }

pub fn default_relays() -> Vec<String> { DEFAULT_RELAYS.iter().map(|s| s.to_string()).collect() }
pub fn default_servers() -> Vec<String> { DEFAULT_SERVERS.iter().map(|s| s.to_string()).collect() }

/// How an instance is tied to a share: `instances/<id>/.perfectlauncher/share.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    pub share_id: String,
    /// True for the creator's instance, false for one received from `from`.
    pub owner: bool,
    /// The creator's hex key, on a received instance.
    #[serde(default)]
    pub from: Option<String>,
}

/// The link file's place, relative to the instance folder (instance::duplicate skips it).
pub const LINK_FILE: &str = ".perfectlauncher/share.json";

fn link_file(paths: &Paths, id: &str) -> PathBuf { paths.instance_dir(id).join(LINK_FILE) }

impl Link {
    pub fn load(paths: &Paths, id: &str) -> Option<Self> {
        std::fs::read(link_file(paths, id)).ok().and_then(|d| serde_json::from_slice(&d).ok())
    }
    pub fn save(&self, paths: &Paths, id: &str) -> Result<()> {
        let f = link_file(paths, id);
        ensure_parent(&f).at(&f)?;
        std::fs::write(&f, serde_json::to_vec_pretty(self).unwrap()).at(&f)
    }
    pub fn remove(paths: &Paths, id: &str) { let _ = std::fs::remove_file(link_file(paths, id)); }
}

/// A pushed version, uploaded and ready to offer.
#[derive(Debug, Clone)]
pub struct Prepared {
    pub blob: Blob,
    pub snapshot: snapshot::Snapshot,
    /// Content left out of the pack (the export's reasons).
    pub skipped: Vec<Skipped>,
    /// Servers that refused the upload, with why.
    pub failed: Vec<(String, String)>,
    /// The pack's size before encryption.
    pub size: u64,
}

/// Build version `version` of `inst` as a pack (content plus the top-level
/// `folders`), encrypt it and upload it to `servers`. Fails when no server took it.
#[allow(clippy::too_many_arguments)]
pub async fn prepare(c: &Content, paths: &Paths, http: &Http, keys: &Keys, inst: &Instance, version: u32, folders: &[String], servers: &[String], symbol_png: Option<&[u8]>) -> Result<Prepared> {
    let snapshot = snapshot::take(paths, inst);
    let dest = paths.cache().join("share").join(format!("{}-{}-{}.mrpack", inst.id, version, chrono::Utc::now().timestamp_millis()));
    let exported = export::export_shared(c, paths, inst, &version.to_string(), folders, &dest, symbol_png).await;
    let bytes = exported.as_ref().ok().map(|_| std::fs::read(&dest));
    let _ = std::fs::remove_file(&dest);
    let exported = exported?;
    let bytes = bytes.unwrap().at(&dest)?;
    let (enc, key) = crypto::encrypt(&bytes)?;
    let sha256 = crypto::sha256_hex(&enc);
    let (ok, failed) = blossom::upload(http, keys, servers, &enc).await?;
    if ok.is_empty() {
        let why = failed.first().map(|(s, e)| format!(" ({s}: {e})")).unwrap_or_default();
        return Err(Error::Other(format!("None of the Blossom servers took the pack{why}. Check your internet connection, or the servers in Settings → Sharing.")));
    }
    Ok(Prepared { blob: Blob { sha256, size: enc.len() as u64, servers: ok, key }, snapshot, skipped: exported.skipped, failed, size: bytes.len() as u64 })
}

/// The offer of `out`'s newest version for `pubkey` (with what changed since the version they have).
pub fn offer_for(out: &OutShare, inst: &Instance, pubkey: &str, now: i64) -> Option<Offer> {
    Some(Offer {
        share_id: out.share_id.clone(), name: inst.name.clone(), version: out.version, minecraft: inst.minecraft.clone(),
        loader: snapshot::loader_label(inst), blob: out.blob.clone()?, changes: out.changes_for(pubkey), sent_at: now,
    })
}

/// Download, check and decrypt an offered pack. [`GONE`] when no server has it.
pub async fn fetch(http: &Http, offer: &Offer) -> Result<Vec<u8>> {
    let enc = blossom::download(http, &offer.blob.servers, &offer.blob.sha256).await.ok_or_else(|| Error::Other(GONE.into()))?;
    crypto::decrypt(&enc, &offer.blob.key)
}

fn temp_pack(paths: &Paths, bytes: &[u8]) -> Result<PathBuf> {
    let f = paths.cache().join("share").join(format!("received-{}.mrpack", chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()));
    ensure_parent(&f).at(&f)?;
    std::fs::write(&f, bytes).at(&f)?;
    Ok(f)
}

/// Accept an offer from `from` (hex key): a new instance made from the pack, linked to the share.
pub async fn accept(c: &Content, paths: &Paths, http: &Http, offer: &Offer, from: &str) -> Result<Imported> {
    let bytes = fetch(http, offer).await?;
    let f = temp_pack(paths, &bytes)?;
    let r = modpack::import_file(c, paths, &f).await;
    let _ = std::fs::remove_file(&f);
    let r = r?;
    Link { share_id: offer.share_id.clone(), owner: false, from: Some(from.to_string()) }.save(paths, &r.instance.id)?;
    Ok(r)
}

/// Update a received instance to the offered version, keeping worlds, the person's own content and edited configs.
pub async fn update(c: &Content, paths: &Paths, http: &Http, inst: &Instance, offer: &Offer, installed: u32) -> Result<PackUpdated> {
    let bytes = fetch(http, offer).await?;
    let f = temp_pack(paths, &bytes)?;
    let r = modpack::update_from_file(c, paths, inst, &f, &format!("version {installed}"), &format!("version {}", offer.version)).await;
    let _ = std::fs::remove_file(&f);
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instance::{Loader, LoaderKind};

    fn put(game: &std::path::Path, rel: &str, data: &[u8]) {
        std::fs::create_dir_all(game.join(rel).parent().unwrap()).unwrap();
        std::fs::write(game.join(rel), data).unwrap();
    }

    /// The pack a share sends, imported and then updated on the other side:
    /// worlds, the receiver's own mods and edited configs survive.
    #[tokio::test]
    async fn shared_pack_imports_and_updates_without_touching_the_receivers_stuff() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path());
        let c = Content::new(Http::new(), None);
        let inst = Instance::new(&paths, "Friends SMP", "1.21.4", Loader { kind: LoaderKind::Fabric, version: Some("0.16.14".into()) });
        inst.save(&paths).unwrap();
        let game = inst.game_dir(&paths);
        put(&game, "mods/mine.jar", b"creator's mod");
        put(&game, "config/a.toml", b"a=1");
        put(&game, "options.txt", b"fov:90");
        put(&game, "saves/Creator World/level.dat", b"world");

        let entries: Vec<String> = export::share_entries(&paths, &inst).into_iter().map(|e| format!("{}:{}", e.name, e.default_on)).collect();
        assert_eq!(entries, ["config:true", "options.txt:false", "saves:false"]);

        let v1 = dir.path().join("v1.mrpack");
        export::export_shared(&c, &paths, &inst, "1", &["config".into()], &v1, None).await.unwrap();
        let received = modpack::import_file(&c, &paths, &v1).await.unwrap().instance;
        let g2 = received.game_dir(&paths);
        assert_eq!(std::fs::read(g2.join("mods/mine.jar")).unwrap(), b"creator's mod");
        assert_eq!(std::fs::read(g2.join("config/a.toml")).unwrap(), b"a=1");
        assert!(!g2.join("options.txt").exists() && !g2.join("saves").exists());

        // The receiver plays: a world, their own mod, an edited config.
        put(&g2, "saves/My World/level.dat", b"mine");
        put(&g2, "mods/own.jar", b"receiver's mod");
        put(&g2, "config/a.toml", b"a=receiver");
        // The creator adds a mod, removes theirs, changes configs and sends worlds too.
        put(&game, "mods/two.jar", b"second");
        std::fs::remove_file(game.join("mods/mine.jar")).unwrap();
        put(&game, "config/a.toml", b"a=2");
        put(&game, "config/b.toml", b"b=1");
        let v2 = dir.path().join("v2.mrpack");
        export::export_shared(&c, &paths, &inst, "2", &["config".into(), "saves".into()], &v2, None).await.unwrap();
        let r = modpack::update_from_file(&c, &paths, &received, &v2, "version 1", "version 2").await.unwrap();
        assert_eq!(r.to, "version 2");
        assert_eq!(r.kept_changes, ["config/a.toml"]);
        assert_eq!(std::fs::read(g2.join("mods/two.jar")).unwrap(), b"second");
        assert!(!g2.join("mods/mine.jar").exists(), "the creator's removed mod goes");
        assert_eq!(std::fs::read(g2.join("mods/own.jar")).unwrap(), b"receiver's mod");
        assert_eq!(std::fs::read(g2.join("config/a.toml")).unwrap(), b"a=receiver");
        assert_eq!(std::fs::read(g2.join("config/b.toml")).unwrap(), b"b=1");
        assert_eq!(std::fs::read(g2.join("saves/My World/level.dat")).unwrap(), b"mine");
        assert_eq!(std::fs::read(g2.join("saves/Creator World/level.dat")).unwrap(), b"world");
        assert!(Instance::load(&paths, &received.id).unwrap().source.is_none());
    }

    #[test]
    fn links_are_not_duplicated() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path());
        let inst = Instance::new(&paths, "Shared", "1.21.4", Loader { kind: LoaderKind::Vanilla, version: None });
        inst.save(&paths).unwrap();
        let link = Link { share_id: "s".into(), owner: true, from: None };
        link.save(&paths, &inst.id).unwrap();
        assert_eq!(Link::load(&paths, &inst.id), Some(link));
        let copy = inst.duplicate(&paths, "Shared copy").unwrap();
        assert_eq!(Link::load(&paths, &copy.id), None);
    }
}
