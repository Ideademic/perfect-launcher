//! Native mods: Rust source in a `.hmod` (`[native]` in its horizon-mod.toml) that Horizon
//! runs only once it is compiled into a game of its own
//! (docs/modding/src/how-to/native-mods/04-what-the-launcher-does.md). The game itself is
//! never rebuilt: each mod compiles to a library linked against the prebuilt game of the
//! instance's build, from that build's published mod SDK, with Horizon's pinned Rust.
//!
//! The compiling is Horizon's own: its launcher's headless `native-build` ([`super::tool`])
//! runs with its data folders inside ours. This module decides what to build (the
//! instance's enabled native mods on its build, keyed by both), stages the mods, runs the
//! tool and reads its progress, then moves the finished game out of the tool's folder into
//! `horizon/native/builds/<key>/`, where Perfect Launcher starts it like any build (Launch
//! API, the base build's prepared resources). A build is reused by every instance with the
//! same mods on the same build, and made again when the mods change.
//!
//! Native mods live in the game folder's `horizon-native-mods/` (as in Horizon's launcher),
//! never `horizon-mods/`, where the game would take them for content mods.

use super::builds::BuildRecord;
use super::tool;
use crate::content::{is_disabled, Manifest};
use crate::error::IoCtx;
use crate::http::Http;
use crate::instance::Instance;
use crate::paths::Paths;
use crate::platform::{Arch, Os, Platform};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub fn root(paths: &Paths) -> PathBuf { super::root(paths).join("native") }
pub fn builds_root(paths: &Paths) -> PathBuf { root(paths).join("builds") }
pub fn build_cache(paths: &Paths, key: &str) -> PathBuf { builds_root(paths).join(key) }
/// The game a finished build plays.
pub fn program(paths: &Paths, key: &str) -> PathBuf { build_cache(paths, key).join("game").join(super::builds::exe("horizon-client")) }
/// The last build's full log (Horizon's own `native/build.log` is kept beside its data too).
pub fn log_path(paths: &Paths) -> PathBuf { root(paths).join("build.log") }

/// How long builds take before one ran here. Measured on an Apple Silicon Mac (2026-12-11,
/// Nightly 2026-11-22): the first build (macro_keys) took 30 s with its downloads (Horizon's
/// build tools 25 MB, the build's mod tools 66 MB, Rust ~146 MB) on a fast connection; a later
/// build of two mods took 5 s. The first estimate leaves room for slower connections.
pub const FIRST_BUILD_SECS: u64 = 120;
pub const LATER_BUILD_SECS: u64 = 15;

/// One enabled native mod of an instance.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct NativeMod {
    pub id: String,
    pub title: String,
    /// Content path ("horizon-native-mods/<id>.hmod").
    pub path: String,
    /// The Horizon commit it pins.
    pub horizon: String,
    pub mixins: String,
    pub sha256: String,
}

/// What a native build of an instance would be.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Plan {
    pub mods: Vec<NativeMod>,
    /// The instance's Horizon build: the prebuilt game the mods compile against.
    pub base: String,
    /// The cache key: (base build, sorted mod SHA-256s).
    pub key: String,
    /// A build with this key is ready.
    pub cached: bool,
}

/// The cache key of a native build.
pub fn cache_key(base: &str, sha256s: &[String]) -> String {
    let mut s: Vec<&str> = sha256s.iter().map(String::as_str).collect();
    s.sort_unstable();
    s.dedup();
    let text = format!("native-1\n{base}\n{}", s.join("\n"));
    super::dist::sha256_hex(text.as_bytes())[..32].to_string()
}

/// The plan for `mods` on build `base`; None without native mods. Mods made for another
/// Horizon build are given to Horizon too: it builds the ones that fit this build and
/// says which it left out (`left_out` of the result).
pub fn plan_mods(mods: Vec<NativeMod>, base: &str, cached: impl Fn(&str) -> bool) -> Option<Plan> {
    if mods.is_empty() { return None; }
    let key = cache_key(base, &mods.iter().map(|m| m.sha256.clone()).collect::<Vec<_>>());
    Some(Plan { cached: cached(&key), mods, base: base.to_string(), key })
}

