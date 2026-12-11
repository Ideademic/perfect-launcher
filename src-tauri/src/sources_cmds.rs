//! Settings → Sources: the list of content sources (Modrinth, CurseForge and
//! custom git repositories), their order, colors and API keys (in the
//! keychain, never in settings.json), and pending downloads from imports.

use crate::{content_api, e, store, AppState, Res};
use launcher_core::content::custom::{self, host::HostKind, SourceConfig, SourceStatus};
use launcher_core::content::modpack::{self, Pending, PendingList};
use launcher_core::content::{Manifest, Platform, Source};
use launcher_core::instance::Instance;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::Arc;
use tauri::State;

impl AppState {
    /// API keys of `list` by source id, from the keychain (read once per run).
    pub(crate) fn source_keys(&self, list: &[SourceConfig]) -> HashMap<String, String> {
        let mut cache = self.keys.lock().unwrap();
        let mut out = HashMap::new();
        for s in list {
            let k = cache.entry(s.id.clone()).or_insert_with(|| store::load_source_key(&s.id)).clone();
            if let Some(k) = k { out.insert(s.id.clone(), k); }
        }
        // A CurseForge key still in settings.json (the keychain refused it).
        if !out.contains_key("curseforge") && let Some(k) = self.settings.lock().unwrap().curseforge_key.clone().filter(|k| !k.trim().is_empty()) {
            out.insert("curseforge".into(), k);
        }
        out
    }

    fn save_sources(&self, list: Vec<SourceConfig>) -> Res<()> {
        let mut s = self.settings.lock().unwrap();
        s.sources = custom::normalize(list);
        s.save(&self.paths)
    }
}

/// Custom sources' names and colors follow their source.json (as last read),
/// unless the person renamed or recolored them here.
pub(crate) fn follow_snapshots(s: &AppState) {
    let cache = s.paths.cache().join("sources");
    let mut st = s.settings.lock().unwrap();
    let mut changed = false;
    for c in st.sources.iter_mut().filter(|c| !c.builtin()) {
        if let Some(snap) = custom::load_snapshot(&cache, &c.id) && snap.refreshed.is_some() { changed |= c.follow(&snap.meta); }
    }
    if changed { let _ = st.save(&s.paths); }
}

/// A source as Settings shows it. Never includes the key itself.
#[derive(Serialize)]
pub struct SourceInfo {
    #[serde(flatten)]
    config: SourceConfig,
    /// "modrinth", "curseforge" or "custom:<id>".
    key: String,
    builtin: bool,
    has_key: bool,
    /// "GitHub", "GitLab", ... for custom sources.
    host_label: Option<String>,
    /// The repository's page.
    page: Option<String>,
    /// What's cached about a custom source (last refresh, errors, problems), or Horizon's registry.
    status: Option<SourceStatus>,
    /// Which games its content is for: ["java"], ["horizon"] or both (a custom source with both kinds of projects).
    platforms: Vec<Platform>,
}

/// Horizon's registry as Settings shows it: when it was read, how many projects, why it failed.
fn horizon_status(s: &AppState) -> Option<SourceStatus> {
    let f = launcher_core::horizon::cache_dir(&s.paths).join("index.json");
    let c: launcher_core::horizon::registry::Cached = serde_json::from_slice(&std::fs::read(f).ok()?).ok()?;
    Some(SourceStatus {
        description: if c.origin == "signed" { "Checked against Horizon's signed registry list.".into() } else { "Read from GitHub Pages (Horizon's signed list couldn't be reached).".into() },
        refreshed: c.checked, checked: c.checked, error: c.error, projects: c.index.projects.len(), problems: vec![],
    })
}

