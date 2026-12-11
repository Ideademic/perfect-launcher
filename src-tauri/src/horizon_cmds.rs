//! Horizon instances: their builds, starting the game straight through Horizon's
//! Launch API (never Horizon's own launcher), and native mod builds.
//!
//! `launch` is `launch_instance`'s Horizon branch: download and check the build,
//! prepare its resources from vanilla's files (Java from the usual pick / NEEDS_JAVA
//! flow), sync the content switches, then run `horizon-client` with the session JSON
//! on its standard input and stream its output like a Java game's.

use crate::{crash_cmds, e, window, AppState, GameExit, GameLog, LaunchProgress, Res, Starting};
use launcher_core::auth::Account;
use launcher_core::horizon::{self, builds, hmod, native, prepare, rust};
use launcher_core::instance::Instance;
use launcher_core::{install, java, launch};
use serde::Serialize;
use std::sync::Arc;
use tauri::{Emitter, State};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt};

/// New Instance's list of Horizon builds (offered now, plus every one downloaded).
#[tauri::command]
pub async fn horizon_builds(s: State<'_, Arc<AppState>>) -> Res<builds::BuildList> {
    Ok(builds::list(&s.http, &s.paths).await)
}

/// What Horizon content an instance's build loads, and whether a newer build is out (loader update).
#[derive(Serialize)]
pub struct HorizonStatus {
    pub build: String,
    pub title: String,
    pub downloaded: bool,
    /// A newer build Horizon offers for this computer.
    pub newer: Option<builds::BuildItem>,
    /// Enabled native mods and what building them takes.
    pub native: NativeStatus,
}

#[derive(Serialize, Default)]
pub struct NativeStatus {
    pub mods: Vec<native::NativeMod>,
    /// Ready to play (a build with exactly these mods on this build exists).
    pub built: bool,
    /// Mods the ready build left out (made for another Horizon build), by id.
    pub left_out: Vec<String>,
    pub prerequisites: native::Prerequisites,
    /// The person agreed to build and run these mods as they are now.
    pub consented: bool,
    /// Bytes used by native builds, Horizon's build tools and their Rust.
    pub disk: u64,
    /// About how long a build takes here, in seconds.
    pub estimate_secs: u64,
    /// How long the ready build took, in seconds.
    pub last_secs: Option<u64>,
    /// Horizon's build tools are downloaded already; their Rust is ready (Horizon's own or the person's laid out).
    pub tools: bool,
    pub rust: bool,
    /// A build of this instance is under way.
    pub building: bool,
}

/// Native builds under way: instance id → the build tools' process id.
static BUILDING: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, u32>>> = std::sync::LazyLock::new(Default::default);
/// Instances whose build the person stopped.
static STOPPED: std::sync::LazyLock<std::sync::Mutex<std::collections::HashSet<String>>> = std::sync::LazyLock::new(Default::default);

fn native_status(s: &AppState, inst: &Instance) -> NativeStatus {
    native::migrate(&s.paths, inst);
    let build = inst.loader.version.as_deref().and_then(|v| builds::read_record(&s.paths, v));
    let mods = native::enabled_mods(&s.paths, inst);
    let mut out = NativeStatus {
        disk: native::disk_use(&s.paths), estimate_secs: native::estimate_secs(&s.paths),
        tools: horizon::tool::installed(&s.paths).is_some(), rust: native::rust_ready(&s.paths),
        building: BUILDING.lock().unwrap().contains_key(&inst.id), ..Default::default()
    };
    if mods.is_empty() { return out; }
    out.prerequisites = native::prerequisites();
    let plan = build.as_ref().map(|b| native::plan(&s.paths, inst, b)).unwrap_or_else(|| native::plan_mods(mods.clone(), inst.loader.version.as_deref().unwrap_or_default(), |_| false));
    if let Some(p) = &plan {
        out.consented = native::consented(&s.paths, p);
        if let Some(b) = native::built(&s.paths, &p.key) { out.built = true; out.left_out = b.left_out; out.last_secs = Some(b.secs); }
    }
    out.mods = mods;
    out
}

