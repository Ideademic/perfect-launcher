mod retarget;
mod horizon_cmds;
mod skins;
mod shortcuts;
mod crash_cmds;
mod content_cmds;
mod inbox_cmds;
mod browse_cmds;
mod sources_cmds;
mod sharing_cmds;
mod source_tool;
mod store;
mod window;
mod worlds;

use launcher_core::auth::{Authenticator, DeviceCode};
use launcher_core::http::Http;
use launcher_core::instance::{Instance, Loader, LoaderKind};
use launcher_core::paths::Paths;
use launcher_core::{install, java, launch, loaders};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use store::{AccountList, Settings};
use tauri::{Emitter, State};
use tokio::io::AsyncBufReadExt;

pub struct AppState {
    paths: Paths,
    http: Http,
    settings: Mutex<Settings>,
    /// Instance id -> process id of a running game.
    running: Mutex<HashMap<String, u32>>,
    /// Instances between Play and the game's process starting (downloads, Java, loader).
    starting: Mutex<HashSet<String>>,
    /// Stop requests, output tails and last crashes for the crash helper.
    crash: crash_cmds::CrashState,
    /// Sources' API keys read from the keychain this run, by source id (None: no key).
    keys: Mutex<HashMap<String, Option<String>>>,
    /// Project versions fetched this run (Browse's paged Versions list, installs, compatible instances).
    versions: Arc<launcher_core::content::pager::VersionCache>,
}

type Res<T> = Result<T, String>;
fn e<E: std::fmt::Display>(err: E) -> String { err.to_string() }

impl AppState {
    /// The game of instance `id` is running or starting.
    fn busy(&self, id: &str) -> bool {
        self.running.lock().unwrap().contains_key(id) || self.starting.lock().unwrap().contains(id)
    }
    /// Refuse `what` while the instance's game runs or starts (open files, or a launch reading them).
    fn not_busy(&self, id: &str, what: &str) -> Res<()> {
        if self.busy(id) { Err(format!("Quit Minecraft first: {what} isn't possible while this instance is running or starting.")) } else { Ok(()) }
    }
    /// Content files can't change while the game has them open (Windows can't even delete them).
    fn content_unlocked(&self, id: &str) -> Res<()> {
        if self.busy(id) { Err("Quit Minecraft first: mods and packs can't change while this instance is running or starting.".into()) } else { Ok(()) }
    }
}

/// Marks an instance as starting until dropped (any early return clears it).
struct Starting { state: Arc<AppState>, id: String }
impl Drop for Starting {
    fn drop(&mut self) { self.state.starting.lock().unwrap().remove(&self.id); }
}

// ---------- settings ----------