fn info(s: &AppState, c: &SourceConfig, keys: &HashMap<String, String>) -> SourceInfo {
    let loc = (!c.builtin()).then(|| c.location().ok()).flatten();
    let snap = (!c.builtin()).then(|| custom::load_snapshot(&s.paths.cache().join("sources"), &c.id)).flatten();
    let status = if c.id == "horizon" { horizon_status(s) } else { snap.as_ref().map(SourceStatus::of) };
    let platforms = match c.id.as_str() {
        "modrinth" | "curseforge" => vec![Platform::Java],
        "horizon" => vec![Platform::Horizon],
        _ => {
            let has = |p: Platform| snap.as_ref().is_some_and(|sn| sn.projects.values().any(|e| custom::format::platform_of(e.project.platform.as_deref()) == p));
            let mut v: Vec<Platform> = [Platform::Java, Platform::Horizon].into_iter().filter(|p| has(*p)).collect();
            if v.is_empty() { v.push(Platform::Java); }
            v
        }
    };
    SourceInfo {
        config: c.clone(), key: c.source().key(), builtin: c.builtin(), has_key: keys.contains_key(&c.id),
        host_label: loc.as_ref().map(|l| l.kind.label().to_string()), page: loc.map(|l| l.page()), status, platforms,
    }
}

fn list(s: &AppState) -> Vec<SourceInfo> {
    follow_snapshots(s);
    let sources = s.settings.lock().unwrap().sources.clone();
    let keys = s.source_keys(&sources);
    sources.iter().map(|c| info(s, c, &keys)).collect()
}

#[tauri::command]
pub fn list_sources(s: State<'_, Arc<AppState>>) -> Vec<SourceInfo> { list(&s) }

/// Read a repository and add it as a source (last in the list). `name` and
/// `color` default to what its source.json suggests.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn add_source(s: State<'_, Arc<AppState>>, url: String, git_ref: Option<String>, host: Option<HostKind>,
                        name: Option<String>, color: Option<String>, api_key: Option<String>) -> Res<SourceInfo> {
    let git_ref = git_ref.map(|r| r.trim().to_string()).filter(|r| !r.is_empty());
    let current = s.settings.lock().unwrap().sources.clone();
    let want = custom::host::normalize_url(&url);
    if let Some(dup) = current.iter().find(|c| c.url.as_deref().map(custom::host::normalize_url).as_deref() == Some(want.as_str()) && c.git_ref == git_ref) {
        return Err(format!("{} is already in your sources.", dup.name));
    }
    let key = api_key.map(|k| k.trim().to_string()).filter(|k| !k.is_empty());
    let (loc, mut snap) = custom::probe(&s.http, &url, git_ref.as_deref(), host, key.as_deref()).await.map_err(e)?;
    let name = name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).unwrap_or_else(|| snap.meta.name.trim().to_string());
    // A name or color picked here (not source.json's) stays; otherwise they follow source.json.
    let renamed = name != snap.meta.name.trim();
    let recolored = color.is_some() && color != snap.meta.color;
    let id = custom::new_id(&name, &current);
    let config = SourceConfig {
        id: id.clone(), color: custom::pick_color(color.as_deref().or(snap.meta.color.as_deref()), &current), name, enabled: true,
        url: Some(url.trim().to_string()), git_ref: loc.git_ref.clone(), host: Some(loc.kind), renamed, recolored,
    };
    if key.is_some() { store::save_source_key(&id, key.as_deref())?; }
    s.keys.lock().unwrap().insert(id.clone(), key);
    snap.error = None;
    custom::save_snapshot(&s.paths.cache().join("sources"), &id, &snap).map_err(e)?;
    let mut list = current;
    list.push(config.clone());
    s.save_sources(list)?;
    let keys = s.source_keys(std::slice::from_ref(&config));
    Ok(info(&s, &config, &keys))
}

/// Rename, recolor, or turn a source on or off.
#[tauri::command]
pub fn update_source(s: State<'_, Arc<AppState>>, id: String, name: Option<String>, color: Option<String>, enabled: Option<bool>) -> Res<Vec<SourceInfo>> {
    let mut sources = s.settings.lock().unwrap().sources.clone();
    let c = sources.iter_mut().find(|c| c.id == id).ok_or("That source isn't in the list any more.")?;
    // Picking the name or color source.json suggests goes back to following it.
    let meta = (!c.builtin()).then(|| custom::load_snapshot(&s.paths.cache().join("sources"), &c.id)).flatten().map(|snap| snap.meta);
    if let Some(n) = name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()) && !c.builtin() {
        c.renamed = meta.as_ref().is_none_or(|m| m.name.trim() != n);
        c.name = n;
    }
    if let Some(col) = color.filter(|c| custom::PALETTE.contains(&c.as_str())) {
        c.recolored = !c.builtin() && meta.as_ref().is_none_or(|m| m.color.as_deref() != Some(col.as_str()));
        c.color = col;
    }
    if let Some(on) = enabled { c.enabled = on; }
    s.save_sources(sources)?;
    Ok(list(&s))
}