#[tauri::command]
pub async fn horizon_status(s: State<'_, Arc<AppState>>, id: String) -> Res<HorizonStatus> {
    let inst = Instance::load(&s.paths, &id).map_err(e)?;
    let build = inst.loader.version.clone().unwrap_or_default();
    let list = builds::list(&s.http, &s.paths).await;
    let newer = list.builds.iter().find(|b| b.online).filter(|b| b.id != build && b.date >= builds::date_of(&build)).cloned();
    Ok(HorizonStatus {
        title: horizon::build_label(&build), downloaded: builds::read_record(&s.paths, &build).is_some(), newer, native: native_status(&s, &inst), build,
    })
}

/// Move a Horizon instance to another build (its content stays; native mods rebuild).
#[tauri::command]
pub fn horizon_set_build(s: State<'_, Arc<AppState>>, id: String, build: String) -> Res<Instance> {
    s.not_busy(&id, "changing its Horizon build")?;
    horizon::check_build_id(&build).map_err(e)?;
    let mut inst = Instance::load(&s.paths, &id).map_err(e)?;
    if inst.loader.kind != launcher_core::instance::LoaderKind::Horizon { return Err("This isn't a Horizon instance.".into()); }
    inst.loader.version = Some(build);
    inst.save(&s.paths).map_err(e)?;
    Ok(inst)
}

/// The person agreed (or no longer agrees) to build and run the instance's native mods as they are now.
#[tauri::command]
pub fn native_consent(s: State<'_, Arc<AppState>>, id: String, yes: bool) -> Res<()> {
    let inst = Instance::load(&s.paths, &id).map_err(e)?;
    let shas: Vec<String> = native::enabled_mods(&s.paths, &inst).into_iter().map(|m| m.sha256).collect();
    native::set_consent(&s.paths, &shas, yes).map_err(e)
}

/// The person agreed (or no longer agrees) to Horizon's build tools downloading Rust `version`
/// (asked for by a build failing with `NEEDS_RUST:<json>`).
#[tauri::command]
pub fn rust_consent(s: State<'_, Arc<AppState>>, version: String, yes: bool) -> Res<()> {
    if !rust::valid_version(&version) { return Err("That isn't a Rust version.".into()); }
    rust::set_consent(&s.paths, &version, yes).map_err(e)
}

/// Disk used by Horizon's build tools, their Rust, caches and native builds (Settings → Advanced,
/// a Horizon instance's Settings tab).
#[tauri::command]
pub async fn horizon_storage(s: State<'_, Arc<AppState>>) -> Res<rust::Storage> {
    let paths = s.paths.clone();
    tokio::task::spawn_blocking(move || rust::storage(&paths)).await.map_err(e)
}

/// Remove Horizon's build tools and everything they made, and the native builds (never the
/// person's own Rust). Refused while a native build runs or a Horizon game runs or starts.
#[tauri::command]
pub async fn horizon_storage_remove(s: State<'_, Arc<AppState>>) -> Res<rust::Storage> {
    if !BUILDING.lock().unwrap().is_empty() { return Err("Wait for the native build to finish (or stop it) before removing Horizon's build tools.".into()); }
    let busy: Vec<String> = s.running.lock().unwrap().keys().cloned().chain(s.starting.lock().unwrap().iter().cloned()).collect();
    if busy.iter().any(|id| Instance::load(&s.paths, id).is_ok_and(|i| i.loader.kind == launcher_core::instance::LoaderKind::Horizon)) {
        return Err("Quit Horizon first: its build tools can't be removed while a Horizon game is running or starting.".into());
    }
    rust::remove_all(&s.paths, &|line| eprintln!("[Horizon build tools] {line}")).await.map_err(e)
}

/// Start Apple's installer for the Command Line Tools (macOS asks the person itself).
#[tauri::command]
pub fn install_build_tools() -> Res<()> {
    #[cfg(target_os = "macos")]
    { std::process::Command::new("/usr/bin/xcode-select").arg("--install").spawn().map_err(e)?; Ok(()) }
    #[cfg(not(target_os = "macos"))]
    { Err("Install the tools with your system's own installer.".into()) }
}

/// A native build's progress for the dialog: Horizon's words and how far it is.
#[derive(Clone, Serialize)]
struct NativeProgress { instance: String, step: String, label: String, fraction: Option<f64> }

