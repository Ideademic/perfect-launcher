//! Sharing instances with friends (Nostr + Blossom; see launcher_core::share).
//! The secret key lives in the OS keychain only. A background task keeps a
//! relay subscription open and turns incoming messages into state changes,
//! announced to the UI as `sharing-changed`.

use crate::{content_api, e, import_result, store, AppState, ImportResult, Res};
use crate::content_cmds::PackUpdateResult;
use launcher_core::content::export::{self, ShareEntry};
use launcher_core::instance::Instance;
use launcher_core::share::message::{clean_username, Body, Changes, Message};
use launcher_core::share::net::{npub, parse_pubkey, Net};
use launcher_core::share::state::{Effect, InShare, InStatus, OutShare, RecipientStatus, State, UpdateState};
use launcher_core::share::{self, snapshot, Keys, Link};
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State as TState};

/// Sharing's part of the app state (managed beside `AppState`).
#[derive(Default)]
pub struct Sharing {
    state: Mutex<Option<State>>,
    keys: Mutex<Option<Keys>>,
    net: Mutex<Option<Net>>,
    /// Bumped on every (re)start, so an old relay task stops.
    generation: AtomicU64,
    /// Instances being pushed right now.
    pushing: Mutex<Vec<String>>,
}

fn now() -> i64 { chrono::Utc::now().timestamp() }

impl Sharing {
    /// Run `f` on the state (loaded on first use), saving it afterwards.
    fn with<T>(&self, paths: &launcher_core::paths::Paths, f: impl FnOnce(&mut State) -> T) -> T {
        let mut g = self.state.lock().unwrap();
        let st = g.get_or_insert_with(|| State::load(paths));
        let r = f(st);
        let _ = st.save(paths);
        r
    }
    fn read<T>(&self, paths: &launcher_core::paths::Paths, f: impl FnOnce(&State) -> T) -> T {
        let mut g = self.state.lock().unwrap();
        f(g.get_or_insert_with(|| State::load(paths)))
    }
    fn net(&self) -> Option<Net> { self.net.lock().unwrap().clone() }
    fn keys(&self) -> Option<Keys> { self.keys.lock().unwrap().clone() }
}

fn changed(app: &AppHandle) { let _ = app.emit("sharing-changed", ()); }

fn relays(s: &AppState) -> Vec<String> {
    let r = s.settings.lock().unwrap().share_relays.clone();
    if r.is_empty() { share::default_relays() } else { r }
}
fn servers(s: &AppState) -> Vec<String> {
    let r = s.settings.lock().unwrap().share_servers.clone();
    if r.is_empty() { share::default_servers() } else { r }
}

// ---------- the relay task ----------

/// Start sharing in the background (at startup): read the key, connect, listen.
pub fn start(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move { restart(&app).await });
}

/// (Re)connect with the current key and relays; the previous connection stops.
pub async fn restart(app: &AppHandle) {
    let sh = app.state::<Sharing>();
    let st = app.state::<Arc<AppState>>();
    let generation = sh.generation.fetch_add(1, Ordering::SeqCst) + 1;
    if let Some(old) = sh.net.lock().unwrap().take() { tauri::async_runtime::spawn(async move { old.shutdown().await }); }
    let has_identity = sh.read(&st.paths, |s| s.pubkey.is_some());
    if !has_identity { changed(app); return; }
    // The first keychain read in a run can take a moment: off the async threads.
    let keys = match sh.keys() {
        Some(k) => Some(k),
        None => tauri::async_runtime::spawn_blocking(|| store::load_share_key().and_then(|k| Keys::parse(&k).ok())).await.ok().flatten(),
    };
    let Some(keys) = keys else { changed(app); return };
    *sh.keys.lock().unwrap() = Some(keys.clone());
    let net = Net::connect(keys, &relays(&st)).await;
    if sh.generation.load(Ordering::SeqCst) != generation { net.shutdown().await; return; }
    *sh.net.lock().unwrap() = Some(net.clone());
    changed(app);
    let since = sh.read(&st.paths, |s| s.catch_up_since());

    // Hellos to friends who haven't answered yet (they may have added us since), once connected.
    {
        let (app, net) = (app.clone(), net.clone());
        tauri::async_runtime::spawn(async move {
            net.wait_connected(Duration::from_secs(15)).await;
            changed(&app);
            let (sh, st) = (app.state::<Sharing>(), app.state::<Arc<AppState>>());
            let (name, waiting): (String, Vec<String>) = sh.read(&st.paths, |s| (s.username.clone().unwrap_or_default(), s.friends.iter().filter(|f| !f.mutual).map(|f| f.pubkey.clone()).collect()));
            for f in waiting { let _ = net.send(&f, &Message::new(Body::Hello { username: name.clone(), ack: false })).await; }
        });
    }
    // While connected, remember that we were online (a later catch-up starts from there).
    {
        let (app, net) = (app.clone(), net.clone());
        tauri::async_runtime::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(120)).await;
                let (sh, st) = (app.state::<Sharing>(), app.state::<Arc<AppState>>());
                if sh.generation.load(Ordering::SeqCst) != generation { break; }
                if net.connected().await > 0 { sh.with(&st.paths, |s| s.last_seen = now() - 60); }
            }
        });
    }
    // Messages: the catch-up and then live ones, until this connection is replaced.
    let app2 = app.clone();
    tauri::async_runtime::spawn(async move { let _ = net.listen(since, move |m| on_message(&app2, m)).await; });
}

