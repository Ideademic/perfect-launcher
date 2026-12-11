//! Native mods: Rust source in a `.hmod` (`[native]` in its horizon-mod.toml) that
//! Horizon runs only once it is compiled against the exact Horizon build it pins
//! (docs/modding/src/how-to/native-mods/04-what-the-launcher-does.md). The game
//! itself is never rebuilt: each mod compiles to a library linked against the
//! prebuilt game of that build, from the build's published mod SDK
//! (`sdk-<commit>`, signed like the builds), with a Rust toolchain the launcher
//! keeps in its own data folder.
//!
//! This module plans a build (which mods, which pin, conflicts), keys and finds
//! cached builds, checks the computer can build at all (the SDK has a kit for
//! this platform, a linker is installed), and keeps the toolchain:
//! `horizon/native/rust/` holds RUSTUP_HOME and CARGO_HOME, installed by
//! rustup-init with `--no-modify-path` only after the person agreed.

use super::builds::BuildRecord;
use crate::content::{is_disabled, Manifest};
use crate::http::Http;
use crate::instance::Instance;
use crate::paths::Paths;
use crate::platform::{Arch, Os, Platform};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub fn root(paths: &Paths) -> PathBuf { super::root(paths).join("native") }
pub fn rust_home(paths: &Paths) -> PathBuf { root(paths).join("rust") }
pub fn build_cache(paths: &Paths, key: &str) -> PathBuf { root(paths).join("builds").join(key) }

/// One enabled native mod of an instance.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct NativeMod {
    pub id: String,
    pub title: String,
    /// Content path ("horizon-mods/<id>.hmod").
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
    /// The Horizon commit every mod pins.
    pub horizon: String,
    pub mixins: String,
    /// The cache key: (Horizon commit, mixins commit, sorted mod SHA-256s).
    pub key: String,
    /// A build with this key is ready.
    pub cached: bool,
    /// The instance's game build is the one the mods pin.
    pub matches_build: bool,
}

/// Why a set of native mods can't be built together, as one sentence.
#[derive(Debug, Clone, PartialEq)]
pub enum Refusal {
    /// Mods pin different Horizon builds: grouped by commit (short) → mod titles.
    Conflict(Vec<(String, Vec<String>)>),
    /// The mods pin a build other than the instance's.
    OtherBuild { pinned: String, build: String },
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refusal::Conflict(groups) => {
                let parts: Vec<String> = groups.iter().map(|(c, m)| format!("{} ({})", m.join(", "), &c[..c.len().min(7)])).collect();
                write!(f, "These native mods are made for different Horizon builds, and a game can only be built for one: {}. Turn off the ones that don't match.", parts.join("; "))
            }
            Refusal::OtherBuild { pinned, build } => write!(f, "These native mods are made for Horizon build {}, but this instance plays {}. Pick that build in the instance's settings, or turn the native mods off.",
                &pinned[..pinned.len().min(7)], super::build_label(build)),
        }
    }
}

/// The cache key of a native build.
pub fn cache_key(horizon: &str, mixins: &str, sha256s: &[String]) -> String {
    let mut s: Vec<&str> = sha256s.iter().map(String::as_str).collect();
    s.sort_unstable();
    s.dedup();
    let text = format!("{horizon}\n{mixins}\n{}", s.join("\n"));
    super::dist::sha256_hex(text.as_bytes())[..32].to_string()
}