/// Build an instance's native mods with Horizon's build tools (asked for before playing;
/// `force` builds again even when a build is ready). Progress: `launch-progress` stage "native"
/// (per mille) and `native-progress`; output lines go to the instance's log.
#[tauri::command]
pub async fn native_build(app: tauri::AppHandle, s: State<'_, Arc<AppState>>, id: String, force: Option<bool>) -> Res<native::Built> {
    let state = s.inner().clone();
    s.not_busy(&id, "building its native mods")?;
    if BUILDING.lock().unwrap().contains_key(&id) { return Err("This instance's native mods are being built already.".into()); }
    let inst = Instance::load(&state.paths, &id).map_err(e)?;
    native::migrate(&state.paths, &inst);
    let build_id = inst.loader.version.clone().ok_or("This Horizon instance has no build chosen.")?;
    let log = { let app = app.clone(); let id = id.clone(); move |line: String| { let _ = app.emit("game-log", GameLog { instance: id.clone(), line: format!("[Native build] {line}") }); } };
    let emit = { let app = app.clone(); let id = id.clone(); move |stage: &str, done: u64, total: u64| { let _ = app.emit("launch-progress", LaunchProgress { instance: id.clone(), stage: stage.into(), done, total }); } };
    emit("native", 0, 0);
    BUILDING.lock().unwrap().insert(id.clone(), 0);
    STOPPED.lock().unwrap().remove(&id);
    let r = async {
        let build = builds::ensure(&state.http, &state.paths, &build_id, None).await.map_err(e)?;
        let plan = native::plan(&state.paths, &inst, &build).ok_or("This instance has no native mods turned on.")?;
        if plan.cached && !force.unwrap_or(false) { return native::built(&state.paths, &plan.key).ok_or_else(|| "The build went missing.".to_string()); }
        let pre = native::prerequisites();
        if !pre.ok { return Err(pre.advice); }
        if !native::consented(&state.paths, &plan) { return Err("NEEDS_NATIVE_CONSENT".into()); }
        // Horizon builds only on a prepared build: the same preparation as Play.
        let settings = state.settings.lock().unwrap().clone();
        ensure_prepared(&state, &settings, &inst, &build, &emit, &log).await?;
        emit("native", 0, 1000);
        let progress = |p: native::Progress| {
            if let Some(f) = p.fraction { emit("native", (f * 1000.0) as u64, 1000); }
            let _ = app.emit("native-progress", NativeProgress { instance: id.clone(), step: p.step, label: p.label, fraction: p.fraction });
        };
        let started = |pid: u32| { BUILDING.lock().unwrap().insert(id.clone(), pid); };
        let reporter = native::Reporter { log: &log, progress: &progress, started: &started };
        let built = native::build(&state.http, &state.paths, &build, &inst.game_dir(&state.paths), &plan, &reporter).await.map_err(|err| {
            if STOPPED.lock().unwrap().contains(&id) { native::CANCELLED.to_string() } else { err.to_string() }
        })?;
        // Builds no instance plays any more go (they're hundreds of MB each).
        let keep: Vec<String> = launcher_core::instance::Instance::list(&state.paths).iter()
            .filter(|i| i.loader.kind == launcher_core::instance::LoaderKind::Horizon)
            .filter_map(|i| { let b = builds::read_record(&state.paths, i.loader.version.as_deref()?)?; native::plan(&state.paths, i, &b).map(|p| p.key) }).collect();
        native::prune(&state.paths, &keep);
        Ok(built)
    }.await;
    BUILDING.lock().unwrap().remove(&id);
    STOPPED.lock().unwrap().remove(&id);
    let _ = app.emit("launch-progress", LaunchProgress { instance: id.clone(), stage: "native-done".into(), done: 0, total: 0 });
    r
}

/// Stop an instance's native build (the build tools and every compiler they started).
#[tauri::command]
pub fn native_stop(id: String) -> Res<()> {
    let pid = BUILDING.lock().unwrap().get(&id).copied();
    match pid {
        Some(pid) if pid != 0 => { STOPPED.lock().unwrap().insert(id); native::stop(pid); Ok(()) }
        Some(_) => Err("The build is still getting ready; stop it in a moment.".into()),
        None => Ok(()),
    }
}