/// Move native `.hmod`s an older Perfect Launcher put in `horizon-mods/` to
/// `horizon-native-mods/`, keeping the manifest's entries. Returns how many moved.
pub fn migrate(paths: &Paths, inst: &Instance) -> usize {
    let game = inst.game_dir(paths);
    let Ok(rd) = std::fs::read_dir(game.join(super::hmod::MODS_DIR)) else { return 0 };
    let mut moved = vec![];
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !(name.ends_with(".hmod") || name.ends_with(".hmod.disabled")) { continue; }
        if !super::hmod::read_manifest(&e.path()).is_ok_and(|m| m.is_native()) { continue; }
        let to = game.join(super::hmod::NATIVE_DIR).join(&name);
        if to.exists() || std::fs::create_dir_all(to.parent().unwrap()).is_err() { continue; }
        if std::fs::rename(e.path(), &to).is_ok() { moved.push(name); }
    }
    if moved.is_empty() { return 0; }
    let mut m = Manifest::load(paths, inst);
    for i in m.items.iter_mut() {
        if let Some(name) = i.path.strip_prefix(&format!("{}/", super::hmod::MODS_DIR)) && moved.iter().any(|n| n == name) {
            i.path = format!("{}/{name}", super::hmod::NATIVE_DIR);
        }
    }
    let _ = m.save(paths, inst);
    moved.len()
}

/// The instance's enabled native mods (read from their files).
pub fn enabled_mods(paths: &Paths, inst: &Instance) -> Vec<NativeMod> {
    let game = inst.game_dir(paths);
    let manifest = Manifest::load(paths, inst);
    let Ok(rd) = std::fs::read_dir(game.join(super::hmod::NATIVE_DIR)) else { return vec![] };
    let mut out: Vec<NativeMod> = rd.flatten().filter_map(|e| {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".hmod") || is_disabled(&name) { return None; }
        let m = super::hmod::read_manifest(&e.path()).ok()?;
        let n = m.native.clone()?;
        let path = format!("{}/{name}", super::hmod::NATIVE_DIR);
        let title = manifest.items.iter().find(|i| i.path == path).map(|i| i.title.clone()).unwrap_or_else(|| if m.name.is_empty() { m.id.clone() } else { m.name.clone() });
        Some(NativeMod { id: m.id, title, path, horizon: n.horizon, mixins: n.mixins, sha256: super::dist::sha256_file(&e.path()).ok()? })
    }).collect();
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// Plan the instance's native build on its game build.
pub fn plan(paths: &Paths, inst: &Instance, build: &BuildRecord) -> Option<Plan> {
    plan_mods(enabled_mods(paths, inst), &build.id, |k| built(paths, k).is_some())
}

/// A finished build (`build.json` in its cache folder).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Built {
    pub key: String,
    pub base: String,
    /// The version Horizon's build tools named it ("native-<commit>-<key>").
    pub tag: String,
    /// Mod ids built in.
    pub mods: Vec<String>,
    /// Mod ids Horizon left out (made for another build and not fitting this one).
    #[serde(default)]
    pub left_out: Vec<String>,
    /// Seconds the build took, start to finish (downloads included).
    pub secs: u64,
    /// The horizon-launcher version that built it.
    pub tool: String,
    pub built: chrono::DateTime<chrono::Utc>,
}

/// The finished build with `key`, when its game is still there.
pub fn built(paths: &Paths, key: &str) -> Option<Built> {
    let b: Built = serde_json::from_slice(&std::fs::read(build_cache(paths, key).join("build.json")).ok()?).ok()?;
    program(paths, key).is_file().then_some(b)
}

/// Every finished build, newest first.
pub fn all_built(paths: &Paths) -> Vec<Built> {
    let mut v: Vec<Built> = std::fs::read_dir(builds_root(paths)).into_iter().flatten().flatten()
        .filter_map(|e| built(paths, &e.file_name().to_string_lossy())).collect();
    v.sort_by_key(|b| std::cmp::Reverse(b.built));
    v
}

/// How long the next build will take, about: as long as the last one here once Rust is
/// downloaded, else the first build's time (downloads included).
pub fn estimate_secs(paths: &Paths) -> u64 {
    if !rust_ready(paths) { return FIRST_BUILD_SECS; }
    all_built(paths).first().map(|b| b.secs.clamp(10, 3600)).unwrap_or(LATER_BUILD_SECS)
}

/// Whether the Rust of the newest build tools here is ready (Horizon's own or the person's laid out),
/// as far as can be told without the network.
pub fn rust_ready(paths: &Paths) -> bool {
    let Some(t) = tool::installed(paths) else { return false };
    let Ok(v) = std::fs::read_to_string(t.path.with_file_name("rust-version")) else { return false };
    host_target().is_some_and(|target| super::rust::complete(paths, v.trim(), target))
}

