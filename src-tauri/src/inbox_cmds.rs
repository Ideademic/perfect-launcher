//! The in-app inbox (the bell in the rail). Never anything system-level: no OS
//! notifications, ever.
//!
//! Most inbox items are derived by the UI from live state (packs friends
//! offered, friend requests, an app update). What's kept here, in
//! `<data>/inbox.json`, is what live state can't tell later: events the UI
//! recorded (a long download finished, a background task failed), which items
//! were read or dismissed, and since when the inbox exists (derived items
//! older than that count as read, so a first start isn't a wall of unread).
//! Events store a `kind` and `params`, never sentences: the UI translates them
//! when it shows them.

use crate::{AppState, Res};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, State};

/// Events kept at most (the newest).
pub const MAX_EVENTS: usize = 100;
/// Events older than this go.
pub const MAX_AGE_MS: i64 = 30 * 86_400_000;
/// Read/dismissed keys kept at most (pruning keeps them small anyway).
const MAX_KEYS: usize = 1000;
/// The categories an item can be in (each can be muted in Settings).
pub const CATEGORIES: [&str; 5] = ["friends", "packs", "downloads", "updates", "problems"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct InboxEvent {
    pub id: String,
    /// What happened ("pack-installed", "native-failed", …); the UI has a sentence for each.
    pub kind: String,
    pub category: String,
    /// The sentence's placeholders (instance names, versions, an error).
    #[serde(default)]
    pub params: serde_json::Map<String, serde_json::Value>,
    /// Unix milliseconds.
    pub at: i64,
}

impl InboxEvent {
    pub fn key(&self) -> String { format!("event:{}", self.id) }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct InboxFile {
    /// When the inbox started (Unix ms): derived items from before count as read.
    pub since: i64,
    /// Newest last.
    pub events: Vec<InboxEvent>,
    /// Item keys seen ("offer:<share>:<from>:<version>", "event:<id>", …).
    pub read: Vec<String>,
    /// Item keys removed from the inbox.
    pub dismissed: Vec<String>,
}

static NEXT: AtomicU64 = AtomicU64::new(0);

impl InboxFile {
    /// Read `path`; a missing or unreadable file starts a fresh inbox at `now`.
    pub fn load(path: &Path, now: i64) -> Self {
        let mut f: InboxFile = std::fs::read(path).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default();
        if f.since <= 0 { f.since = now; }
        f.tidy(now);
        f
    }

    /// Write atomically (a temporary file, then renamed over).
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(d) = path.parent() { std::fs::create_dir_all(d)?; }
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec(self).map_err(std::io::Error::other)?)?;
        std::fs::rename(&tmp, path)
    }

    /// Forget events past their age or the cap, and read/dismissed marks of events that are gone.
    pub fn tidy(&mut self, now: i64) {
        self.events.retain(|e| now - e.at <= MAX_AGE_MS);
        self.events.sort_by_key(|e| e.at);
        if self.events.len() > MAX_EVENTS { let n = self.events.len() - MAX_EVENTS; self.events.drain(..n); }
        let ids: std::collections::HashSet<String> = self.events.iter().map(InboxEvent::key).collect();
        let keep = |k: &String| !k.starts_with("event:") || ids.contains(k);
        self.read.retain(keep);
        self.dismissed.retain(keep);
        for list in [&mut self.read, &mut self.dismissed] {
            if list.len() > MAX_KEYS { let n = list.len() - MAX_KEYS; list.drain(..n); }
        }
    }

    /// Record an event.
    pub fn add(&mut self, kind: &str, category: &str, params: serde_json::Map<String, serde_json::Value>, now: i64) -> InboxEvent {
        let e = InboxEvent { id: format!("{now:x}-{:x}", NEXT.fetch_add(1, Ordering::Relaxed)), kind: kind.into(), category: category.into(), params, at: now };
        self.events.push(e.clone());
        self.tidy(now);
        e
    }

    pub fn mark(&mut self, keys: &[String]) {
        for k in keys { if !self.read.contains(k) { self.read.push(k.clone()); } }
    }

    /// Remove items: stored events go, derived ones are remembered as dismissed (until a newer key).
    pub fn dismiss(&mut self, keys: &[String]) {
        for k in keys {
            if let Some(id) = k.strip_prefix("event:") { self.events.retain(|e| e.id != id); }
            else if !self.dismissed.contains(k) { self.dismissed.push(k.clone()); }
        }
        let ids: std::collections::HashSet<String> = self.events.iter().map(InboxEvent::key).collect();
        self.read.retain(|k| !k.starts_with("event:") || ids.contains(k));
    }

    /// Keep marks only for items that still exist (`live`: every derived item's key now, muted or not).
    pub fn prune(&mut self, live: &[String]) {
        let ids: std::collections::HashSet<String> = self.events.iter().map(InboxEvent::key).collect();
        let keep = |k: &String| ids.contains(k) || live.contains(k);
        self.read.retain(keep);
        self.dismissed.retain(keep);
    }
}