fn on_message(app: &AppHandle, m: share::net::Incoming) {
    let (sh, st) = (app.state::<Sharing>(), app.state::<Arc<AppState>>());
    let effect = sh.with(&st.paths, |s| {
        if !s.mark_seen(&m.id, m.wrapped_at, now()) { return Effect::None; }
        s.receive(&m.sender, m.message.body.clone(), now())
    });
    match effect {
        Effect::None => {}
        Effect::Changed => changed(app),
        Effect::Ack { to } => {
            changed(app);
            let name = sh.read(&st.paths, |s| s.username.clone().unwrap_or_default());
            if let Some(net) = sh.net() {
                tauri::async_runtime::spawn(async move { let _ = net.send(&to, &Message::new(Body::Hello { username: name, ack: true })).await; });
            }
        }
    }
}

/// Send `msg` to `to` in the background (best effort; relays keep it for offline friends).
fn send_later(sh: &Sharing, to: String, msg: Message) {
    if let Some(net) = sh.net() { tauri::async_runtime::spawn(async move { let _ = net.send(&to, &msg).await; }); }
}

// ---------- overview ----------

#[derive(Serialize)]
pub struct Identity { username: String, npub: String, pubkey: String }

#[derive(Serialize)]
pub struct FriendInfo { pubkey: String, npub: String, username: Option<String>, mutual: bool, added: i64, mutual_at: Option<i64> }

/// Someone who added this person but isn't a friend here yet.
#[derive(Serialize)]
pub struct RequestInfo { pubkey: String, npub: String, username: String, at: i64 }

#[derive(Serialize)]
pub struct IncomingInfo {
    share_id: String,
    from: String,
    from_name: String,
    name: String,
    version: u32,
    minecraft: String,
    loader: String,
    size: u64,
    status: InStatus,
    instance: Option<String>,
    installed: Option<u32>,
    update: UpdateState,
    changes: Option<Changes>,
    received_at: i64,
    /// When the friend stopped sharing it.
    revoked_at: Option<i64>,
}

#[derive(Serialize)]
pub struct Overview {
    identity: Option<Identity>,
    /// Show the first-launch question about sharing.
    onboarding: bool,
    connected: usize,
    relays: usize,
    friends: Vec<FriendInfo>,
    /// Packs friends shared: pending ones (shown grayed in the Library) and installed ones (update badges).
    incoming: Vec<IncomingInfo>,
    /// Friend requests: people who added this person (Add or Ignore).
    requests: Vec<RequestInfo>,
}

fn incoming_info(s: &State, i: &InShare) -> IncomingInfo {
    IncomingInfo {
        share_id: i.share_id.clone(), from: i.from.clone(), from_name: s.name_of(&i.from), name: i.offer.name.clone(), version: i.offer.version,
        minecraft: i.offer.minecraft.clone(), loader: i.offer.loader.clone(), size: i.offer.blob.size, status: i.status, instance: i.instance.clone(),
        installed: i.installed, update: i.update_state(), changes: i.offer.changes.clone(), received_at: i.received_at, revoked_at: i.revoked_at,
    }
}