// ---------- can this computer build? ----------

/// What building native mods needs that this computer lacks.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Prerequisites {
    pub ok: bool,
    /// What's missing, as short names ("Xcode Command Line Tools", "a C linker (cc)").
    pub missing: Vec<String>,
    /// What to do, as a sentence.
    pub advice: String,
    /// "xcode-select" when the launcher can start Apple's installer for the person.
    pub action: Option<String>,
    /// Inside Flatpak's sandbox, which has no compiler.
    pub sandboxed: bool,
}

fn on_path(program: &str) -> bool {
    let exts: Vec<String> = if cfg!(windows) { vec![".exe".into(), String::new()] } else { vec![String::new()] };
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| exts.iter().any(|e| d.join(format!("{program}{e}")).is_file())))
}

/// Check what Horizon's build tools need besides what they download themselves: Rust and,
/// on Windows, MinGW-w64 come with them; macOS links with Apple's Command Line Tools and
/// Linux with the system's C compiler.
pub fn prerequisites() -> Prerequisites {
    if std::env::var_os("FLATPAK_ID").is_some() || std::path::Path::new("/.flatpak-info").exists() {
        return Prerequisites { ok: false, missing: vec!["a compiler".into()], sandboxed: true, action: None,
            advice: "The Flatpak version of Perfect Launcher runs in a sandbox without a compiler, so it can't build native mods. Use the AppImage or .deb to build them, or turn native mods off.".into() };
    }
    if tool::host_asset().is_none() {
        return Prerequisites { ok: false, missing: vec![], sandboxed: false, action: None,
            advice: format!("Horizon doesn't make its build tools for {} on this kind of processor, so native mods can't be built here. Turn them off to play.", super::builds::platform_name()) };
    }
    match Platform::current().os {
        Os::MacOs => {
            let ok = std::process::Command::new("/usr/bin/xcode-select").arg("-p").output().is_ok_and(|o| o.status.success())
                && std::path::Path::new("/usr/bin/cc").exists();
            if ok { return Prerequisites { ok: true, ..Default::default() }; }
            Prerequisites { ok: false, missing: vec!["Xcode Command Line Tools".into()], action: Some("xcode-select".into()), sandboxed: false,
                advice: "Building native mods links them with Apple's Xcode Command Line Tools (a free download from Apple). Install them, then check again.".into() }
        }
        // Horizon's build tools bring their own Rust and MinGW-w64 (WinLibs) on Windows.
        Os::Windows => Prerequisites { ok: true, ..Default::default() },
        Os::Linux => {
            if on_path("cc") || on_path("gcc") || on_path("clang") { return Prerequisites { ok: true, ..Default::default() }; }
            Prerequisites { advice: "Building native mods links them with the system's C compiler. Install one with your package manager (for example `build-essential` on Debian or Ubuntu, `base-devel` on Arch, `gcc` on Fedora), then check again.".into(),
                ok: false, missing: vec!["a C compiler and linker (gcc or clang)".into()], action: None, sandboxed: false }
        }
    }
}

/// The Rust target this computer builds for: the SDK slices it needs are named after it.
pub fn host_target() -> Option<&'static str> {
    let p = Platform::current();
    match (p.os, p.arch) {
        (Os::MacOs, Arch::Aarch64) => Some("aarch64-apple-darwin"),
        (Os::MacOs, Arch::X86_64) => Some("x86_64-apple-darwin"),
        (Os::Linux, Arch::X86_64) => Some("x86_64-unknown-linux-gnu"),
        (Os::Windows, Arch::X86_64) => Some("x86_64-pc-windows-gnu"),
        (Os::Windows, Arch::Aarch64) => Some("aarch64-pc-windows-gnullvm"),
        _ => None,
    }
}

// ---------- consent ----------

/// The native mods (by SHA-256) the person agreed to build and run (`horizon/native/consent.json`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Consent { #[serde(default)] mods: Vec<String> }

fn consent_file(paths: &Paths) -> PathBuf { root(paths).join("consent.json") }