/// Make sure `build`'s resources are prepared from vanilla's files (Java from the usual pick, or `NEEDS_JAVA`).
async fn ensure_prepared(state: &Arc<AppState>, settings: &crate::store::Settings, inst: &Instance, build: &builds::BuildRecord,
                         emit: &(impl Fn(&str, u64, u64) + Clone + Send + Sync + 'static), log: &(impl Fn(String) + Clone + Send + Sync + 'static)) -> Res<()> {
    emit("prepare", 0, 0);
    if prepare::check(&state.paths, build).await.map_err(e)? { return Ok(()); }
    let stage: install::StageFn = { let em = emit.clone(); Arc::new(move |_, p| match p { Some(p) => em("assets", p.done_bytes, p.total_bytes), None => em("assets", 0, 0) }) };
    let resolved = install::install_version(&state.http, &state.paths, &build.minecraft, settings.concurrency, Some(stage)).await.map_err(e)?;
    let server = prepare::ensure_server_jar(&state.http, &state.paths, &resolved.version).await.map_err(e)?;
    let component = resolved.version.java_version.as_ref().map(|j| j.component.clone()).unwrap_or_else(|| java::default_component().into());
    let java_override = inst.java_path.clone().or(settings.java_path.clone()).filter(|p| !p.trim().is_empty());
    let java_bin = match java_override {
        Some(p) => std::path::PathBuf::from(p),
        None => match java::pick_java(&java::detect_system_javas(Some(&state.paths.runtimes())), build.java_major, false, inst.loader.kind) {
            Some(j) => j.path,
            None => match java::installed_runtime(&state.paths, &component, false) {
                Some(rt) => rt.java,
                None if settings.auto_download_java => {
                    let em = emit.clone();
                    let cb: launcher_core::download::ProgressFn = Arc::new(move |p| em("java", p.done_bytes, p.total_bytes));
                    java::ensure_runtime(&state.http, &state.paths, &component, false, Some(cb)).await.map_err(e)?.java
                }
                None => return Err(format!("NEEDS_JAVA:{}:{component}:false:{}", build.java_major, build.minecraft)),
            },
        },
    };
    let mut inputs = prepare::Inputs::of(&state.paths, &build.minecraft, prepare::java_home(&java_bin));
    inputs.server_jar = server;
    prepare::pin_vanilla(&state.http, &state.paths, build, &mut inputs).await.map_err(e)?;
    log(format!("Preparing Horizon's resources from Minecraft {} (the first time takes a few minutes)", build.minecraft));
    let em = emit.clone();
    prepare::prepare(&state.paths, build, &inputs, move |f| em("prepare", (f * 1000.0) as u64, 1000), log.clone()).await.map_err(e)
}