/// Forget shares whose instance was deleted (or whose link is gone).
fn prune(sh: &Sharing, paths: &launcher_core::paths::Paths) {
    let mut g = sh.state.lock().unwrap();
    let s = g.get_or_insert_with(|| State::load(paths));
    let linked = |id: &str| Link::load(paths, id).is_some();
    if s.prune(linked) { let _ = s.save(paths); }
}

#[tauri::command]
pub async fn sharing_overview(sh: TState<'_, Sharing>, st: TState<'_, Arc<AppState>>) -> Res<Overview> {
    prune(&sh, &st.paths);
    let (connected, relays) = match sh.net() { Some(n) => (n.connected().await, relays(&st).len()), None => (0, relays(&st).len()) };
    let keys = sh.keys();
    Ok(sh.read(&st.paths, |s| Overview {
        identity: match (&s.username, &keys) {
            (Some(u), Some(k)) => Some(Identity { username: u.clone(), npub: npub(&k.public_key()), pubkey: k.public_key().to_hex() }),
            _ => None,
        },
        onboarding: !s.onboarded && s.pubkey.is_none(),
        connected, relays,
        friends: s.friends.iter().map(|f| FriendInfo {
            pubkey: f.pubkey.clone(), npub: parse_pubkey(&f.pubkey).map(|p| npub(&p)).unwrap_or_default(), username: f.username.clone(), mutual: f.mutual, added: f.added, mutual_at: f.mutual_at,
        }).collect(),
        incoming: s.incoming.iter().filter(|i| i.status != InStatus::Declined).map(|i| incoming_info(s, i)).collect(),
        requests: s.requests.iter().rev().map(|r| RequestInfo {
            pubkey: r.pubkey.clone(), npub: parse_pubkey(&r.pubkey).map(|p| npub(&p)).unwrap_or_default(), username: r.username.clone(), at: r.at,
        }).collect(),
    }))
}

// ---------- identity ----------

/// Set the username; the first time, this creates the identity (a new key in the keychain).
#[tauri::command]
pub async fn sharing_set_username(app: AppHandle, sh: TState<'_, Sharing>, st: TState<'_, Arc<AppState>>, username: String) -> Res<()> {
    let name = clean_username(&username);
    if name.is_empty() { return Err("Choose a username first.".into()); }
    let created = if sh.read(&st.paths, |s| s.pubkey.is_some()) && sh.keys().is_some() {
        false
    } else {
        let keys = match tauri::async_runtime::spawn_blocking(|| store::load_share_key().and_then(|k| Keys::parse(&k).ok())).await.ok().flatten() {
            Some(k) => k,
            None => {
                let k = Keys::generate();
                let nsec = launcher_core::share::net::nsec(&k);
                tauri::async_runtime::spawn_blocking(move || store::save_share_key(&nsec)).await.map_err(e)??;
                k
            }
        };
        let pk = keys.public_key().to_hex();
        *sh.keys.lock().unwrap() = Some(keys);
        sh.with(&st.paths, |s| set_identity(s, pk));
        true
    };
    sh.with(&st.paths, |s| { s.username = Some(name.clone()); s.onboarded = true; });
    if created {
        restart(&app).await;
    } else if let Some(net) = sh.net() {
        let friends: Vec<String> = sh.read(&st.paths, |s| s.friends.iter().filter(|f| f.mutual).map(|f| f.pubkey.clone()).collect());
        tauri::async_runtime::spawn(async move {
            for f in friends { let _ = net.send(&f, &Message::new(Body::Hello { username: name.clone(), ack: true })).await; }
        });
    }
    // The name also goes into the public profile (kind 0), once connected.
    if let Some(net) = sh.net() {
        let name = sh.read(&st.paths, |s| s.username.clone().unwrap_or_default());
        tauri::async_runtime::spawn(async move { net.wait_connected(Duration::from_secs(15)).await; let _ = net.publish_profile(&name).await; });
    }
    changed(&app);
    Ok(())
}

/// "Not now" on the first-launch question.
#[tauri::command]
pub fn sharing_skip_onboarding(sh: TState<'_, Sharing>, st: TState<'_, Arc<AppState>>) {
    sh.with(&st.paths, |s| s.onboarded = true);
}