/// Whether the person agreed to build and run every mod of `plan` as it is now.
pub fn consented(paths: &Paths, plan: &Plan) -> bool {
    let c: Consent = std::fs::read(consent_file(paths)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    plan.mods.iter().all(|m| c.mods.contains(&m.sha256))
}

/// Record (or take back) consent for these mods as they are now.
pub fn set_consent(paths: &Paths, sha256s: &[String], yes: bool) -> Result<()> {
    let f = consent_file(paths);
    let mut c: Consent = std::fs::read(&f).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    c.mods.retain(|m| !sha256s.contains(m));
    if yes { c.mods.extend(sha256s.iter().cloned()); }
    crate::paths::ensure_parent(&f).at(&f)?;
    std::fs::write(&f, serde_json::to_vec_pretty(&c).unwrap()).at(&f)
}

// ---------- building ----------

/// How a build is going, for the progress bar and its words.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Progress {
    /// 0 to 1 when known.
    pub fraction: Option<f64>,
    /// "rust", "tools", "compile", "install", "done" or "other".
    pub step: String,
    /// Horizon's own words for it.
    pub label: String,
}

fn progress_of(s: &tool::Step, line: &str) -> Progress {
    let step = match s {
        tool::Step::Rust(_) => "rust",
        tool::Step::Tools(..) | tool::Step::ToolsKept | tool::Step::Checking => "tools",
        tool::Step::Compiling { .. } => "compile",
        tool::Step::Install => "install",
        tool::Step::Done(_) => "done",
        _ => "other",
    };
    Progress { fraction: s.fraction(), step: step.into(), label: line.trim().to_string() }
}

/// Things a build reports while it runs.
pub struct Reporter<'a> {
    pub log: &'a (dyn Fn(String) + Sync),
    pub progress: &'a (dyn Fn(Progress) + Sync),
    /// The build tools' process id (its process group on macOS and Linux), to stop it.
    pub started: &'a (dyn Fn(u32) + Sync),
}

