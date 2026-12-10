//! Commands for dependency awareness (what needs what, unused libraries) and
//! modpack updates.

use crate::{content_api, e, AppState, ManualDownload, Res};
use launcher_core::content::{self, modpack, Source};
use launcher_core::instance::Instance;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::Arc;
use tauri::State;

#[derive(Serialize)]
pub struct DepInfo {
    /// Content path -> titles of enabled items that require it.
    required_by: HashMap<String, Vec<String>>,
    /// Dependencies nothing enabled needs any more.
    orphans: Vec<content::Installed>,
}

/// What requires what in an instance, and which libraries are unused.
#[tauri::command]
pub fn content_deps(s: State<'_, Arc<AppState>>, id: String) -> Res<DepInfo> {
    let inst = Instance::load(&s.paths, &id).map_err(e)?;
    let m = content::Manifest::load(&s.paths, &inst);
    let required_by = m.items.iter()
        .map(|i| (i.path.clone(), m.dependents(&i.path).into_iter().map(|d| d.title.clone()).collect::<Vec<_>>()))
        .filter(|(_, v)| !v.is_empty())
        .collect();
    let orphans = m.orphans().into_iter().cloned().collect();
    Ok(DepInfo { required_by, orphans })
}

/// Unused dependencies left behind by removing or disabling something that
/// required `requires` (project ids on `source`).
#[tauri::command]
pub fn content_orphans(s: State<'_, Arc<AppState>>, id: String, source: Source, requires: Vec<String>) -> Res<Vec<content::Installed>> {
    let inst = Instance::load(&s.paths, &id).map_err(e)?;
    let m = content::Manifest::load(&s.paths, &inst);
    Ok(m.orphans_of(source, &requires).into_iter().cloned().collect())
}

/// Delete several content files at once (e.g. unused libraries).
#[tauri::command]
pub fn remove_content_files(s: State<'_, Arc<AppState>>, id: String, paths: Vec<String>) -> Res<()> {
    let inst = Instance::load(&s.paths, &id).map_err(e)?;
    for p in paths { content::Manifest::remove_path(&s.paths, &inst, &p).map_err(e)?; }
    Ok(())
}

/// The pack a modpack instance came from and whether there's a newer version;
/// null for instances not from a pack.
#[tauri::command]
pub async fn pack_status(s: State<'_, Arc<AppState>>, id: String) -> Res<Option<modpack::PackStatus>> {
    let inst = Instance::load(&s.paths, &id).map_err(e)?;
    modpack::pack_status(&content_api(&s), &s.paths, &inst).await.map_err(e)
}

#[derive(Serialize)]
pub struct PackUpdateResult {
    instance: Instance,
    from: String,
    to: String,
    changed: usize,
    removed: Vec<String>,
    kept_changes: Vec<String>,
    locked: Vec<String>,
    notes: Vec<String>,
    manual: Vec<ManualDownload>,
}

/// Move a modpack instance to `version` of its pack (the newest fitting one when null).
#[tauri::command]
pub async fn update_pack(s: State<'_, Arc<AppState>>, id: String, version: Option<String>) -> Res<PackUpdateResult> {
    if s.running.lock().unwrap().contains_key(&id) { return Err("Close the game before updating its modpack.".into()); }
    let inst = Instance::load(&s.paths, &id).map_err(e)?;
    let r = modpack::update_pack(&content_api(&s), &s.paths, &inst, version.as_deref()).await.map_err(e)?;
    Ok(PackUpdateResult {
        instance: r.instance, from: r.from, to: r.to, changed: r.changed, removed: r.removed, kept_changes: r.kept_changes,
        locked: r.locked, notes: r.notes, manual: r.manual.into_iter().map(|(name, url)| ManualDownload { name, url }).collect(),
    })
}