/// The secret key (nsec), for a backup the person asked to see.
#[tauri::command]
pub fn sharing_secret(sh: TState<'_, Sharing>) -> Res<String> {
    sh.keys().map(|k| launcher_core::share::net::nsec(&k)).ok_or_else(|| "Sharing isn't set up on this computer yet.".into())
}

/// Replace the identity with an imported secret key (nsec). Friends stay, but
/// count as waiting until they answer the new key's hello.
#[tauri::command]
pub async fn sharing_import_secret(app: AppHandle, sh: TState<'_, Sharing>, st: TState<'_, Arc<AppState>>, secret: String) -> Res<()> {
    let keys = Keys::parse(secret.trim()).map_err(|_| "That isn't a valid secret key. It starts with nsec1.".to_string())?;
    let nsec = launcher_core::share::net::nsec(&keys);
    tauri::async_runtime::spawn_blocking(move || store::save_share_key(&nsec)).await.map_err(e)??;
    let pk = keys.public_key().to_hex();
    *sh.keys.lock().unwrap() = Some(keys);
    sh.with(&st.paths, |s| {
        set_identity(s, pk);
        s.onboarded = true;
        if s.username.is_none() { s.username = Some("Player".into()); }
    });
    restart(&app).await;
    Ok(())
}

/// Switch the state to key `pk`. A different key than before: friends wait
/// for its hello again, and messages are fetched from the start.
fn set_identity(s: &mut State, pk: String) {
    if s.pubkey.as_deref() != Some(pk.as_str()) {
        for f in &mut s.friends { f.mutual = false; }
        s.seen.clear();
        s.last_seen = 0;
    }
    s.pubkey = Some(pk);
}

// ---------- friends ----------

#[tauri::command]
pub async fn sharing_add_friend(app: AppHandle, sh: TState<'_, Sharing>, st: TState<'_, Arc<AppState>>, key: String) -> Res<()> {
    let pk = parse_pubkey(&key).ok_or("That isn't a friend key. Ask them for theirs: it starts with npub1.")?.to_hex();
    if sh.keys().is_some_and(|k| k.public_key().to_hex() == pk) { return Err("That's your own key. Paste your friend's key instead.".into()); }
    // Adding someone who sent a friend request makes it mutual at once: our hello answers theirs.
    let added = sh.with(&st.paths, |s| s.add_friend(&pk, now()).then(|| s.friend(&pk).is_some_and(|f| f.mutual)));
    let Some(ack) = added else { return Err("They're already in your friends.".into()) };
    let name = sh.read(&st.paths, |s| s.username.clone().unwrap_or_default());
    send_later(&sh, pk, Message::new(Body::Hello { username: name, ack }));
    changed(&app);
    Ok(())
}

#[tauri::command]
pub fn sharing_remove_friend(app: AppHandle, sh: TState<'_, Sharing>, st: TState<'_, Arc<AppState>>, pubkey: String) {
    let shares: Vec<String> = sh.with(&st.paths, |s| {
        let ids = s.outgoing.iter().filter(|o| o.recipients.iter().any(|r| r.pubkey == pubkey)).map(|o| o.share_id.clone()).collect();
        s.remove_friend(&pubkey, now());
        ids
    });
    for share_id in shares { send_later(&sh, pubkey.clone(), Message::new(Body::Revoke { share_id })); }
    changed(&app);
}

/// Ignore a friend request: it goes away, and that key's hellos stay silent (adding them by key still works).
#[tauri::command]
pub fn sharing_ignore_request(app: AppHandle, sh: TState<'_, Sharing>, st: TState<'_, Arc<AppState>>, pubkey: String) {
    sh.with(&st.paths, |s| s.ignore_request(&pubkey));
    changed(&app);
}

// ---------- an instance's Sharing tab ----------

#[derive(Serialize)]
pub struct RecipientInfo { pubkey: String, name: String, status: RecipientStatus, offered: u32, accepted: Option<u32>, offered_at: i64 }

#[derive(Serialize)]
pub struct OwnerInfo {
    share_id: String,
    version: u32,
    pushed_at: i64,
    folders: Vec<String>,
    /// The instance changed since the last push (content, Minecraft or loader).
    changed: bool,
    /// What changed since the last push.
    changes: Option<Changes>,
    recipients: Vec<RecipientInfo>,
}