/// Group enabled native mods by the commit they pin; refuse a mix.
pub fn plan_mods(mods: Vec<NativeMod>, build_commit: Option<&str>, build_id: &str, cached: impl Fn(&str) -> bool) -> std::result::Result<Option<Plan>, Refusal> {
    if mods.is_empty() { return Ok(None); }
    let mut groups: Vec<(String, Vec<String>)> = vec![];
    for m in &mods {
        match groups.iter_mut().find(|(c, _)| *c == m.horizon) { Some((_, v)) => v.push(m.title.clone()), None => groups.push((m.horizon.clone(), vec![m.title.clone()])) }
    }
    if groups.len() > 1 { return Err(Refusal::Conflict(groups)); }
    let horizon = mods[0].horizon.clone();
    let mixins = mods[0].mixins.clone();
    let matches_build = build_commit.is_some_and(|c| !c.is_empty() && (horizon.starts_with(c) || c.starts_with(&horizon)));
    if !matches_build { return Err(Refusal::OtherBuild { pinned: horizon, build: build_id.to_string() }); }
    let key = cache_key(&horizon, &mixins, &mods.iter().map(|m| m.sha256.clone()).collect::<Vec<_>>());
    Ok(Some(Plan { cached: cached(&key), mods, horizon, mixins, key, matches_build }))
}