/// The inbox (managed beside `AppState`), loaded on first use.
#[derive(Default)]
pub struct Inbox(Mutex<Option<InboxFile>>);

fn now_ms() -> i64 { chrono::Utc::now().timestamp_millis() }
fn file(s: &AppState) -> PathBuf { s.paths.root.join("inbox.json") }

impl Inbox {
    /// Run `f` on the inbox; with `save`, write it afterwards and tell the UI.
    fn with<T>(&self, app: &AppHandle, s: &AppState, save: bool, f: impl FnOnce(&mut InboxFile) -> T) -> Res<T> {
        let mut g = self.0.lock().unwrap();
        let path = file(s);
        let inbox = g.get_or_insert_with(|| { let i = InboxFile::load(&path, now_ms()); let _ = i.save(&path); i });
        let r = f(inbox);
        if save {
            inbox.save(&path).map_err(|e| format!("The inbox couldn't be saved: {e}"))?;
            let _ = app.emit("inbox-changed", ());
        }
        Ok(r)
    }
}

#[tauri::command]
pub fn inbox_get(app: AppHandle, ib: State<'_, Inbox>, s: State<'_, Arc<AppState>>) -> Res<InboxFile> {
    ib.with(&app, &s, false, |i| { i.tidy(now_ms()); i.clone() })
}

/// Record an event (the UI decides when: a long task, one the person left, a background failure).
#[tauri::command]
pub fn inbox_add(app: AppHandle, ib: State<'_, Inbox>, s: State<'_, Arc<AppState>>, kind: String, category: String,
                 params: Option<serde_json::Map<String, serde_json::Value>>) -> Res<InboxEvent> {
    if !CATEGORIES.contains(&category.as_str()) { return Err(format!("“{category}” isn't an inbox category.")); }
    if kind.is_empty() || kind.len() > 64 { return Err("That inbox event has no proper kind.".into()); }
    // Keep the file small: long values (an error's text) are cut.
    let params: serde_json::Map<String, serde_json::Value> = params.unwrap_or_default().into_iter().take(12).map(|(k, v)| {
        let v = match v { serde_json::Value::String(t) if t.chars().count() > 600 => serde_json::Value::String(t.chars().take(600).collect::<String>() + "…"), v => v };
        (k, v)
    }).collect();
    ib.with(&app, &s, true, |i| i.add(&kind, &category, params, now_ms()))
}

#[tauri::command]
pub fn inbox_mark(app: AppHandle, ib: State<'_, Inbox>, s: State<'_, Arc<AppState>>, keys: Vec<String>) -> Res<()> {
    ib.with(&app, &s, true, |i| i.mark(&keys))
}