#[derive(Serialize)]
pub struct ShareInfo {
    /// What can be sent besides content.
    entries: Vec<ShareEntry>,
    owner: Option<OwnerInfo>,
    receiver: Option<IncomingInfo>,
    pushing: bool,
}

fn owner_info(paths: &launcher_core::paths::Paths, s: &State, o: &OutShare, inst: &Instance) -> OwnerInfo {
    let now_snap = snapshot::take(paths, inst);
    let (changed, changes) = match o.latest() {
        Some(prev) => (snapshot::changed(prev, &now_snap), Some(snapshot::diff(Some(prev), &now_snap, &o.folders))),
        None => (true, None),
    };
    OwnerInfo {
        share_id: o.share_id.clone(), version: o.version, pushed_at: o.pushed_at, folders: o.folders.clone(), changed, changes,
        recipients: o.recipients.iter().map(|r| RecipientInfo { pubkey: r.pubkey.clone(), name: s.name_of(&r.pubkey), status: r.status(), offered: r.offered, accepted: r.accepted, offered_at: r.offered_at }).collect(),
    }
}

fn info(sh: &Sharing, paths: &launcher_core::paths::Paths, inst: &Instance) -> ShareInfo {
    let link = Link::load(paths, &inst.id);
    let pushing = sh.pushing.lock().unwrap().contains(&inst.id);
    sh.read(paths, |s| ShareInfo {
        entries: export::share_entries(paths, inst),
        owner: link.as_ref().filter(|l| l.owner).and_then(|l| s.outgoing.iter().find(|o| o.share_id == l.share_id && o.instance == inst.id)).map(|o| owner_info(paths, s, o, inst)),
        receiver: link.as_ref().filter(|l| !l.owner).and_then(|_| s.incoming_for(&inst.id)).map(|i| incoming_info(s, i)),
        pushing,
    })
}

#[tauri::command]
pub fn share_info(sh: TState<'_, Sharing>, st: TState<'_, Arc<AppState>>, id: String) -> Res<ShareInfo> {
    let inst = Instance::load(&st.paths, &id).map_err(e)?;
    prune(&sh, &st.paths);
    Ok(info(&sh, &st.paths, &inst))
}

#[derive(Clone, Serialize)]
struct PushProgress { instance: String, stage: &'static str }

#[derive(Serialize)]
pub struct Pushed {
    info: ShareInfo,
    /// The version sent (a new one, or the last one again).
    version: u32,
    /// Friends the message couldn't be sent to right now.
    unsent: Vec<String>,
    skipped: Vec<export::Skipped>,
}

/// Clears an instance's "pushing" mark when dropped.
struct PushGuard<'a> { sh: &'a Sharing, id: String }
impl Drop for PushGuard<'_> {
    fn drop(&mut self) { self.sh.pushing.lock().unwrap().retain(|i| i != &self.id); }
}