/// The instance's enabled native mods (read from their files).
pub fn enabled_mods(paths: &Paths, inst: &Instance) -> Vec<NativeMod> {
    let game = inst.game_dir(paths);
    let manifest = Manifest::load(paths, inst);
    let Ok(rd) = std::fs::read_dir(game.join(super::hmod::MODS_DIR)) else { return vec![] };
    let mut out: Vec<NativeMod> = rd.flatten().filter_map(|e| {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".hmod") || is_disabled(&name) { return None; }
        let m = super::hmod::read_manifest(&e.path()).ok()?;
        let n = m.native.clone()?;
        let path = format!("{}/{name}", super::hmod::MODS_DIR);
        let title = manifest.items.iter().find(|i| i.path == path).map(|i| i.title.clone()).unwrap_or_else(|| if m.name.is_empty() { m.id.clone() } else { m.name.clone() });
        Some(NativeMod { id: m.id, title, path, horizon: n.horizon, mixins: n.mixins, sha256: super::dist::sha256_file(&e.path()).ok()? })
    }).collect();
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// Plan the instance's native build against its game build.
pub fn plan(paths: &Paths, inst: &Instance, build: &BuildRecord) -> std::result::Result<Option<Plan>, Refusal> {
    plan_mods(enabled_mods(paths, inst), build.commit.as_deref(), &build.id, |k| build_cache(paths, k).join("ready").is_file())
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

/// Check the tools a build needs besides Rust itself.
pub fn prerequisites() -> Prerequisites {
    if std::env::var_os("FLATPAK_ID").is_some() || std::path::Path::new("/.flatpak-info").exists() {
        return Prerequisites { ok: false, missing: vec!["a compiler".into()], sandboxed: true, action: None,
            advice: "The Flatpak version of Perfect Launcher runs in a sandbox without a compiler, so it can't build native mods. Use the AppImage or .deb to build them, or turn native mods off.".into() };
    }
    match Platform::current().os {
        Os::MacOs => {
            let ok = std::process::Command::new("/usr/bin/xcode-select").arg("-p").output().is_ok_and(|o| o.status.success())
                && std::path::Path::new("/usr/bin/cc").exists();
            if ok { return Prerequisites { ok: true, ..Default::default() }; }
            Prerequisites { ok: false, missing: vec!["Xcode Command Line Tools".into()], action: Some("xcode-select".into()), sandboxed: false,
                advice: "Building native mods needs Apple's Xcode Command Line Tools (a free download from Apple). Install them, then try again.".into() }
        }
        Os::Windows => {
            // Horizon's Windows builds link with MinGW-w64's GCC (the x86_64-pc-windows-gnu target).
            if on_path("x86_64-w64-mingw32-gcc") || on_path("gcc") { return Prerequisites { ok: true, ..Default::default() }; }
            Prerequisites { ok: false, missing: vec!["MinGW-w64 (GCC)".into()], action: None, sandboxed: false,
                advice: "Horizon's Windows games are built with MinGW-w64's GCC. Install it (for example from https://winlibs.com) and add its bin folder to PATH, then try again.".into() }
        }
        Os::Linux => {
            let mut missing = vec![];
            if !on_path("cc") && !on_path("gcc") && !on_path("clang") { missing.push("a C compiler and linker (gcc or clang)".to_string()); }
            if !on_path("pkg-config") { missing.push("pkg-config".to_string()); }
            if missing.is_empty() { return Prerequisites { ok: true, ..Default::default() }; }
            Prerequisites { advice: format!("Building native mods needs {}. Install them with your package manager (for example `build-essential pkg-config` on Debian or Ubuntu), then try again.", missing.join(" and ")),
                ok: false, missing, action: None, sandboxed: false }
        }
    }
}

/// The Rust target this computer builds for: the SDK must have a kit for it.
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

/// A build's mod SDK (`sdk.json` of release `sdk-<commit>`), the parts read here.
#[derive(Debug, Clone, Deserialize, Default)]
pub struct Sdk {
    #[serde(default)]
    pub toolchain: SdkToolchain,
    #[serde(default)]
    pub assets: std::collections::BTreeMap<String, SdkAsset>,
}
#[derive(Debug, Clone, Deserialize, Default)]
pub struct SdkToolchain { #[serde(default)] pub rust: String }
#[derive(Debug, Clone, Deserialize, Default)]
pub struct SdkAsset { pub sha256: String, pub size: u64, #[serde(default)] pub kind: String, #[serde(default)] pub target: Option<String>, #[serde(default)] pub side: Option<String> }

impl Sdk {
    /// The client slices (runtime, api) this computer's target has.
    pub fn slices_for(&self, target: &str) -> Vec<(&String, &SdkAsset)> {
        self.assets.iter().filter(|(_, a)| a.target.as_deref() == Some(target) && a.side.as_deref().unwrap_or("client") == "client" && matches!(a.kind.as_str(), "runtime" | "api")).collect()
    }
}

/// The SDK of Horizon commit `commit`: `sdk.json` of its `sdk-<commit>` release, checked against the signed releases list.
pub async fn sdk(http: &Http, paths: &Paths, commit: &str) -> Result<Sdk> {
    let list = super::lists(paths).refresh(http, super::dist::Kind::Releases).await?;
    let body: super::dist::Releases = serde_json::from_slice(&list.payload).map_err(|e| Error::Other(e.to_string()))?;
    let tag = format!("sdk-{commit}");
    let t = body.tags.iter().find(|t| t.tag == tag || (commit.len() < 40 && t.tag.starts_with(&tag)))
        .ok_or_else(|| Error::Other(format!("Horizon hasn't published the mod-building kit for build {} (or no longer offers it), so its native mods can't be built.", &commit[..commit.len().min(7)])))?;
    let file = t.files.iter().find(|f| f.name == "sdk.json").ok_or_else(|| Error::Other("Horizon's mod-building kit has no sdk.json.".into()))?;
    let url = super::dist::fill(&body.bases()[0], &t.tag, "sdk.json");
    let bytes = super::dist::fetch_capped(http, &url, 1 << 20).await?;
    if super::dist::sha256_hex(&bytes) != file.sha256 { return Err(Error::Other("Horizon's mod-building kit doesn't match its signed list.".into())); }
    serde_json::from_slice(&bytes).map_err(|e| Error::Other(format!("Horizon's mod-building kit doesn't read: {e}")))
}

// ---------- the Rust toolchain ----------

/// Whether the person agreed to download a Rust toolchain (`horizon/native/consent`).
pub fn consented(paths: &Paths) -> bool { root(paths).join("consent").is_file() }
pub fn set_consent(paths: &Paths, yes: bool) -> Result<()> {
    let f = root(paths).join("consent");
    if yes { std::fs::create_dir_all(root(paths)).map_err(|e| Error::Other(e.to_string()))?; std::fs::write(&f, b"yes").map_err(|e| Error::Other(e.to_string())) }
    else { let _ = std::fs::remove_file(f); Ok(()) }
}

fn rustc_path(paths: &Paths, version: &str) -> Option<PathBuf> {
    let home = rust_home(paths).join("rustup").join("toolchains");
    let rd = std::fs::read_dir(&home).ok()?;
    rd.flatten().map(|e| e.path()).find(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(&format!("{version}-"))))
        .map(|p| p.join("bin").join(if cfg!(windows) { "rustc.exe" } else { "rustc" })).filter(|p| p.is_file())
}

/// The toolchain `version` is installed in the launcher's own folder.
pub fn toolchain_installed(paths: &Paths, version: &str) -> bool { rustc_path(paths, version).is_some() }

/// Install Rust `version` with rustup-init into `horizon/native/rust/` (never touching PATH or the person's own Rust).
pub async fn install_toolchain(http: &Http, paths: &Paths, version: &str, log: impl Fn(String)) -> Result<()> {
    if toolchain_installed(paths, version) { return Ok(()); }
    let target = host_target().ok_or_else(|| Error::Other("Rust isn't available for this kind of computer.".into()))?;
    // rustup itself runs natively; Windows builds use the GNU toolchain Horizon's SDK is made with.
    let rustup_host = if target.ends_with("windows-gnu") { "x86_64-pc-windows-msvc" } else if target.ends_with("gnullvm") { "aarch64-pc-windows-msvc" } else { target };
    let exe = if cfg!(windows) { "rustup-init.exe" } else { "rustup-init" };
    let url = format!("https://static.rust-lang.org/rustup/dist/{rustup_host}/{exe}");
    let sha = String::from_utf8_lossy(&http.get_bytes(&format!("{url}.sha256")).await?).split_whitespace().next().unwrap_or_default().to_string();
    let home = rust_home(paths);
    let init = home.join(exe);
    let _ = std::fs::remove_file(&init);
    let mut job = crate::download::Job::new(url, init.clone()).sha256(Some(sha));
    job.executable = true;
    log("Downloading rustup-init from static.rust-lang.org".into());
    crate::download::download_all(http, vec![job], 1, None).await?;
    log(format!("Installing Rust {version} into {}", home.display()));
    let mut cmd = super::builds::command(&init);
    cmd.env("RUSTUP_HOME", home.join("rustup")).env("CARGO_HOME", home.join("cargo"))
        .args(["-y", "--no-modify-path", "--profile", "minimal", "--default-toolchain", version, "--default-host", target]);
    let out = cmd.output().await.map_err(|e| Error::Other(format!("rustup-init couldn't be started: {e}")))?;
    for l in String::from_utf8_lossy(&out.stderr).lines() { log(l.to_string()); }
    if !out.status.success() || !toolchain_installed(paths, version) {
        return Err(Error::Other(format!("Rust {version} couldn't be installed. The build log has rustup's own words.")));
    }
    Ok(())
}

/// Build a planned set of native mods. Checks everything a build needs, in the order that
/// costs least to find out: the build's mod-building kit (SDK) for this computer, then the
/// tools; the Rust toolchain is only downloaded once compiling can follow.
///
/// Compiling itself (Horizon's "API route": each mod as a library against the SDK's prebuilt
/// game, its entry generated from the SDK's template) isn't in this version yet, so after the
/// checks this says so instead of downloading hundreds of megabytes for nothing.
pub async fn build(http: &Http, paths: &Paths, build: &BuildRecord, plan: &Plan, log: &(dyn Fn(String) + Sync), progress: &(dyn Fn(u64, u64) + Sync)) -> Result<()> {
    progress(0, 0);
    log(format!("Native build for {} with {} mod(s): {}", build.title, plan.mods.len(), plan.mods.iter().map(|m| m.title.as_str()).collect::<Vec<_>>().join(", ")));
    let target = host_target().ok_or_else(|| Error::Other("Horizon's native mods can't be built on this kind of computer.".into()))?;
    let sdk = sdk(http, paths, &plan.horizon).await?;
    if sdk.slices_for(target).len() < 2 {
        let platform = super::builds::platform_name();
        return Err(Error::Other(format!("Horizon doesn't publish its mod-building kit for {platform} for {}, so native mods can't be built on this computer. Turn them off to play.", build.title)));
    }
    log(format!("Horizon's kit for {target} needs Rust {}", sdk.toolchain.rust));
    let pre = prerequisites();
    if !pre.ok { return Err(Error::Other(pre.advice)); }
    Err(Error::Other("Perfect Launcher can't compile Horizon native mods yet: this version checks that a build is possible, but doesn't build it. Turn the native mods off to play this instance; content mods, shaders and packs work.".into()))
}

/// Disk used by native builds and the toolchain, in bytes.
pub fn disk_use(paths: &Paths) -> u64 {
    fn size(p: &std::path::Path) -> u64 {
        let Ok(m) = std::fs::symlink_metadata(p) else { return 0 };
        if m.is_dir() { std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| size(&e.path())).sum() } else { m.len() }
    }
    size(&root(paths))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(id: &str, horizon: &str, sha: &str) -> NativeMod {
        NativeMod { id: id.into(), title: id.to_uppercase(), path: format!("horizon-mods/{id}.hmod"), horizon: horizon.into(), mixins: "m".repeat(40), sha256: sha.into() }
    }

    #[test]
    fn plans_one_pin_and_refuses_mixes() {
        let a = "a".repeat(40);
        let b = "b".repeat(40);
        assert_eq!(plan_mods(vec![], Some(&a), "x", |_| false), Ok(None));
        let p = plan_mods(vec![m("one", &a, "2"), m("two", &a, "1")], Some(&a[..7]), "x", |_| true).unwrap().unwrap();
        assert!(p.cached && p.matches_build);
        // The key doesn't depend on the order of the mods.
        assert_eq!(p.key, cache_key(&a, &"m".repeat(40), &["1".into(), "2".into()]));
        assert_ne!(p.key, cache_key(&a, &"m".repeat(40), &["1".into(), "3".into()]));
        let Err(Refusal::Conflict(g)) = plan_mods(vec![m("one", &a, "1"), m("two", &b, "2")], Some(&a), "x", |_| false) else { panic!() };
        assert_eq!(g.len(), 2);
        let e = plan_mods(vec![m("one", &b, "1")], Some(&a), "nightly-2026-11-22-aaaaaaa", |_| false).unwrap_err();
        assert!(matches!(e, Refusal::OtherBuild { .. }));
        assert!(e.to_string().contains("Nightly 2026-11-22"));
    }

    #[test]
    fn sdk_slices_for_this_target() {
        let s: Sdk = serde_json::from_value(serde_json::json!({
            "toolchain": {"rust": "1.99.1"},
            "assets": {
                "api-aarch64-apple-darwin.tar.xz": {"sha256": "a", "size": 1, "kind": "api", "target": "aarch64-apple-darwin", "side": "client"},
                "runtime-aarch64-apple-darwin.tar.xz": {"sha256": "b", "size": 1, "kind": "runtime", "target": "aarch64-apple-darwin", "side": "client"},
                "engine-aarch64-apple-darwin.tar.xz": {"sha256": "c", "size": 1, "kind": "engine", "target": "aarch64-apple-darwin", "side": "client"},
                "api-x86_64-unknown-linux-gnu-server.tar.xz": {"sha256": "d", "size": 1, "kind": "api", "target": "x86_64-unknown-linux-gnu", "side": "server"}
            }
        })).unwrap();
        assert_eq!(s.slices_for("aarch64-apple-darwin").len(), 2);
        assert!(s.slices_for("x86_64-unknown-linux-gnu").is_empty());
        assert_eq!(s.toolchain.rust, "1.99.1");
    }
}