/// Put the sources in this order (the priority order).
#[tauri::command]
pub fn reorder_sources(s: State<'_, Arc<AppState>>, ids: Vec<String>) -> Res<Vec<SourceInfo>> {
    let mut sources = s.settings.lock().unwrap().sources.clone();
    sources.sort_by_key(|c| ids.iter().position(|i| *i == c.id).unwrap_or(usize::MAX));
    s.save_sources(sources)?;
    Ok(list(&s))
}

/// Set (or with null, remove) a source's API key. Kept in the keychain.
#[tauri::command]
pub fn set_source_key(s: State<'_, Arc<AppState>>, id: String, api_key: Option<String>) -> Res<Vec<SourceInfo>> {
    if !s.settings.lock().unwrap().sources.iter().any(|c| c.id == id) { return Err("That source isn't in the list any more.".into()); }
    let key = api_key.map(|k| k.trim().to_string()).filter(|k| !k.is_empty());
    store::save_source_key(&id, key.as_deref())?;
    s.keys.lock().unwrap().insert(id.clone(), key);
    if id == "curseforge" {
        let mut st = s.settings.lock().unwrap();
        if st.curseforge_key.take().is_some() { let _ = st.save(&s.paths); }
    }
    Ok(list(&s))
}

/// Read a custom source again now.
#[tauri::command]
pub async fn refresh_source(s: State<'_, Arc<AppState>>, id: String) -> Res<SourceInfo> {
    let r = if id == "horizon" { content_api(&s).refresh_horizon().await.map(|_| ()) } else { content_api(&s).refresh_source(&id).await.map(|_| ()) };
    follow_snapshots(&s);
    let sources = s.settings.lock().unwrap().sources.clone();
    let c = sources.iter().find(|c| c.id == id).ok_or("That source isn't in the list any more.")?;
    r.map_err(e)?;
    Ok(info(&s, c, &s.source_keys(std::slice::from_ref(c))))
}

/// Remove a custom source. What was installed from it stays, as the person's
/// own files; its key and cached files are deleted.
#[tauri::command]
pub fn remove_source(s: State<'_, Arc<AppState>>, id: String) -> Res<Vec<SourceInfo>> {
    let mut sources = s.settings.lock().unwrap().sources.clone();
    let c = sources.iter().find(|c| c.id == id).ok_or("That source isn't in the list any more.")?;
    if c.builtin() { return Err(format!("{} is built in: it can be turned off, not removed.", c.name)); }
    let source = c.source();
    for inst in Instance::list(&s.paths) {
        Manifest::forget_source(&s.paths, &inst, &source).map_err(e)?;
    }
    let _ = store::save_source_key(&id, None);
    s.keys.lock().unwrap().remove(&id);
    let _ = std::fs::remove_file(custom::snapshot_file(&s.paths.cache().join("sources"), &id));
    sources.retain(|c| c.id != id);
    s.save_sources(sources)?;
    Ok(list(&s))
}

/// Whether `source` is a custom source in the list (for the UI's "Couldn't add source").
#[tauri::command]
pub fn has_pack_source(s: State<'_, Arc<AppState>>, source: launcher_core::content::export::PackSource) -> Option<String> {
    content_api(&s).source_for(&source).map(|x: Source| x.key())
}

/// Try pending downloads again (all, or the ones at `paths`); returns what's still pending.
#[tauri::command]
pub async fn retry_pending(s: State<'_, Arc<AppState>>, id: String, paths: Option<Vec<String>>) -> Res<Vec<Pending>> {
    s.content_unlocked(&id)?;
    let inst = Instance::load(&s.paths, &id).map_err(e)?;
    modpack::retry_pending(&content_api(&s), &s.paths, &inst, paths.as_deref()).await.map_err(e)
}

/// Give up on a pending download.
#[tauri::command]
pub fn remove_pending(s: State<'_, Arc<AppState>>, id: String, path: String) -> Res<Vec<Pending>> {
    let inst = Instance::load(&s.paths, &id).map_err(e)?;
    PendingList::remove(&s.paths, &inst, &path).map_err(e)?;
    Ok(PendingList::load(&s.paths, &inst).items)
}