/// The Horizon side of `launch_instance`.
pub(crate) async fn launch(app: tauri::AppHandle, state: Arc<AppState>, mut inst: Instance, account: Account, quick_play: Option<launch::QuickPlay>, starting: Starting) -> Res<()> {
    let id = inst.id.clone();
    let settings = state.settings.lock().unwrap().clone();
    let emit = {
        let app = app.clone();
        let id = id.clone();
        move |stage: &str, done: u64, total: u64| { let _ = app.emit("launch-progress", LaunchProgress { instance: id.clone(), stage: stage.into(), done, total }); }
    };
    let log = {
        let app = app.clone();
        let id = id.clone();
        move |line: String| { let _ = app.emit("game-log", GameLog { instance: id.clone(), line: format!("[Perfect Launcher] {line}") }); }
    };
    let build_id = inst.loader.version.clone().ok_or("This Horizon instance has no build chosen. Pick one in its settings.")?;

    // The build: downloaded and checked once, kept for good.
    emit("horizon", 0, 0);
    let em = emit.clone();
    let cb: launcher_core::download::ProgressFn = Arc::new(move |p| em("horizon", p.done_bytes, p.total_bytes));
    let build = builds::ensure(&state.http, &state.paths, &build_id, Some(cb)).await.map_err(e)?;

    // Resources: checked before every start, prepared when the check asks.
    ensure_prepared(&state, &settings, &inst, &build, &emit, &log).await?;

    // Native mods: a build with exactly these mods on this build must exist (the UI builds it first).
    native::migrate(&state.paths, &inst);
    let program = match native::plan(&state.paths, &inst, &build) {
        Some(p) if p.cached => native::program(&state.paths, &p.key),
        Some(_) => return Err(format!("NEEDS_NATIVE_BUILD:{id}")),
        None => build.client(&state.paths),
    };

    // Content switches follow the files; revoked files are turned off, with a notice.
    let game = inst.game_dir(&state.paths);
    std::fs::create_dir_all(&game).map_err(e)?;
    let mut off = vec![];
    if let Ok(reg) = crate::content_api(&state).horizon_registry().await {
        for item in launcher_core::content::Manifest::load(&state.paths, &inst).items.into_iter().filter(|i| i.source == launcher_core::content::Source::Horizon) {
            let file = game.join(&item.path);
            let sha = launcher_core::horizon::dist::sha256_file(&file).ok();
            if let Some(reason) = reg.index.revoked_reason(&item.project_id, sha.as_deref()) {
                log(format!("{} was taken down from Horizon's registry, so it's turned off: {reason}", item.title));
                if !launcher_core::content::is_disabled(&item.path) { let _ = launcher_core::content::Manifest::set_enabled(&state.paths, &inst, &item.path, false); }
                off.push(item.project_id.clone());
                if let Some(name) = item.path.strip_prefix("resourcepacks/") { off.push(name.to_string()); }
            }
        }
    }
    let _ = hmod::sync_enabled(&game, &off);
    let _ = hmod::sync_shader(&game);
    let _ = hmod::remove_resource_packs(&game, &off);

    // Start it: the build's own options only, the session on standard input.
    let opts = prepare::ClientOptions { game_dir: game.clone(), resolution: inst.resolution.or(settings.resolution), fullscreen: false, quick_play };
    let (args, skipped) = prepare::client_args(&build.client_options(), &horizon::prepared_dir(&state.paths, &build.id), &opts).map_err(e)?;
    let session = account.session();
    crash_cmds::note_token(&state, &session.access_token);
    let json = serde_json::to_string(&prepare::SessionJson {
        name: &session.username, uuid: &session.uuid, access_token: &session.access_token, user_type: "msa", xuid: session.xuid.as_deref(),
    }).map_err(e)?;
    let mut cmd = builds::command(&program);
    cmd.args(&args).current_dir(&game).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    let mut child = cmd.spawn().map_err(|err| format!("Couldn't start Horizon: {err}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(json.as_bytes()).await.map_err(|err| format!("Couldn't hand Horizon the sign-in: {err}"))?;
        drop(stdin);
    }
    emit("running", 0, 0);
    inst.last_played = Some(chrono::Utc::now());
    let _ = inst.save(&state.paths);
    if let Some(pid) = child.id() { state.running.lock().unwrap().insert(id.clone(), pid); }
    drop(starting);

    log(format!("Horizon {} at {}", build.title, program.display()));
    log(format!("{} {}", program.file_name().unwrap_or_default().to_string_lossy(), args.iter().map(|a| a.to_string_lossy()).collect::<Vec<_>>().join(" ")));
    if !skipped.0.is_empty() { log(format!("This Horizon build can't take these, so they're left out: {}.", skipped.0.join(", "))); }

    // stderr's last lines name a crash report or a refused option.
    let tail = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let mut readers = vec![];
    for (pipe, is_err) in [(child.stdout.take().map(|p| Box::new(p) as Box<dyn tokio::io::AsyncRead + Unpin + Send>), false),
                           (child.stderr.take().map(|p| Box::new(p) as Box<dyn tokio::io::AsyncRead + Unpin + Send>), true)] {
        let Some(pipe) = pipe else { continue };
        let app = app.clone();
        let id = id.clone();
        let token = session.access_token.clone();
        let tail = tail.clone();
        readers.push(tokio::spawn(async move {
            let mut lines = tokio::io::BufReader::new(pipe).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let line = line.replace(&token, "<access token>");
                if is_err { let mut t = tail.lock().unwrap(); t.push(line.clone()); if t.len() > 20 { t.remove(0); } }
                let line = if is_err { format!("[stderr] {line}") } else { line };
                let _ = app.emit("game-log", GameLog { instance: id.clone(), line });
            }
        }));
    }

    if settings.close_on_launch { window::hide_main(&app); }
    let app2 = app.clone();
    tokio::spawn(async move {
        let clock = std::time::Instant::now();
        let status = child.wait().await.ok();
        for r in readers { let _ = r.await; }
        let secs = clock.elapsed().as_secs();
        state.running.lock().unwrap().remove(&id);
        let _ = Instance::record_session(&state.paths, &id, secs);
        let code = status.and_then(|s| s.code());
        let lines = tail.lock().unwrap().clone();
        let crash = crash_cmds::horizon_exit(&state, &id, status, &game, &lines);
        let _ = app2.emit("game-exit", GameExit { instance: id, code, crashed: crash.is_some(), crash });
        let idle = state.running.lock().unwrap().is_empty() && state.starting.lock().unwrap().is_empty();
        if idle && window::is_hidden(&app2) { window::show_main(&app2); }
    });
    Ok(())
}
