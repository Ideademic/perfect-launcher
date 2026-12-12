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
    // The modpack's own files can't be removed, so they're never offered as unused.
    let pack = modpack::pack_paths(&s.paths, &inst);
    let orphans = m.orphans().into_iter().filter(|o| !pack.contains(&o.path)).cloned().collect();
    Ok(DepInfo { required_by, orphans })
}

/// Unused dependencies left behind by removing or disabling something that
/// required `requires` (project ids on `source`).
#[tauri::command]
pub fn content_orphans(s: State<'_, Arc<AppState>>, id: String, source: Source, requires: Vec<String>) -> Res<Vec<content::Installed>> {
    let inst = Instance::load(&s.paths, &id).map_err(e)?;
    let m = content::Manifest::load(&s.paths, &inst);
    let pack = modpack::pack_paths(&s.paths, &inst);
    Ok(m.orphans_of(&source, &requires).into_iter().filter(|o| !pack.contains(&o.path)).cloned().collect())
}

/// Delete several content files at once (e.g. unused libraries).
#[tauri::command]
pub fn remove_content_files(s: State<'_, Arc<AppState>>, id: String, paths: Vec<String>) -> Res<()> {
    s.content_unlocked(&id)?;
    let inst = Instance::load(&s.paths, &id).map_err(e)?;
    modpack::check_removable(&s.paths, &inst, &paths).map_err(e)?;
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

// ---------- a modpack's own content ----------

#[derive(Serialize)]
pub struct PackContent {
    /// Current paths (".disabled" included) of what the pack put in the content folders:
    /// they update with the pack only and can be disabled but not removed.
    paths: Vec<String>,
    /// The import kept a list of the pack's files (pack.json); without it nothing is known to be the pack's.
    recorded: bool,
}

/// What a modpack instance's pack installed.
#[tauri::command]
pub async fn pack_content(s: State<'_, Arc<AppState>>, id: String) -> Res<PackContent> {
    let inst = Instance::load(&s.paths, &id).map_err(e)?;
    Ok(PackContent {
        paths: modpack::pack_content_paths(&s.paths, &inst),
        recorded: modpack::PackRecord::load(&s.paths, &inst).is_some(),
    })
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

// ---------- the pre-launch mod check ----------

#[derive(Serialize)]
pub struct ModProblems {
    #[serde(flatten)]
    report: content::modcheck::Report,
    /// "Don't ask again" was chosen for exactly these errors.
    dismissed: bool,
}

/// Check an instance's enabled mods now (the problems dialog checks again after each fix).
#[tauri::command]
pub async fn mod_problems(s: State<'_, Arc<AppState>>, id: String) -> Res<ModProblems> {
    let inst = Instance::load(&s.paths, &id).map_err(e)?;
    let paths = s.paths.clone();
    let (report, dismissed) = tokio::task::spawn_blocking(move || {
        let r = content::modcheck::check_instance(&paths, &inst);
        let d = content::modcheck::is_dismissed(&paths, &inst, &r.set_key);
        (r, d)
    }).await.map_err(e)?;
    Ok(ModProblems { report, dismissed })
}

/// "Don't ask again for these problems": launches with exactly this set of errors go ahead.
#[tauri::command]
pub fn dismiss_mod_problems(s: State<'_, Arc<AppState>>, id: String, key: String) -> Res<()> {
    let inst = Instance::load(&s.paths, &id).map_err(e)?;
    content::modcheck::dismiss(&s.paths, &inst, &key).map_err(e)
}

#[derive(Serialize)]
pub struct FoundMod {
    /// The mod id that was looked for.
    id: String,
    source: Source,
    project_id: String,
    title: String,
    icon: Option<String>,
}

/// Projects for missing mod ids: well-known libraries first, then each enabled source in
/// priority order by slug (Modrinth, CurseForge, custom sources). Ids not found are left out.
#[tauri::command]
pub async fn find_missing_mods(s: State<'_, Arc<AppState>>, id: String, ids: Vec<String>) -> Res<Vec<FoundMod>> {
    Instance::load(&s.paths, &id).map_err(e)?;
    let api = content_api(&s);
    let mut out: Vec<FoundMod> = vec![];
    let mut rest: Vec<String> = vec![];
    for i in ids {
        match content::custom::fileinfo::known_library(&i).filter(|_| api.enabled(&Source::Modrinth)) {
            Some((pid, title)) => {
                if !out.iter().any(|f| f.project_id == pid) {
                    out.push(FoundMod { id: i, source: Source::Modrinth, project_id: pid.into(), title: title.into(), icon: None });
                }
            }
            None => rest.push(i),
        }
    }
    for (i, h) in api.find_by_slugs(&rest, content::Kind::Mod).await {
        out.push(FoundMod { id: i, source: h.source, project_id: h.id, title: h.title, icon: h.icon });
    }
    Ok(out)
}