/// Build `plan` (the mods in the instance's game folder `game_dir`) on `build` with Horizon's
/// build tools. The build's resources must be prepared (Horizon checks them). Returns the finished build, also kept in
/// `horizon/native/builds/<key>/`.
pub async fn build(http: &Http, paths: &Paths, build: &BuildRecord, game_dir: &Path, plan: &Plan, r: &Reporter<'_>) -> Result<Built> {
    let started = std::time::Instant::now();
    let pre = prerequisites();
    if !pre.ok { return Err(Error::Other(pre.advice)); }
    std::fs::create_dir_all(root(paths)).at(root(paths))?;
    let logfile = log_path(paths);
    let _ = std::fs::write(&logfile, b"");
    let log = |line: String| {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().append(true).create(true).open(&logfile) { let _ = writeln!(f, "{line}"); }
        (r.log)(line);
    };
    log(format!("Native build of {} on {} ({} mod(s): {})", plan.key, build.title, plan.mods.len(),
        plan.mods.iter().map(|m| m.title.as_str()).collect::<Vec<_>>().join(", ")));
    (r.progress)(Progress { fraction: Some(0.0), step: "tools".into(), label: "Getting Horizon's build tools".into() });
    let t = tool::ensure(http, paths, &log).await?;
    tool::setup(&t, paths).await?;
    // Rust: Horizon's own copy, else the person's exact version laid out as it, else only with their yes.
    let target = host_target().unwrap_or_default();
    let version = super::rust::pinned_version(http, &t).await?;
    let ready = super::rust::prepare(paths, &super::rust::Env::current(), &version, target, &log)?;
    let may_download = matches!(ready, super::rust::Ready::Missing(_));
    match ready {
        super::rust::Ready::Missing(need) if !super::rust::consented(paths, &version) => {
            log(need.sentence());
            return Err(Error::Other(need.error()));
        }
        super::rust::Ready::Missing(_) => log(format!("Horizon's build tools download Rust {version} (you agreed)")),
        super::rust::Ready::Own => log(format!("Rust {version}: Horizon's own copy")),
        super::rust::Ready::Adopted(a) => log(format!("Rust {version}: yours from {} ({}), no download", a.source.path.display(), a.method)),
    }
    let base = tool::install_base(paths, build)?;
    let staged: Vec<(String, PathBuf)> = plan.mods.iter().map(|m| (m.id.clone(), game_dir.join(&m.path))).collect();
    tool::stage_mods(paths, &staged)?;

    // Where the SDK slices come from: Horizon's list host, else GitHub when the list doesn't name
    // ours. The tool learns a build's SDK id from the list host first (it keeps it), so a build
    // it doesn't know yet starts there and goes to GitHub when the slices are missing.
    let mut lacks = false;
    if let Some(commit) = build.commit.as_deref()
        && let Ok(list) = super::lists(paths).refresh(http, super::dist::Kind::Releases).await
        && let Ok(body) = serde_json::from_slice::<super::dist::Releases>(&list.payload) {
            lacks = !tool::list_has_slices(&body, commit, target);
        }
    let known = tool::data_home(paths).join("native").join("sdk").join("versions").join(&base).is_file();
    let mut github = lacks && known;
    let args = tool::native_build_args(&base);
    let (stdout, left_out) = loop {
        log(format!("horizon-launcher {} ({})", args.join(" "), t.version));
        if github { log(format!("Horizon's list doesn't name the {target} mod tools of this build: reading them from {}", tool::GITHUB_SDK_BASE)); }
        let run = run_tool(&t, paths, &args, github.then_some(tool::GITHUB_SDK_BASE), may_download, r, &log).await?;
        if run.status.success() { break (run.stdout, run.left_out); }
        let why = tool::parse_error(&run.tail).unwrap_or_else(|| format!("it ended with {}", run.status));
        #[cfg(unix)]
        if std::os::unix::process::ExitStatusExt::signal(&run.status).is_some() { return Err(Error::Other(CANCELLED.into())); }
        if !github && why.contains("missing SDK assets") { github = true; continue; }
        return Err(Error::Other(format!("The native mods couldn't be built: {why}")));
    };
    // Horizon links libLLVM with a symbolic link its own storage then refuses: a clone instead.
    super::rust::fix_tool_links(&super::rust::dir(paths, &version, target), target);
    let tag = tool::parse_built(&stdout).ok_or_else(|| Error::Other("Horizon's build tools ended without naming the game they built.".into()))?;
    let made = tool::data_home(paths).join("versions").join(&tag);
    let record: serde_json::Value = std::fs::read(made.join("native-mods.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let ids = |k: &str| record.get(k).and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|m| m.get("id").and_then(|i| i.as_str()).or(m.as_str()).map(String::from)).collect::<Vec<_>>()).unwrap_or_default();
    let mods = ids("mods");
    let mut lo = ids("left_out");
    if lo.is_empty() { lo = plan.mods.iter().filter(|m| !mods.contains(&m.id)).map(|m| m.id.clone()).collect(); }

    // The game moves out of the tool's folder: Horizon's own clean-ups never see it again.
    let dest = build_cache(paths, &plan.key);
    let _ = std::fs::remove_dir_all(&dest);
    std::fs::create_dir_all(&dest).at(&dest)?;
    let game = dest.join("game");
    if std::fs::rename(&made, &game).is_err() {
        copy_tree(&made, &game)?;
        let _ = std::fs::remove_dir_all(&made);
    }
    let _ = std::fs::remove_file(game.join(".installed"));
    let api = super::builds::probe(&game.join(super::builds::exe("horizon-client"))).await
        .map_err(|e| Error::Other(format!("The game Horizon built doesn't start: {e}")))?;
    log(format!("The built game answers the Launch API {}", api.get("launch_api").and_then(|v| v.as_str()).unwrap_or("?")));
    let b = Built { key: plan.key.clone(), base: build.id.clone(), tag, mods, left_out: lo, secs: started.elapsed().as_secs(), tool: t.version.clone(), built: chrono::Utc::now() };
    let f = dest.join("build.json");
    std::fs::write(&f, serde_json::to_vec_pretty(&b).unwrap()).at(&f)?;
    for l in &left_out { log(l.clone()); }
    log(format!("Built in {} s: {}", b.secs, game.display()));
    (r.progress)(Progress { fraction: Some(1.0), step: "done".into(), label: format!("Built in {} s", b.secs) });
    Ok(b)
}

struct Run { status: std::process::ExitStatus, stdout: String, tail: Vec<String>, left_out: Vec<String> }

/// One run of the build tools, its standard error read line by line as progress.
/// `may_download`: the person agreed to Horizon downloading Rust; without it, a Rust download stops the build.
async fn run_tool(t: &tool::Tool, paths: &Paths, args: &[String], sdk_base: Option<&str>, may_download: bool, r: &Reporter<'_>, log: &(dyn Fn(String) + Sync)) -> Result<Run> {
    let mut cmd = tool::command(t, paths);
    cmd.args(args).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    if let Some(b) = sdk_base { cmd.env("HORIZON_SDK_BASE", b); }
    // Its own process group, so stopping it stops cargo and rustc too.
    #[cfg(unix)]
    cmd.process_group(0);
    let mut child = cmd.spawn().map_err(|e| Error::Other(format!("Horizon's build tools couldn't be started: {e}")))?;
    if let Some(pid) = child.id() { (r.started)(pid); }
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let out_task = tokio::spawn(async move {
        use tokio::io::AsyncReadExt;
        let mut s = String::new();
        if let Some(mut o) = stdout { let _ = o.read_to_string(&mut s).await; }
        s
    });
    let mut tail: Vec<String> = vec![];
    let mut left_out = vec![];
    if let Some(err) = stderr {
        use tokio::io::AsyncBufReadExt;
        let mut lines = tokio::io::BufReader::new(err).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            // Cargo's progress bar redraws with carriage returns: each piece is one thing it says.
            for piece in line.split('\r').map(str::trim).filter(|p| !p.is_empty()) {
                let step = tool::parse_step(piece);
                if let tool::Step::LeftOut(s) = &step { left_out.push(s.clone()); }
                if matches!(step, tool::Step::Rust(_)) && !may_download {
                    if let Some(pid) = child.id() { stop(pid); }
                    let _ = child.wait().await;
                    return Err(Error::Other("Horizon's build tools started downloading Rust without your yes, so the build was stopped.".into()));
                }
                if !matches!(step, tool::Step::Other(_)) { (r.progress)(progress_of(&step, piece)); }
                log(piece.to_string());
                tail.push(piece.to_string());
                if tail.len() > 200 { tail.remove(0); }
            }
        }
    }
    let status = child.wait().await.map_err(|e| Error::Other(format!("Horizon's build tools stopped unexpectedly: {e}")))?;
    let stdout = out_task.await.unwrap_or_default();
    for l in stdout.lines().filter(|l| !l.trim().is_empty()) { log(l.to_string()); }
    Ok(Run { status, stdout, tail, left_out })
}

/// The error a stopped build ends with.
pub const CANCELLED: &str = "The build was stopped.";

fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    std::fs::create_dir_all(to).at(to)?;
    for e in std::fs::read_dir(from).at(from)?.flatten() {
        let (s, d) = (e.path(), to.join(e.file_name()));
        if e.file_type().at(&s)?.is_dir() { copy_tree(&s, &d)?; } else { std::fs::copy(&s, &d).at(&d)?; }
    }
    Ok(())
}