/// Share instance `id` with `to` (hex keys), sending `folders` along with the
/// content. A new version is pushed (to everyone it's shared with) when the
/// instance or the folders changed since the last push, or the last upload
/// is gone; otherwise the last version goes to `to` again.
#[tauri::command]
pub async fn share_push(app: AppHandle, sh: TState<'_, Sharing>, st: TState<'_, Arc<AppState>>, id: String, to: Vec<String>, folders: Vec<String>, symbol_png: Option<String>) -> Res<Pushed> {
    let inst = Instance::load(&st.paths, &id).map_err(e)?;
    let (net, keys) = match (sh.net(), sh.keys()) { (Some(n), Some(k)) => (n, k), _ => return Err("Set up sharing first: choose a username in Settings → Sharing.".into()) };
    {
        let mut p = sh.pushing.lock().unwrap();
        if p.contains(&id) { return Err("This instance is already being shared. Wait for it to finish.".into()); }
        p.push(id.clone());
    }
    let _guard = PushGuard { sh: &sh, id: id.clone() };
    let progress = |stage: &'static str| { let _ = app.emit("share-progress", PushProgress { instance: id.clone(), stage }); };
    let emit_changed = || changed(&app);
    emit_changed();

    // The share (made on first use) and its link.
    let share_id = match Link::load(&st.paths, &id).filter(|l| l.owner) {
        Some(l) if sh.read(&st.paths, |s| s.outgoing.iter().any(|o| o.share_id == l.share_id)) => l.share_id,
        _ => {
            let sid = share::new_share_id();
            Link { share_id: sid.clone(), owner: true, from: None }.save(&st.paths, &id).map_err(e)?;
            sh.with(&st.paths, |s| {
                s.outgoing.retain(|o| o.instance != id);
                s.outgoing.push(OutShare { share_id: sid.clone(), instance: id.clone(), version: 0, pushed_at: 0, folders: folders.clone(), history: BTreeMap::new(), blob: None, recipients: vec![] });
            });
            sid
        }
    };
    let out = sh.read(&st.paths, |s| s.outgoing.iter().find(|o| o.share_id == share_id).cloned()).ok_or("This share is gone.")?;
    let mut folders = folders;
    folders.sort();
    folders.dedup();
    let mut prev_folders = out.folders.clone();
    prev_folders.sort();
    let now_snap = snapshot::take(&st.paths, &inst);
    let mut fresh = out.version == 0 || prev_folders != folders || out.latest().is_none_or(|p| snapshot::changed(p, &now_snap));
    if !fresh {
        progress("checking");
        fresh = match &out.blob { Some(b) => !share::blossom::available(&st.http, &b.servers, &b.sha256).await, None => true };
    }
    let mut skipped = vec![];
    let version = if fresh {
        progress("building");
        let png = symbol_png.and_then(|b| { use base64::Engine as _; base64::engine::general_purpose::STANDARD.decode(b.trim()).ok() });
        let version = out.version + 1;
        let prep = share::prepare(&content_api(&st), &st.paths, &st.http, &keys, &inst, version, &folders, &servers(&st), png.as_deref()).await.map_err(e)?;
        skipped = prep.skipped;
        sh.with(&st.paths, |s| if let Some(o) = s.outgoing.iter_mut().find(|o| o.share_id == share_id) {
            o.version = version;
            o.pushed_at = now();
            o.folders = folders.clone();
            o.history.insert(version, prep.snapshot);
            o.blob = Some(prep.blob);
            o.prune_history();
        });
        version
    } else {
        out.version
    };

    // Who gets it: the friends asked for, and on a new version everyone who has (or was offered) it, except those who declined.
    progress("sending");
    let mut targets: Vec<String> = to.clone();
    if fresh {
        for r in &out.recipients {
            if r.status() != RecipientStatus::Declined && !targets.contains(&r.pubkey) { targets.push(r.pubkey.clone()); }
        }
    }
    let mut unsent = vec![];
    for pk in targets {
        // Only to mutual friends.
        if !sh.read(&st.paths, |s| s.friend(&pk).is_some_and(|f| f.mutual)) { unsent.push(sh.read(&st.paths, |s| s.name_of(&pk))); continue; }
        let offer = sh.read(&st.paths, |s| s.outgoing.iter().find(|o| o.share_id == share_id).and_then(|o| share::offer_for(o, &inst, &pk, now())));
        let Some(offer) = offer else { continue };
        match net.send(&pk, &Message::new(Body::Pack(offer))).await {
            Ok(_) => sh.with(&st.paths, |s| s.record_offer(&share_id, &pk, version, now())),
            Err(_) => unsent.push(sh.read(&st.paths, |s| s.name_of(&pk))),
        }
    }
    drop(_guard);
    emit_changed();
    Ok(Pushed { info: info(&sh, &st.paths, &inst), version, unsent, skipped })
}

/// Stop sharing instance `id` with `pubkey`, or with everyone (and forget the share) when None.
#[tauri::command]
pub fn share_stop(app: AppHandle, sh: TState<'_, Sharing>, st: TState<'_, Arc<AppState>>, id: String, pubkey: Option<String>) -> Res<ShareInfo> {
    let inst = Instance::load(&st.paths, &id).map_err(e)?;
    let Some(link) = Link::load(&st.paths, &id).filter(|l| l.owner) else { return Ok(info(&sh, &st.paths, &inst)) };
    let gone: Vec<String> = sh.with(&st.paths, |s| {
        let Some(pos) = s.outgoing.iter().position(|o| o.share_id == link.share_id) else { return vec![] };
        match &pubkey {
            Some(pk) => {
                let o = &mut s.outgoing[pos];
                o.recipients.retain(|r| &r.pubkey != pk);
                o.prune_history();
                vec![pk.clone()]
            }
            None => s.outgoing.remove(pos).recipients.into_iter().map(|r| r.pubkey).collect(),
        }
    });
    if pubkey.is_none() { Link::remove(&st.paths, &id); }
    for pk in gone { send_later(&sh, pk, Message::new(Body::Revoke { share_id: link.share_id.clone() })); }
    changed(&app);
    Ok(info(&sh, &st.paths, &inst))
}