#[tauri::command]
fn get_settings(s: State<'_, Arc<AppState>>) -> Settings { s.settings.lock().unwrap().clone() }

#[tauri::command]
fn set_settings(app: tauri::AppHandle, s: State<'_, Arc<AppState>>, mut settings: Settings) -> Res<()> {
    // Sources and keys change only through their own commands (a stale copy from the UI mustn't undo them).
    let relays_changed = {
        let cur = s.settings.lock().unwrap();
        settings.sources = cur.sources.clone();
        settings.curseforge_key = cur.curseforge_key.clone();
        cur.share_relays != settings.share_relays
    };
    settings.save(&s.paths)?;
    // An open Perfect Source Tool window follows the accent, theme, motion, contrast and language.
    let _ = app.emit_to("source-tool", "settings-changed", &settings);
    *s.settings.lock().unwrap() = settings;
    // Sharing reconnects to the new relays.
    if relays_changed { tauri::async_runtime::spawn(async move { sharing_cmds::restart(&app).await }); }
    Ok(())
}

/// The OS's preferred languages, most preferred first ("es-MX", "en-US"). The UI matches them
/// to a translation; the webview's own list doesn't always follow the OS (WKWebView).
#[tauri::command]
fn system_locales() -> Vec<String> { sys_locale::get_locales().collect() }

#[tauri::command]
fn data_dir(s: State<'_, Arc<AppState>>) -> String { s.paths.root.display().to_string() }

/// Installed memory in MB (0 when unknown), for the memory sliders.
#[tauri::command]
fn system_memory() -> u64 { launcher_core::platform::total_memory_mb().unwrap_or(0) }

// ---------- versions ----------

#[derive(Serialize)]
struct VersionItem { id: String, kind: String, release_time: String }

/// How Perfect Launcher gets updated: "auto" (it updates itself: macOS, Windows, the Linux
/// AppImage), "flatpak" (flatpak update), or "package" (a .deb from the package manager).
#[tauri::command]
fn self_update_mode() -> &'static str {
    if !cfg!(target_os = "linux") { return "auto"; }
    if std::env::var_os("FLATPAK_ID").is_some() || std::path::Path::new("/.flatpak-info").exists() { "flatpak" }
    else if std::env::var_os("APPIMAGE").is_some() { "auto" }
    else { "package" }
}

#[tauri::command]
async fn list_versions(s: State<'_, Arc<AppState>>) -> Res<Vec<VersionItem>> {
    let m = install::version_manifest(&s.http, &s.paths).await.map_err(e)?;
    Ok(m.versions.into_iter().map(|v| VersionItem { id: v.id, kind: v.kind, release_time: v.release_time }).collect())
}

#[tauri::command]
async fn loader_versions(s: State<'_, Arc<AppState>>, kind: LoaderKind, minecraft: String) -> Res<Vec<loaders::LoaderVersionItem>> {
    loaders::list(&s.http, kind, &minecraft).await.map_err(e)
}

// ---------- instances ----------

#[tauri::command]
fn list_instances(s: State<'_, Arc<AppState>>) -> Vec<Instance> { Instance::list(&s.paths) }

#[tauri::command]
fn create_instance(s: State<'_, Arc<AppState>>, name: String, minecraft: String, loader: Loader, icon: Option<String>) -> Res<Instance> {
    let mut inst = Instance::new(&s.paths, &name, &minecraft, loader);
    // Only a symbol icon makes sense before the instance exists (pictures live in its folder).
    inst.icon = icon.filter(|i| i.starts_with("symbol:"));
    inst.save(&s.paths).map_err(e)?;
    Ok(inst)
}

#[tauri::command]
fn update_instance(s: State<'_, Arc<AppState>>, mut instance: Instance) -> Res<()> {
    // Fields the launcher keeps up to date itself win over a possibly stale copy from the UI.
    let current = Instance::load(&s.paths, &instance.id).map_err(e)?;
    instance.created = current.created;
    instance.last_played = current.last_played;
    instance.playtime_secs = current.playtime_secs;
    instance.last_session_secs = current.last_session_secs;
    instance.source = current.source;
    instance.minecraft = current.minecraft;
    instance.loader = current.loader;
    instance.symbol_icon = current.symbol_icon;
    instance.picture_icon = current.picture_icon;
    instance.remember_icon();
    instance.save(&s.paths).map_err(e)?;
    clean_icon_images(&s.paths, &instance);
    Ok(())
}

// ---------- instance icons ----------
// `Instance::icon` is None (loader badge), "symbol:<shape>:<#rrggbb>:<name>"
// (drawn by the UI), or "image:<file>" for a picture stored in the instance folder.

use base64::Engine as _;
const B64: base64::engine::GeneralPurpose = base64::engine::general_purpose::STANDARD;

fn icon_file(inst: &Instance) -> Option<&str> {
    launcher_core::instance::icon_picture_file(inst.icon.as_deref()?)
}

/// Delete stored icon pictures the instance no longer uses (the remembered
/// last picture stays, so switching back to Picture finds it).
fn clean_icon_images(paths: &Paths, inst: &Instance) {
    let keep = icon_file(inst);
    let last = inst.picture_icon.as_deref().and_then(launcher_core::instance::icon_picture_file);
    let Ok(rd) = std::fs::read_dir(paths.instance_dir(&inst.id)) else { return };
    for f in rd.flatten() {
        let name = f.file_name().to_string_lossy().to_string();
        if name.starts_with("icon-") && name.ends_with(".png") && Some(name.as_str()) != keep && Some(name.as_str()) != last {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

/// Store a PNG (already cropped to a square by the UI) as the instance's icon.
#[tauri::command]
fn set_instance_image(s: State<'_, Arc<AppState>>, id: String, png_base64: String) -> Res<Instance> {
    let mut inst = Instance::load(&s.paths, &id).map_err(e)?;
    let bytes = B64.decode(png_base64.trim()).map_err(|_| "That picture couldn't be read.")?;
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") { return Err("That picture couldn't be read.".into()); }
    if bytes.len() > 4 << 20 { return Err("That picture is too large.".into()); }
    let name = format!("icon-{}.png", chrono::Utc::now().timestamp_millis());
    std::fs::write(s.paths.instance_dir(&inst.id).join(&name), bytes).map_err(e)?;
    inst.icon = Some(format!("image:{name}"));
    inst.remember_icon();
    inst.save(&s.paths).map_err(e)?;
    clean_icon_images(&s.paths, &inst);
    Ok(inst)
}

/// The instance's icon picture as a data URL, if it uses one. With `icon`
/// ("image:<file>"), that picture: the current one or the remembered last one.
#[tauri::command]
fn instance_image(s: State<'_, Arc<AppState>>, id: String, icon: Option<String>) -> Res<Option<String>> {
    let inst = Instance::load(&s.paths, &id).map_err(e)?;
    let file = match icon.as_deref() {
        Some(i) if inst.icon.as_deref() == Some(i) || inst.picture_icon.as_deref() == Some(i) => launcher_core::instance::icon_picture_file(i),
        Some(_) => None,
        None => icon_file(&inst),
    };
    let Some(file) = file else { return Ok(None) };
    let bytes = std::fs::read(s.paths.instance_dir(&inst.id).join(file)).map_err(e)?;
    Ok(Some(format!("data:image/png;base64,{}", B64.encode(bytes))))
}

/// World backups of an instance: how many and their total size, so deleting
/// the instance can ask about them.
#[derive(Serialize)]
struct BackupInfo { count: usize, size: u64 }

#[tauri::command]
fn instance_backups(s: State<'_, Arc<AppState>>, id: String) -> Res<BackupInfo> {
    launcher_core::instance::check_id(&id).map_err(e)?;
    let dir = s.paths.backups().join(&id);
    let mut info = BackupInfo { count: 0, size: 0 };
    for w in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        for b in std::fs::read_dir(w.path()).into_iter().flatten().flatten() {
            if b.file_name().to_string_lossy().ends_with(".zip") {
                info.count += 1;
                info.size += b.metadata().map(|m| m.len()).unwrap_or(0);
            }
        }
    }
    Ok(info)
}

/// Move an instance to the Trash. Its world backups go too when
/// `delete_backups`; otherwise they're kept, renamed to
/// `backups/<id>-deleted-<time>` so a new instance with the same id doesn't inherit them.
#[tauri::command]
fn delete_instance(s: State<'_, Arc<AppState>>, id: String, delete_backups: Option<bool>) -> Res<()> {
    launcher_core::instance::check_id(&id).map_err(e)?;
    s.not_busy(&id, "deleting it")?;
    let dir = s.paths.instance_dir(&id);
    if !dir.is_dir() { return Err("That instance doesn't exist any more.".into()); }
    shortcuts::remove_all(&s.paths, &id);
    launcher_core::recycle::remove(&dir).map_err(e)?;
    let backups = s.paths.backups().join(&id);
    if backups.exists() {
        if delete_backups.unwrap_or(false) {
            launcher_core::recycle::remove(&backups).map_err(|err| format!("The instance was deleted, but its backups weren't: {err}"))?;
        } else {
            let kept = s.paths.backups().join(format!("{id}-deleted-{}", chrono::Local::now().format("%Y%m%d-%H%M%S")));
            std::fs::rename(&backups, &kept).map_err(|err| format!("The instance was deleted, but its backups couldn't be set aside: {err}"))?;
        }
    }
    Ok(())
}

#[tauri::command]
fn instance_folder(s: State<'_, Arc<AppState>>, id: String) -> Res<String> {
    let inst = Instance::load(&s.paths, &id).map_err(e)?;
    Ok(inst.game_dir(&s.paths).display().to_string())
}

// ---------- accounts ----------

fn authenticator(s: &AppState) -> Res<Authenticator> {
    // Always Some: falls back to the built-in DEFAULT_CLIENT_ID.
    let id = s.settings.lock().unwrap().client_id().unwrap_or_else(|| store::DEFAULT_CLIENT_ID.to_string());
    Ok(Authenticator::new(s.http.clone(), id))
}

#[tauri::command]
fn list_accounts(s: State<'_, Arc<AppState>>) -> AccountList { AccountList::load(&s.paths) }

#[tauri::command]
async fn begin_sign_in(s: State<'_, Arc<AppState>>) -> Res<DeviceCode> {
    authenticator(&s)?.start_device_code().await.map_err(e)
}

#[tauri::command]
async fn finish_sign_in(s: State<'_, Arc<AppState>>, code: DeviceCode) -> Res<AccountList> {
    let account = authenticator(&s)?.finish_device_code(&code).await.map_err(e)?;
    store::save_secret(&account)?;
    let mut list = AccountList::load(&s.paths);
    list.upsert(&account);
    list.active = Some(account.profile.id.clone());
    list.save(&s.paths)?;
    Ok(list)
}

#[tauri::command]
fn set_active_account(s: State<'_, Arc<AppState>>, uuid: String) -> Res<AccountList> {
    let mut list = AccountList::load(&s.paths);
    if list.accounts.iter().any(|a| a.uuid == uuid) { list.active = Some(uuid); }
    list.save(&s.paths)?;
    Ok(list)
}

#[tauri::command]
fn remove_account(s: State<'_, Arc<AppState>>, uuid: String) -> Res<AccountList> {
    let mut list = AccountList::load(&s.paths);
    list.remove(&uuid);
    list.save(&s.paths)?;
    Ok(list)
}

// ---------- content ----------

use launcher_core::content::{self, Content, Kind, SearchQuery, SearchResults, Source};

/// The content sources as Settings → Sources has them, with their keys.
fn content_api(s: &AppState) -> Content {
    let list = s.settings.lock().unwrap().sources.clone();
    let keys = s.source_keys(&list);
    Content::configured(s.http.clone(), &list, &keys, Some(s.paths.cache().join("sources")))
        .with_versions(s.versions.clone()).with_data(s.paths.root.clone())
}

#[tauri::command]
async fn search_content(s: State<'_, Arc<AppState>>, query: SearchQuery) -> Res<SearchResults> {
    Ok(content_api(&s).search(&query).await)
}

#[derive(Serialize)]
struct ContentList { items: Vec<content::Installed>, local: Vec<content::LocalFile>, pending: Vec<content::modpack::Pending> }

#[tauri::command]
fn list_content(s: State<'_, Arc<AppState>>, id: String) -> Res<ContentList> {
    let inst = Instance::load(&s.paths, &id).map_err(e)?;
    let m = content::Manifest::load(&s.paths, &inst);
    let local = m.local_files(&s.paths, &inst);
    Ok(ContentList { items: m.items, local, pending: content::modpack::PendingList::load(&s.paths, &inst).items })
}

#[tauri::command]
async fn check_updates(s: State<'_, Arc<AppState>>, id: String) -> Res<content::UpdateCheck> {
    let inst = Instance::load(&s.paths, &id).map_err(e)?;
    let r = content_api(&s).check_updates(&s.paths, &inst).await;
    content_cmds::note_update_count(&s, &id, r.updates.len());
    Ok(r)
}

#[derive(Serialize)]
struct UpdateResult { updated: Vec<content::Update>, notices: Vec<String>, manual: Vec<ManualDownload> }

/// Update one project (`source` and `project` given) or everything not locked.
#[tauri::command]
async fn update_content(s: State<'_, Arc<AppState>>, id: String, source: Option<Source>, project: Option<String>) -> Res<UpdateResult> {
    s.content_unlocked(&id)?;
    let inst = Instance::load(&s.paths, &id).map_err(e)?;
    let only = source.as_ref().zip(project.as_deref());
    let (updated, notices, manual) = content_api(&s).update(&s.paths, &inst, only).await.map_err(e)?;
    Ok(UpdateResult { updated, notices, manual: manual.into_iter().map(|(name, url)| ManualDownload { name, url }).collect() })
}

#[tauri::command]
fn set_content_locked(s: State<'_, Arc<AppState>>, id: String, source: Source, project: String, locked: bool) -> Res<()> {
    let inst = Instance::load(&s.paths, &id).map_err(e)?;
    content::Manifest::set_locked(&s.paths, &inst, &source, &project, locked).map_err(e)
}

/// Disable (add ".disabled") or enable a content file; returns its new path.
#[tauri::command]
fn set_content_enabled(s: State<'_, Arc<AppState>>, id: String, path: String, enabled: bool) -> Res<String> {
    s.content_unlocked(&id)?;
    let inst = Instance::load(&s.paths, &id).map_err(e)?;
    content::Manifest::set_enabled(&s.paths, &inst, &path, enabled).map_err(e)
}

/// Delete a content file, installed or local.
#[tauri::command]
fn remove_content_file(s: State<'_, Arc<AppState>>, id: String, path: String) -> Res<()> {
    s.content_unlocked(&id)?;
    let inst = Instance::load(&s.paths, &id).map_err(e)?;
    launcher_core::content::modpack::check_removable(&s.paths, &inst, std::slice::from_ref(&path)).map_err(e)?;
    content::Manifest::remove_path(&s.paths, &inst, &path).map_err(e)
}

/// Icon URL (https: or data:) per content path.
#[tauri::command]
async fn content_icons(s: State<'_, Arc<AppState>>, id: String) -> Res<std::collections::HashMap<String, String>> {
    let inst = Instance::load(&s.paths, &id).map_err(e)?;
    Ok(content_api(&s).icons(&s.paths, &inst).await)
}

#[derive(Serialize)]
struct ManualDownload { name: String, url: String }

/// Install `version` of a project (the newest compatible one when left out).
/// `others` are the same project on the other platform; one already installed is replaced.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn install_content(s: State<'_, Arc<AppState>>, id: String, source: Source, project: String, title: String, kind: Kind,
                         version: Option<String>, others: Option<Vec<content::ProjectRef>>) -> Res<Vec<ManualDownload>> {
    s.content_unlocked(&id)?;
    let inst = Instance::load(&s.paths, &id).map_err(e)?;
    let others = others.unwrap_or_default();
    let manual = content_api(&s).install_version(&s.paths, &inst, &source, &project, &title, kind, version.as_deref(), &others).await.map_err(e)?;
    Ok(manual.into_iter().map(|(name, url)| ManualDownload { name, url }).collect())
}

/// Versions of a project from every platform in `refs`, newest first; only
/// ones that fit instance `id` when given, else ones for `minecraft` and/or
/// `loader` when given.
#[tauri::command]
async fn content_versions(s: State<'_, Arc<AppState>>, id: Option<String>, kind: Kind, refs: Vec<content::ProjectRef>,
                          minecraft: Option<String>, loader: Option<LoaderKind>) -> Res<content::VersionList> {
    let c = content_api(&s);
    match id {
        Some(id) => { let inst = Instance::load(&s.paths, &id).map_err(e)?; Ok(c.project_versions(&refs, Some(&inst), kind).await) }
        None if minecraft.is_some() || loader.is_some() => Ok(c.filtered_versions(&refs, minecraft.as_deref(), loader, kind).await),
        None => Ok(c.project_versions(&refs, None, kind).await),
    }
}

#[tauri::command]
fn remove_content(s: State<'_, Arc<AppState>>, id: String, source: Source, project: String) -> Res<()> {
    s.content_unlocked(&id)?;
    let inst = Instance::load(&s.paths, &id).map_err(e)?;
    content_api(&s).remove(&s.paths, &inst, &source, &project).map_err(e)
}

#[derive(Serialize)]
struct ImportResult {
    instance: Instance,
    manual: Vec<ManualDownload>,
    /// Files that couldn't be downloaded; the instance waits for them (see sources_cmds::retry_pending).
    pending: Vec<content::modpack::Pending>,
    /// Custom sources the pack uses that aren't in Settings → Sources.
    missing_sources: Vec<content::export::PackSource>,
    /// What changed on the way in, as sentences (a Horizon build this computer can't get).
    notes: Vec<String>,
}

fn import_result(r: content::modpack::Imported) -> ImportResult {
    ImportResult { instance: r.instance, manual: r.manual.into_iter().map(|(name, url)| ManualDownload { name, url }).collect(), pending: r.pending, missing_sources: r.missing_sources, notes: r.notes }
}

#[tauri::command]
async fn install_modpack(s: State<'_, Arc<AppState>>, source: Source, project: String, version: Option<String>) -> Res<ImportResult> {
    // Horizon's modpacks are .hpack files: their mods come from its registry.
    if source == Source::Horizon {
        return content::hpack::install_from_registry(&content_api(&s), &s.paths, &project, version.as_deref()).await.map(import_result).map_err(e);
    }
    content::modpack::install_version_from(&content_api(&s), &s.paths, &source, &project, version.as_deref()).await.map(import_result).map_err(e)
}

#[tauri::command]
async fn import_modpack_file(s: State<'_, Arc<AppState>>, path: String) -> Res<ImportResult> {
    content::modpack::import_file(&content_api(&s), &s.paths, std::path::Path::new(&path)).await.map(import_result).map_err(e)
}

// ---------- export ----------

/// Horizon instances are exported as Horizon's own modpacks (`export_hpack`).
const HORIZON_NO_EXPORT: &str = "Horizon instances are exported as Horizon modpacks: use Export to .hpack instead.";

use content::export::{ExportOptions, ExportSelection, Exported};

#[tauri::command]
fn export_options(s: State<'_, Arc<AppState>>, id: String) -> Res<ExportOptions> {
    let inst = Instance::load(&s.paths, &id).map_err(e)?;
    if inst.loader.kind == LoaderKind::Horizon { return Err(HORIZON_NO_EXPORT.into()); }
    Ok(content::export::options(&content_api(&s), &s.paths, &inst))
}

/// Build a .mrpack at `path`. `symbol_png` (base64) is the instance's symbol
/// icon rendered by the UI, for the pack's icon.png.
#[tauri::command]
async fn export_mrpack(s: State<'_, Arc<AppState>>, id: String, selection: ExportSelection, path: String, symbol_png: Option<String>) -> Res<Exported> {
    let inst = Instance::load(&s.paths, &id).map_err(e)?;
    let dest = if path.to_lowercase().ends_with(".mrpack") { std::path::PathBuf::from(path) } else { std::path::PathBuf::from(format!("{path}.mrpack")) };
    let png = symbol_png.and_then(|b| B64.decode(b.trim()).ok());
    content::export::export_mrpack(&content_api(&s), &s.paths, &inst, &selection, &dest, png.as_deref()).await.map_err(e)
}

/// Build a Horizon modpack (.hpack) of a Horizon instance at `path`.
#[tauri::command]
async fn export_hpack(s: State<'_, Arc<AppState>>, id: String, options: content::hpack::HpackOptions, path: String) -> Res<Exported> {
    let inst = Instance::load(&s.paths, &id).map_err(e)?;
    let dest = if path.to_lowercase().ends_with(".hpack") { std::path::PathBuf::from(path) } else { std::path::PathBuf::from(format!("{path}.hpack")) };
    content::hpack::export(&content_api(&s), &s.paths, &inst, &options, &dest).await.map_err(e)
}

// ---------- launch ----------

#[derive(Clone, Serialize)]
struct LaunchProgress { instance: String, stage: String, done: u64, total: u64 }

#[derive(Clone, Serialize)]
struct GameLog { instance: String, line: String }

#[derive(Clone, Serialize)]
struct GameExit { instance: String, code: Option<i32>, crashed: bool, crash: Option<launcher_core::crash::CrashInfo> }

#[tauri::command]
fn running_instances(s: State<'_, Arc<AppState>>) -> Vec<String> { s.running.lock().unwrap().keys().cloned().collect() }

#[tauri::command]
async fn launch_instance(app: tauri::AppHandle, s: State<'_, Arc<AppState>>, id: String, quick_play: Option<launch::QuickPlay>, skip_check: Option<bool>) -> Res<()> {
    launcher_core::instance::check_id(&id).map_err(e)?;
    let state = s.inner().clone();
    // Claim the instance before anything slow, so a second Play (or a content change) can't race this one.
    {
        let running = state.running.lock().unwrap();
        let mut starting = state.starting.lock().unwrap();
        if running.contains_key(&id) { return Err("This instance is already running.".into()); }
        if !starting.insert(id.clone()) { return Err("This instance is already starting.".into()); }
    }
    let _starting = Starting { state: state.clone(), id: id.clone() };
    let settings = state.settings.lock().unwrap().clone();
    let mut inst = Instance::load(&state.paths, &id).map_err(e)?;
    if let Some(launch::QuickPlay::Singleplayer(world)) = &quick_play {
        launcher_core::worlds::check_name(world).map_err(e)?;
        if !launcher_core::worlds::saves_dir(&inst.game_dir(&state.paths)).join(world).join("level.dat").is_file() {
            return Err(format!("The world \"{world}\" doesn't exist any more."));
        }
    }

    // Account first, so a sign-in problem shows before a long download.
    let mut list = AccountList::load(&state.paths);
    let uuid = list.active.clone().ok_or("Sign in with your Microsoft account first.")?;
    let mut account = store::load_secret(&uuid)?;
    if account.needs_refresh() {
        account = authenticator(&state)?.refresh(&account).await.map_err(e)?;
        store::save_secret(&account)?;
        list.upsert(&account);
        let _ = list.save(&state.paths);
    }
    // Horizon starts its own game, straight from its Launch API.
    if inst.loader.kind == LoaderKind::Horizon {
        return horizon_cmds::launch(app, state, inst, account, quick_play, _starting).await;
    }

    let emit = {
        let app = app.clone();
        let id = id.clone();
        move |stage: &str, done: u64, total: u64| {
            let _ = app.emit("launch-progress", LaunchProgress { instance: id.clone(), stage: stage.into(), done, total });
        }
    };

    // Mods the loader would refuse to start with: the UI shows what's wrong and how to fix it
    // (unless the person chose to play anyway, or not to be asked again about exactly these).
    let mut mod_notes: Vec<String> = vec![];
    if settings.check_mods_before_launch && !skip_check.unwrap_or(false) && inst.loader.kind != LoaderKind::Vanilla {
        emit("mods", 0, 0);
        let (paths, checked) = (state.paths.clone(), inst.clone());
        let report = tokio::task::spawn_blocking(move || content::modcheck::check_instance(&paths, &checked)).await.map_err(e)?;
        let dismissed = content::modcheck::is_dismissed(&state.paths, &inst, &report.set_key);
        if report.errors().next().is_some() && !dismissed {
            return Err(format!("MOD_PROBLEMS:{}", serde_json::to_string(&report).map_err(e)?));
        }
        mod_notes = report.problems.iter().map(|p| p.sentence()).collect();
    }

    emit("metadata", 0, 0);
    let (vanilla, _) = install::resolve_chain(&state.http, &state.paths, &inst.minecraft).await.map_err(e)?;
    let rosetta_needed = install::needs_rosetta(&vanilla);
    let required = vanilla.java_version.as_ref().map(|j| j.major_version).unwrap_or(8);
    let component = vanilla.java_version.as_ref().map(|j| j.component.clone()).unwrap_or(java::default_component().into());
    let java_override = inst.java_path.clone().or(settings.java_path.clone()).filter(|p| !p.trim().is_empty());
    let (java_bin, rosetta, java_label) = match java_override {
        Some(p) => (std::path::PathBuf::from(&p), false, format!("{p} (set in settings)")),
        None => match java::pick_java(&java::detect_system_javas(Some(&state.paths.runtimes())), required, rosetta_needed, inst.loader.kind) {
            Some(j) => {
                let label = format!("{} {} ({}) at {}", j.vendor.as_deref().unwrap_or("Java"), j.version, j.arch, j.path.display());
                (j.path, false, label)
            }
            None => match java::installed_runtime(&state.paths, &component, rosetta_needed) {
                Some(rt) => { let label = format!("Mojang {} {} at {}", rt.component, rt.version, rt.java.display()); (rt.java, rt.rosetta, label) }
                None if settings.auto_download_java => {
                    let rt = download_java(&state, &emit, &component, rosetta_needed).await?;
                    let label = format!("Mojang {} {} at {}", rt.component, rt.version, rt.java.display());
                    (rt.java, rt.rosetta, label)
                }
                // The UI recognises this and offers to download Java.
                None => return Err(format!("NEEDS_JAVA:{required}:{component}:{rosetta_needed}:{}", inst.minecraft)),
            },
        },
    };

    emit("loader", 0, 0);
    let version_id = loaders::ensure_profile(&state.http, &state.paths, &java_bin, &inst.minecraft, &inst.loader).await.map_err(e)?;

    let em = emit.clone();
    let stage_cb: install::StageFn = Arc::new(move |st, p| {
        let name = serde_json::to_value(st).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default();
        match p { Some(p) => em(&name, p.done_bytes, p.total_bytes), None => em(&name, 0, 0) }
    });
    let resolved = install::install_version(&state.http, &state.paths, &version_id, settings.concurrency, Some(stage_cb)).await.map_err(e)?;

    let mut jvm_args = settings.jvm_args.clone();
    jvm_args.extend(inst.jvm_args.iter().cloned());
    let opts = launch::LaunchOptions {
        java: java_bin,
        game_dir: inst.game_dir(&state.paths),
        memory_mb: inst.memory_mb.unwrap_or(settings.memory_mb),
        extra_jvm_args: jvm_args,
        resolution: inst.resolution.or(settings.resolution),
        client_id: settings.client_id(),
        quick_play: quick_play.clone(),
    };
    let quick_play_note = match (&quick_play, launch::supports_quick_play(&resolved.version)) {
        (Some(launch::QuickPlay::Singleplayer(_)), false) =>
            Some(format!("Minecraft {} can't open a world directly (that needs 1.20 or newer), so it starts at the title screen.", inst.minecraft)),
        (Some(launch::QuickPlay::Multiplayer(server)), false) =>
            Some(format!("Minecraft {} has no Quick Play, so it joins {server} with --server and --port.", inst.minecraft)),
        _ => None,
    };
    let session = account.session();
    crash_cmds::note_token(&state, &session.access_token);
    let (java_program, args) = launch::build_command(&state.paths, &resolved, &session, &opts);
    // Run under "Minecraft (PL)" rather than "java", so Screen Time and the Dock see the game.
    // With Minecraft's own icon, from the version's assets.
    let icon = launcher_core::runner::minecraft_icon(&state.paths, &resolved);
    let (program, _) = launcher_core::runner::program(&state.paths, &java_program, icon.as_deref());
    let rosetta = rosetta || resolved.needs_rosetta;
    let mut child = match launch::spawn(&program, &args, &opts.game_dir, rosetta) {
        Ok(c) => Ok(c),
        Err(_) if program != java_program => launch::spawn(&java_program, &args, &opts.game_dir, rosetta),
        Err(err) => Err(err),
    }.map_err(|err| format!("Couldn't start Java: {err}"))?;
    emit("running", 0, 0);

    inst.last_played = Some(chrono::Utc::now());
    let _ = inst.save(&state.paths);
    if let Some(pid) = child.id() { state.running.lock().unwrap().insert(id.clone(), pid); }
    drop(_starting);

    let _ = app.emit("game-log", GameLog { instance: id.clone(), line: format!("[Perfect Launcher] Java: {java_label}") });
    let _ = app.emit("game-log", GameLog { instance: id.clone(), line: format!("[Perfect Launcher] {}", launch::redact(&args, &session).join(" ")) });
    if let Some(note) = quick_play_note { let _ = app.emit("game-log", GameLog { instance: id.clone(), line: format!("[Perfect Launcher] {note}") }); }
    for note in mod_notes { let _ = app.emit("game-log", GameLog { instance: id.clone(), line: format!("[Perfect Launcher] {note}") }); }
    for (pipe, is_err) in [(child.stdout.take().map(|p| Box::new(p) as Box<dyn tokio::io::AsyncRead + Unpin + Send>), false),
                           (child.stderr.take().map(|p| Box::new(p) as Box<dyn tokio::io::AsyncRead + Unpin + Send>), true)] {
        if let Some(pipe) = pipe {
            let app = app.clone();
            let id = id.clone();
            let token = session.access_token.clone();
            tokio::spawn(async move {
                let mut lines = tokio::io::BufReader::new(pipe).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let line = line.replace(&token, "<access token>");
                    let line = if is_err { format!("[stderr] {line}") } else { line };
                    let _ = app.emit("game-log", GameLog { instance: id.clone(), line });
                }
            });
        }
    }

    if settings.close_on_launch { window::hide_main(&app); }
    let app2 = app.clone();
    tokio::spawn(async move {
        let started = std::time::SystemTime::now();
        let clock = std::time::Instant::now();
        let status = child.wait().await.ok();
        let secs = clock.elapsed().as_secs();
        state.running.lock().unwrap().remove(&id);
        let _ = Instance::record_session(&state.paths, &id, secs);
        let code = status.and_then(|s| s.code());
        let crash = crash_cmds::on_exit(&state, &id, status, started).await;
        let _ = app2.emit("game-exit", GameExit { instance: id, code, crashed: crash.is_some(), crash });
        // Come back once the last game is closed ("Hide while playing"), not while another still runs.
        let idle = state.running.lock().unwrap().is_empty() && state.starting.lock().unwrap().is_empty();
        if idle && window::is_hidden(&app2) { window::show_main(&app2); }
    });
    Ok(())
}

async fn download_java(state: &AppState, emit: &(impl Fn(&str, u64, u64) + Clone + Send + Sync + 'static), component: &str, intel: bool) -> Res<java::JavaRuntime> {
    emit("java", 0, 0);
    let em = emit.clone();
    let cb: launcher_core::download::ProgressFn = Arc::new(move |p| em("java", p.done_bytes, p.total_bytes));
    java::ensure_runtime(&state.http, &state.paths, component, intel, Some(cb)).await.map_err(e)
}

#[tauri::command]
fn list_system_javas(s: State<'_, Arc<AppState>>) -> Vec<java::SystemJava> {
    java::detect_system_javas(Some(&s.paths.runtimes()))
}

/// Check a Java the person picked (the program, its home folder or a .jdk bundle).
#[tauri::command]
fn check_java(path: String) -> Res<java::SystemJava> {
    java::inspect_java(std::path::Path::new(&path)).ok_or_else(|| "That isn't a Java installation Perfect Launcher can use. Pick the java program in its bin folder, or the Java folder itself.".to_string())
}

/// Download Mojang's Java `component` (after the user agreed). Progress goes
/// out as launch-progress with stage "java" for `instance`.
#[tauri::command]
async fn install_java(app: tauri::AppHandle, s: State<'_, Arc<AppState>>, instance: String, component: String, intel: bool) -> Res<()> {
    let emit = move |stage: &str, done: u64, total: u64| {
        let _ = app.emit("launch-progress", LaunchProgress { instance: instance.clone(), stage: stage.into(), done, total });
    };
    download_java(&s, &emit, &component, intel).await.map(|_| ())
}

/// Ask the game to quit; with `force` (a second click on "Stopping…"), kill it.
/// On Windows the first try closes its window like the close button would.
#[tauri::command]
fn stop_instance(s: State<'_, Arc<AppState>>, id: String, force: Option<bool>) -> Res<()> {
    let pid = s.running.lock().unwrap().get(&id).copied().ok_or("The game isn't running.")?;
    let force = force.unwrap_or(false);
    crash_cmds::mark_stopping(&s, &id);
    #[cfg(unix)]
    {
        std::process::Command::new("kill").args([if force { "-KILL" } else { "-TERM" }, &pid.to_string()]).status().map_err(e)?;
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let pid = pid.to_string();
        let mut args = vec!["/PID", pid.as_str(), "/T"];
        if force { args.push("/F"); }
        std::process::Command::new("taskkill").args(&args)
            .creation_flags(launcher_core::platform::CREATE_NO_WINDOW).status().map_err(e)?;
    }
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let paths = Paths::new(Paths::default_root());
    let mut settings = Settings::load(&paths);
    // The CurseForge key moves from settings.json to the keychain (Settings → Sources).
    settings.migrate_curseforge_key(&paths);
    let state = Arc::new(AppState {
        paths, http: Http::new(), settings: Mutex::new(settings), running: Mutex::new(HashMap::new()),
        starting: Mutex::new(HashSet::new()), crash: Default::default(), keys: Default::default(),
        versions: Default::default(),
    });
    // Custom sources' names and colors follow their last-read source.json.
    sources_cmds::follow_snapshots(&state);
    // Read the sources' API keys from the keychain now, in the background: the first
    // read in a run can take seconds, and shouldn't hold up the first search or refresh.
    { let st = state.clone(); std::thread::spawn(move || { let list = st.settings.lock().unwrap().sources.clone(); st.source_keys(&list); }); }
    let app = tauri::Builder::default()
        // First: a second copy (e.g. started by a shortcut) hands its arguments over and exits.
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| shortcuts::on_second_instance(app, argv)))
        // Size and place of the window survive restarts (never whether it's hidden: "Hide while playing").
        .plugin(tauri_plugin_window_state::Builder::default()
            .with_state_flags(tauri_plugin_window_state::StateFlags::all() - tauri_plugin_window_state::StateFlags::VISIBLE)
            .build())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .manage(shortcuts::LaunchRequests::from_args(std::env::args()))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(state)
        .manage(source_tool::ToolState::default())
        .manage(sharing_cmds::Sharing::default())
        .manage(inbox_cmds::Inbox::default())
        .setup(|app| { crash_cmds::listen(app.handle()); sharing_cmds::start(app.handle()); Ok(()) })
        .invoke_handler(tauri::generate_handler![
            get_settings, set_settings, system_locales, data_dir, system_memory,
            list_versions, loader_versions, self_update_mode,
            list_instances, create_instance, update_instance, delete_instance, instance_backups, instance_folder, set_instance_image, instance_image,
            list_accounts, begin_sign_in, finish_sign_in, set_active_account, remove_account,
            running_instances, launch_instance, stop_instance, list_system_javas, check_java, install_java,
            search_content, list_content, check_updates, update_content, set_content_locked, set_content_enabled, remove_content_file, content_icons, install_content, content_versions, remove_content, install_modpack, import_modpack_file,
            export_options, export_mrpack, export_hpack,
            retarget::retarget_plan, retarget::retarget_apply, retarget::duplicate_instance,
            skins::skin_profile, skins::skin_library, skins::read_skin_file, skins::add_library_skin, skins::apply_skin_file,
            skins::apply_library_skin, skins::rename_library_skin, skins::delete_library_skin, skins::reset_skin, skins::set_cape, skins::default_skins, skins::apply_default_skin,
            worlds::list_worlds, worlds::world_folder, worlds::world_backup, worlds::world_backup_all, worlds::world_backups, worlds::world_restore, worlds::world_delete_backup,
            worlds::world_duplicate, worlds::world_rename, worlds::world_delete, worlds::world_datapacks, worlds::world_set_datapack, worlds::instance_datapacks_folder,
            worlds::list_servers, worlds::edit_servers, worlds::list_screenshots, worlds::delete_screenshot, worlds::screenshot_bytes,
            shortcuts::take_launch_requests, shortcuts::shortcut_options, shortcuts::create_shortcut, shortcuts::reveal_shortcut,
            crash_cmds::last_crash, crash_cmds::analyze_last_crash, crash_cmds::crash_file,
            content_cmds::content_deps, content_cmds::content_orphans, content_cmds::remove_content_files,
            content_cmds::pack_status, content_cmds::update_pack, content_cmds::pack_content,
            browse_cmds::content_categories, browse_cmds::project_details, browse_cmds::version_changelog, browse_cmds::compatible_instances, browse_cmds::content_versions_page,
            content_cmds::identify_content, content_cmds::classify_dropped, content_cmds::add_content_files, content_cmds::update_counts,
            content_cmds::mod_problems, content_cmds::dismiss_mod_problems, content_cmds::find_missing_mods,
            crash_cmds::previous_log, crash_cmds::logs_folder,
            sources_cmds::list_sources, sources_cmds::add_source, sources_cmds::update_source, sources_cmds::reorder_sources,
            sources_cmds::set_source_key, sources_cmds::refresh_source, sources_cmds::remove_source, sources_cmds::has_pack_source,
            sources_cmds::retry_pending, sources_cmds::remove_pending,
            source_tool::open_source_tool, source_tool::tool_account, source_tool::tool_set_token, source_tool::tool_forget_token,
            source_tool::tool_repos, source_tool::tool_orgs, source_tool::tool_recent, source_tool::tool_open, source_tool::tool_reload,
            source_tool::tool_set_files_repo, source_tool::tool_create_repo, source_tool::tool_save, source_tool::tool_check, source_tool::tool_history,
            source_tool::tool_releases, source_tool::tool_create_release, source_tool::tool_upload, source_tool::tool_delete_assets,
            source_tool::tool_inspect_files, source_tool::tool_preview,
            source_tool::tool_stage, source_tool::tool_changes, source_tool::tool_discard, source_tool::tool_resolve, source_tool::tool_commit,
            source_tool::tool_rebase, source_tool::tool_drafts, source_tool::tool_preview_search, source_tool::tool_preview_page,
            source_tool::tool_preview_versions, source_tool::tool_preview_changelog,
            sharing_cmds::sharing_overview, sharing_cmds::sharing_set_username, sharing_cmds::sharing_skip_onboarding, sharing_cmds::sharing_secret,
            sharing_cmds::sharing_import_secret, sharing_cmds::sharing_add_friend, sharing_cmds::sharing_remove_friend, sharing_cmds::sharing_ignore_request,
            sharing_cmds::share_info, sharing_cmds::share_push, sharing_cmds::share_stop, sharing_cmds::share_accept, sharing_cmds::share_decline,
            sharing_cmds::share_update, sharing_cmds::share_dismiss,
            inbox_cmds::inbox_get, inbox_cmds::inbox_add, inbox_cmds::inbox_mark, inbox_cmds::inbox_dismiss, inbox_cmds::inbox_clear, inbox_cmds::inbox_prune,
            horizon_cmds::horizon_builds, horizon_cmds::horizon_status, horizon_cmds::horizon_set_build, horizon_cmds::native_consent,
            horizon_cmds::install_build_tools, horizon_cmds::native_build, horizon_cmds::native_stop, horizon_cmds::rust_consent,
            horizon_cmds::horizon_storage, horizon_cmds::horizon_storage_remove,
        ])
        .build(tauri::generate_context!())
        .expect("error while running Perfect Launcher");
    app.run(|app, event| {
        // macOS: clicking the Dock icon brings the window back (e.g. hidden while playing).
        #[cfg(target_os = "macos")]
        if let tauri::RunEvent::Reopen { .. } = event { window::show_main(app); }
        #[cfg(not(target_os = "macos"))]
        let _ = (app, event);
    });
}
