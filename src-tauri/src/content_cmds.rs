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
    Ok(m.orphans_of(&source, &requires).into_iter().cloned().collect())
}

/// Delete several content files at once (e.g. unused libraries).
#[tauri::command]
pub fn remove_content_files(s: State<'_, Arc<AppState>>, id: String, paths: Vec<String>) -> Res<()> {
    s.content_unlocked(&id)?;
    let inst = Instance::load(&s.paths, &id).map_err(e)?;
    pack_guard(&s, &inst, &paths)?;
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
    s.not_busy(&id, "updating its modpack")?;
    let inst = Instance::load(&s.paths, &id).map_err(e)?;
    let r = modpack::update_pack(&content_api(&s), &s.paths, &inst, version.as_deref()).await.map_err(e)?;
    Ok(r.into())
}

impl From<modpack::PackUpdated> for PackUpdateResult {
    fn from(r: modpack::PackUpdated) -> Self {
        PackUpdateResult {
            instance: r.instance, from: r.from, to: r.to, changed: r.changed, removed: r.removed, kept_changes: r.kept_changes,
            locked: r.locked, notes: r.notes, manual: r.manual.into_iter().map(|(name, url)| ManualDownload { name, url }).collect(),
        }
    }
}

// ---------- editing a modpack's content ----------

#[derive(Serialize)]
pub struct PackContent {
    /// Current paths (".disabled" included) of what the pack put in the content folders.
    paths: Vec<String>,
    /// The person unlocked them for editing.
    unlocked: bool,
    /// The import kept a list of the pack's files (pack.json); without it nothing is known to be the pack's.
    recorded: bool,
}

/// What a modpack instance's pack installed, and whether it may be edited.
#[tauri::command]
pub async fn pack_content(s: State<'_, Arc<AppState>>, id: String) -> Res<PackContent> {
    let inst = Instance::load(&s.paths, &id).map_err(e)?;
    Ok(PackContent {
        paths: modpack::pack_content_paths(&s.paths, &inst),
        unlocked: modpack::pack_content_unlocked(&s.paths, &inst),
        recorded: modpack::PackRecord::load(&s.paths, &inst).is_some(),
    })
}

/// Unlock a modpack's content for editing, or lock it again.
#[tauri::command]
pub async fn set_pack_content_unlocked(s: State<'_, Arc<AppState>>, id: String, unlocked: bool) -> Res<()> {
    let inst = Instance::load(&s.paths, &id).map_err(e)?;
    modpack::set_pack_content_unlocked(&s.paths, &inst, unlocked).map_err(e)
}

const PACK_LOCKED: &str = "That's part of the modpack, which is locked. Unlock the modpack's content first (Content → Modpack content → Unlock).";

/// Refuse changing `paths` while they're the instance's locked pack content.
pub(crate) fn pack_guard(s: &AppState, inst: &Instance, paths: &[String]) -> Res<()> {
    let locked = modpack::locked_pack_paths(&s.paths, inst);
    if paths.iter().any(|p| locked.contains(p)) { Err(PACK_LOCKED.into()) } else { Ok(()) }
}

/// Refuse replacing or removing a project that's the instance's locked pack content.
pub(crate) fn pack_guard_project(s: &AppState, inst: &Instance, source: &Source, project: &str, kind: Option<content::Kind>) -> Res<()> {
    let locked = modpack::locked_pack_paths(&s.paths, inst);
    if locked.is_empty() { return Ok(()); }
    let m = content::Manifest::load(&s.paths, inst);
    let hit = m.items.iter().any(|i| &i.source == source && i.project_id == project && kind.is_none_or(|k| i.kind == k) && locked.contains(&i.path));
    if hit { Err(PACK_LOCKED.into()) } else { Ok(()) }
}

// ---------- local files: identify, drop ----------

/// Identify untracked files on Modrinth and CurseForge so they get updates and icons.
#[tauri::command]
pub async fn identify_content(s: State<'_, Arc<AppState>>, id: String, force: Option<bool>) -> Res<content::identify::Identified> {
    let inst = Instance::load(&s.paths, &id).map_err(e)?;
    content_api(&s).identify_local(&s.paths, &inst, force.unwrap_or(false)).await.map_err(e)
}

/// What each dropped file or folder is (by looking inside).
#[tauri::command]
pub async fn classify_dropped(paths: Vec<String>) -> Res<Vec<content::dropped::Dropped>> {
    tokio::task::spawn_blocking(move || paths.iter().map(|p| content::dropped::classify(std::path::Path::new(p))).collect())
        .await.map_err(e)
}

#[derive(serde::Deserialize)]
pub struct AddFile { path: String, kind: content::Kind }

#[derive(Serialize)]
pub struct AddResult {
    /// Content paths added (e.g. "mods/x.jar").
    added: Vec<String>,
    /// One sentence per file that wasn't added.
    problems: Vec<String>,
}

/// Copy dropped files into an instance's content folders.
#[tauri::command]
pub async fn add_content_files(s: State<'_, Arc<AppState>>, id: String, files: Vec<AddFile>) -> Res<AddResult> {
    s.content_unlocked(&id)?;
    let inst = Instance::load(&s.paths, &id).map_err(e)?;
    let paths = s.paths.clone();
    tokio::task::spawn_blocking(move || {
        let mut r = AddResult { added: vec![], problems: vec![] };
        for f in files {
            match content::dropped::add_file(&paths, &inst, std::path::Path::new(&f.path), f.kind) {
                Ok(rel) => r.added.push(rel),
                Err(err) => r.problems.push(err.to_string()),
            }
        }
        r
    }).await.map_err(e)
}

// ---------- update counts for the Library ----------

#[derive(Serialize, serde::Deserialize, Default)]
struct UpdateCounts {
    /// Unix seconds of the last full check.
    checked: i64,
    counts: HashMap<String, usize>,
}

fn counts_file(s: &AppState) -> std::path::PathBuf { s.paths.cache().join("update-counts.json") }
fn load_counts(s: &AppState) -> UpdateCounts {
    std::fs::read(counts_file(s)).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default()
}
fn save_counts(s: &AppState, c: &UpdateCounts) {
    let f = counts_file(s);
    if let Some(d) = f.parent() { let _ = std::fs::create_dir_all(d); }
    let _ = std::fs::write(f, serde_json::to_vec(c).unwrap());
}

/// Remember an instance's update count (after its content tab checked).
pub fn note_update_count(s: &AppState, id: &str, n: usize) {
    let mut c = load_counts(s);
    c.counts.insert(id.to_string(), n);
    save_counts(s, &c);
}

/// Updates available per instance. Checks every instance at most once a day
/// (one instance at a time, so the sites aren't flooded); otherwise the saved counts.
#[tauri::command]
pub async fn update_counts(s: State<'_, Arc<AppState>>, force: Option<bool>) -> Res<HashMap<String, usize>> {
    let mut c = load_counts(&s);
    let now = chrono::Utc::now().timestamp();
    if force.unwrap_or(false) || now - c.checked > 24 * 3600 {
        let api = content_api(&s);
        let mut counts = HashMap::new();
        for inst in Instance::list(&s.paths) {
            if content::Manifest::load(&s.paths, &inst).items.iter().all(|i| i.project_id.is_empty()) { continue; }
            let r = api.check_updates(&s.paths, &inst).await;
            counts.insert(inst.id.clone(), r.updates.len());
        }
        c = UpdateCounts { checked: now, counts };
        save_counts(&s, &c);
    }
    Ok(c.counts)
}