// ---------- receiving ----------

fn find_incoming(sh: &Sharing, paths: &launcher_core::paths::Paths, share_id: &str, from: &str) -> Res<InShare> {
    sh.read(paths, |s| s.incoming.iter().find(|i| i.share_id == share_id && i.from == from).cloned()).ok_or_else(|| "That pack isn't shared with you any more.".into())
}

/// Accept a pack a friend shared: download it and make an instance from it.
#[tauri::command]
pub async fn share_accept(app: AppHandle, sh: TState<'_, Sharing>, st: TState<'_, Arc<AppState>>, share_id: String, from: String) -> Res<ImportResult> {
    let i = find_incoming(&sh, &st.paths, &share_id, &from)?;
    if let Some(id) = i.instance.as_deref().filter(|id| Link::load(&st.paths, id).is_some()) {
        return Err(format!("You already have this pack (instance \"{id}\")."));
    }
    let r = share::accept(&content_api(&st), &st.paths, &st.http, &i.offer, &from).await.map_err(e)?;
    let inst_id = r.instance.id.clone();
    sh.with(&st.paths, |s| if let Some(x) = s.incoming.iter_mut().find(|x| x.share_id == share_id && x.from == from) {
        x.status = InStatus::Accepted;
        x.instance = Some(inst_id.clone());
        x.installed = Some(i.offer.version);
        x.dismissed = None;
    });
    send_later(&sh, from, Message::new(Body::Reply { share_id, version: i.offer.version, accepted: true }));
    changed(&app);
    Ok(import_result(r))
}

/// Decline a pack: hidden until the friend shares it again.
#[tauri::command]
pub fn share_decline(app: AppHandle, sh: TState<'_, Sharing>, st: TState<'_, Arc<AppState>>, share_id: String, from: String) -> Res<()> {
    let i = find_incoming(&sh, &st.paths, &share_id, &from)?;
    sh.with(&st.paths, |s| if let Some(x) = s.incoming.iter_mut().find(|x| x.share_id == share_id && x.from == from) { x.status = InStatus::Declined; });
    send_later(&sh, from, Message::new(Body::Reply { share_id, version: i.offer.version, accepted: false }));
    changed(&app);
    Ok(())
}

/// Update a received instance to the newest version its friend pushed.
#[tauri::command]
pub async fn share_update(app: AppHandle, sh: TState<'_, Sharing>, st: TState<'_, Arc<AppState>>, id: String) -> Res<PackUpdateResult> {
    st.not_busy(&id, "updating it")?;
    let inst = Instance::load(&st.paths, &id).map_err(e)?;
    let i = sh.read(&st.paths, |s| s.incoming_for(&id).cloned()).ok_or("This instance isn't a pack a friend shared.")?;
    if i.update_state() == UpdateState::None { return Err("This pack is already up to date.".into()); }
    let r = share::update(&content_api(&st), &st.paths, &st.http, &inst, &i.offer, i.installed.unwrap_or(0)).await.map_err(e)?;
    sh.with(&st.paths, |s| if let Some(x) = s.incoming.iter_mut().find(|x| x.share_id == i.share_id && x.from == i.from) {
        x.installed = Some(i.offer.version);
        x.dismissed = None;
    });
    send_later(&sh, i.from.clone(), Message::new(Body::Reply { share_id: i.share_id.clone(), version: i.offer.version, accepted: true }));
    changed(&app);
    Ok(r.into())
}

/// "Don't update and don't ask again" (until a newer version comes).
#[tauri::command]
pub fn share_dismiss(app: AppHandle, sh: TState<'_, Sharing>, st: TState<'_, Arc<AppState>>, id: String) {
    sh.with(&st.paths, |s| if let Some(x) = s.incoming.iter_mut().find(|x| x.instance.as_deref() == Some(id.as_str())) { x.dismissed = Some(x.offer.version); });
    changed(&app);
}