#[tauri::command]
pub fn inbox_dismiss(app: AppHandle, ib: State<'_, Inbox>, s: State<'_, Arc<AppState>>, keys: Vec<String>) -> Res<()> {
    ib.with(&app, &s, true, |i| i.dismiss(&keys))
}

/// Remove everything: every event, and the derived items now showing (`keys`).
#[tauri::command]
pub fn inbox_clear(app: AppHandle, ib: State<'_, Inbox>, s: State<'_, Arc<AppState>>, keys: Vec<String>) -> Res<()> {
    ib.with(&app, &s, true, |i| {
        let mut all: Vec<String> = i.events.iter().map(InboxEvent::key).collect();
        all.extend(keys);
        i.dismiss(&all);
    })
}

/// Forget read/dismissed marks of derived items that no longer exist.
#[tauri::command]
pub fn inbox_prune(app: AppHandle, ib: State<'_, Inbox>, s: State<'_, Arc<AppState>>, live_keys: Vec<String>) -> Res<()> {
    let changed = ib.with(&app, &s, false, |i| {
        let before = (i.read.len(), i.dismissed.len());
        i.prune(&live_keys);
        before != (i.read.len(), i.dismissed.len())
    })?;
    if changed { ib.with(&app, &s, true, |_| ())?; }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    const DAY: i64 = 86_400_000;

    fn params(name: &str) -> serde_json::Map<String, serde_json::Value> {
        serde_json::Map::from_iter([("name".to_string(), serde_json::Value::String(name.into()))])
    }

    #[test]
    fn a_missing_or_broken_file_starts_now() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("inbox.json");
        let f = InboxFile::load(&p, 1000);
        assert_eq!((f.since, f.events.len()), (1000, 0));
        std::fs::write(&p, b"{not json").unwrap();
        assert_eq!(InboxFile::load(&p, 2000).since, 2000);
        // An old file without "since" (or an empty object) gets one too.
        std::fs::write(&p, b"{}").unwrap();
        assert_eq!(InboxFile::load(&p, 3000).since, 3000);
    }

    #[test]
    fn saves_and_loads() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("sub/inbox.json");
        let mut f = InboxFile::load(&p, 10);
        let e = f.add("pack-installed", "downloads", params("Skyblock"), 20);
        f.mark(&[e.key()]);
        f.save(&p).unwrap();
        let back = InboxFile::load(&p, 30);
        assert_eq!(back, f);
        assert_eq!(back.events[0].params["name"], "Skyblock");
    }

    #[test]
    fn events_are_capped_and_age_out() {
        let mut f = InboxFile { since: 1, ..Default::default() };
        for n in 0..(MAX_EVENTS as i64 + 5) { f.add("x", "problems", Default::default(), 40 * DAY + n); }
        assert_eq!(f.events.len(), MAX_EVENTS);
        assert_eq!(f.events[0].at, 40 * DAY + 5);
        let old = f.events[0].key();
        f.mark(std::slice::from_ref(&old));
        // A month later the old ones are gone, and so are their read marks.
        f.tidy(40 * DAY + 5 + MAX_AGE_MS + 1);
        assert!(!f.events.iter().any(|e| e.key() == old));
        assert!(!f.read.contains(&old));
    }

    #[test]
    fn dismissing_and_pruning() {
        let mut f = InboxFile { since: 1, ..Default::default() };
        let e = f.add("x", "downloads", Default::default(), 5);
        f.mark(&[e.key(), "offer:s:a:1".into(), "request:k".into()]);
        f.dismiss(&[e.key(), "offer:s:a:1".into()]);
        assert!(f.events.is_empty());
        assert!(!f.read.contains(&e.key()));
        assert_eq!(f.dismissed, vec!["offer:s:a:1"]);
        // The offer was accepted (no longer live): its marks go; the request is still there.
        f.prune(&["request:k".into()]);
        assert!(f.dismissed.is_empty());
        assert_eq!(f.read, vec!["request:k"]);
    }
}