/// Stop a build started with [`build`]: its whole process tree.
pub fn stop(pid: u32) {
    #[cfg(unix)]
    {
        let _ = std::process::Command::new("kill").arg("-TERM").arg(format!("-{pid}")).status();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(3));
            let _ = std::process::Command::new("kill").arg("-KILL").arg(format!("-{pid}")).status();
        });
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new("taskkill").creation_flags(crate::platform::CREATE_NO_WINDOW).args(["/T", "/F", "/PID", &pid.to_string()]).status();
    }
}

/// Remove finished builds no instance needs now (`keep`: the keys still planned).
pub fn prune(paths: &Paths, keep: &[String]) -> usize {
    let mut n = 0;
    for b in all_built(paths) {
        if !keep.contains(&b.key) && std::fs::remove_dir_all(build_cache(paths, &b.key)).is_ok() { n += 1; }
    }
    n
}

/// Disk used by native builds, Horizon's build tools and what they made ([`super::rust::storage`]'s total).
pub fn disk_use(paths: &Paths) -> u64 { super::rust::storage(paths).total }

#[cfg(test)]
mod tests {
    use super::*;

    fn m(id: &str, horizon: &str, sha: &str) -> NativeMod {
        NativeMod { id: id.into(), title: id.to_uppercase(), path: format!("horizon-native-mods/{id}.hmod"), horizon: horizon.into(), mixins: "m".repeat(40), sha256: sha.into() }
    }

    #[test]
    fn plans_are_keyed_by_build_and_mod_files() {
        let a = "a".repeat(40);
        assert_eq!(plan_mods(vec![], "nightly-2026-11-22-f1bb66f", |_| false), None);
        let p = plan_mods(vec![m("one", &a, "2"), m("two", &a, "1")], "nightly-2026-11-22-f1bb66f", |_| true).unwrap();
        assert!(p.cached);
        // The key doesn't depend on the order of the mods, but on every file and the build.
        assert_eq!(p.key, cache_key("nightly-2026-11-22-f1bb66f", &["1".into(), "2".into()]));
        assert_ne!(p.key, cache_key("nightly-2026-11-22-f1bb66f", &["1".into(), "3".into()]));
        assert_ne!(p.key, cache_key("nightly-2026-11-20-0a875da", &["1".into(), "2".into()]));
        // Mods pinned to another build are planned too: Horizon decides whether they fit.
        let p = plan_mods(vec![m("one", &"b".repeat(40), "1")], "nightly-2026-11-22-f1bb66f", |_| false).unwrap();
        assert!(!p.cached && p.base == "nightly-2026-11-22-f1bb66f");
    }

    #[test]
    fn consent_is_per_mod_file() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path());
        let p = plan_mods(vec![m("one", "x", "s1"), m("two", "x", "s2")], "b", |_| false).unwrap();
        assert!(!consented(&paths, &p));
        set_consent(&paths, &["s1".into(), "s2".into()], true).unwrap();
        assert!(consented(&paths, &p));
        // A changed file asks again.
        let p2 = plan_mods(vec![m("one", "x", "s1"), m("two", "x", "s3")], "b", |_| false).unwrap();
        assert!(!consented(&paths, &p2));
        set_consent(&paths, &["s1".into()], false).unwrap();
        assert!(!consented(&paths, &p));
    }

    #[test]
    fn finished_builds_are_found_and_pruned() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path());
        for key in ["k1", "k2"] {
            let game = build_cache(&paths, key).join("game");
            std::fs::create_dir_all(&game).unwrap();
            std::fs::write(game.join(super::super::builds::exe("horizon-client")), b"x").unwrap();
            let b = Built { key: key.into(), base: "b".into(), tag: format!("native-f1bb66f-{key}"), mods: vec!["m".into()], left_out: vec![], secs: 3, tool: "0.2.109".into(), built: chrono::Utc::now() };
            std::fs::write(build_cache(&paths, key).join("build.json"), serde_json::to_vec(&b).unwrap()).unwrap();
        }
        // A folder without its game isn't a build.
        std::fs::create_dir_all(build_cache(&paths, "k3")).unwrap();
        assert!(built(&paths, "k1").is_some() && built(&paths, "k3").is_none());
        assert_eq!(all_built(&paths).len(), 2);
        assert_eq!(prune(&paths, &["k2".into()]), 1);
        assert!(built(&paths, "k1").is_none() && built(&paths, "k2").is_some());
    }

    #[test]
    fn old_native_mods_move_to_their_folder() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path());
        let inst = Instance::new(&paths, "H", "26.3", crate::instance::Loader { kind: crate::instance::LoaderKind::Horizon, version: Some("b".into()) });
        inst.save(&paths).unwrap();
        let game = inst.game_dir(&paths);
        std::fs::create_dir_all(game.join("horizon-mods")).unwrap();
        for (name, toml) in [("nat.hmod", "id = \"nat\"\n[native]\ngame = \"26.3\"\nhorizon = \"aa\"\nmixins = \"bb\"\n"), ("content.hmod", "id = \"content\"\n")] {
            let mut z = zip::ZipWriter::new(std::fs::File::create(game.join("horizon-mods").join(name)).unwrap());
            z.start_file("horizon-mod.toml", zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(toml.as_bytes()).unwrap();
            z.finish().unwrap();
        }
        let item = |path: &str| crate::content::Installed { source: crate::content::Source::Horizon, project_id: "nat".into(), version_id: "1".into(), version_name: "1".into(),
            title: "Nat".into(), kind: crate::content::Kind::Mod, path: path.into(), dependency: false, locked: false, icon: None, requires: vec![], over_pack: false };
        Manifest { items: vec![item("horizon-mods/nat.hmod")] }.save(&paths, &inst).unwrap();
        assert_eq!(migrate(&paths, &inst), 1);
        assert!(game.join("horizon-native-mods/nat.hmod").is_file() && game.join("horizon-mods/content.hmod").is_file());
        assert_eq!(Manifest::load(&paths, &inst).items[0].path, "horizon-native-mods/nat.hmod");
        let mods = enabled_mods(&paths, &inst);
        assert_eq!(mods.iter().map(|m| (m.id.as_str(), m.title.as_str())).collect::<Vec<_>>(), [("nat", "Nat")]);
        assert_eq!(migrate(&paths, &inst), 0);
    }
}
