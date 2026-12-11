//! The Rust native mods compile with. Horizon's build tools ([`super::tool`]) never look at the
//! person's Rust: they download their own pinned release (`tools/ci/rust-version` in Horizon's
//! repository at the tool's tag; native mods link against SDK libraries prebuilt with exactly
//! that rustc, so no other version works, E0514) into `hl-data/rust/<version>-<target>/` and
//! take it as installed once its `.installed` marker (holding the version) is there.
//!
//! Perfect Launcher decides before every build, so the tool never downloads Rust on its own:
//!
//! 1. Horizon's own copy is complete: use it.
//! 2. On macOS and Linux, a Rust of exactly that version is installed (rustup, Homebrew, the
//!    system, `rustc` on PATH): lay it out as Horizon's copy without a download and without
//!    writing into the person's toolchain. Horizon's storage refuses links in its folders, so
//!    the files are APFS clones (`cp -c`) on macOS, reflinks or hard links on Linux (a plain copy
//!    when the toolchain is on another volume). Where it came from is kept in
//!    `horizon/rust-source.json`; the copy is made again when that toolchain changes, and
//!    removed when it's gone. Windows needs Horizon's GNU target and MinGW, so it always downloads.
//! 3. Otherwise the build stops with `NEEDS_RUST:<json>` ([`Need`]) until the person agrees to the
//!    download ([`set_consent`]); only then does `native-build` run and fetch it.
//!
//! There is one copy for every instance and build. [`remove_all`] deletes everything of Horizon's
//! build tools that Perfect Launcher made, never the person's own Rust.

use super::tool;
use crate::error::IoCtx;
use crate::http::Http;
use crate::paths::Paths;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The structured error asking for consent: `NEEDS_RUST:` + [`Need`] as JSON.
pub const NEEDS_RUST: &str = "NEEDS_RUST:";

/// Horizon's pinned Rust components, from `launcher/src/rust_toolchain.rs` at `launcher@0.2.109`
/// (Rust 1.99.1, dist 2026-10-15): compressed bytes per target, MinGW/LLVM-MinGW included on
/// Windows. Close enough for "about" figures when Horizon pins another release.
const DOWNLOAD_BYTES: [(&str, u64); 5] = [
    ("aarch64-apple-darwin", 85_305_190 + 13_082_476 + 48_506_029),
    ("x86_64-apple-darwin", 104_855_037 + 13_439_668 + 48_891_033),
    ("x86_64-unknown-linux-gnu", 141_445_153 + 14_520_879 + 50_361_623),
    ("x86_64-pc-windows-gnu", 161_274_138 + 18_659_998 + 44_957_351 + 9_594_887 + 277_203_392),
    ("aarch64-pc-windows-gnullvm", 140_086_017 + 14_008_619 + 45_343_615 + 870_178 + 186_164_073),
];
/// Unpacked size, where measured: Horizon's Rust 1.99.1 for aarch64-apple-darwin is
/// 464,816,517 bytes in files (2026-12-11).
const DISK_BYTES: [(&str, u64); 1] = [("aarch64-apple-darwin", 464_816_517)];

pub fn root(paths: &Paths) -> PathBuf { tool::data_home(paths).join("rust") }
pub fn dir(paths: &Paths, version: &str, target: &str) -> PathBuf { root(paths).join(format!("{version}-{target}")) }
fn record_file(paths: &Paths) -> PathBuf { super::root(paths).join("rust-source.json") }
const COMPLETE: &str = ".installed";

/// A Rust found on this computer.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Found {
    /// "1.99.1" (or "1.100.0-nightly").
    pub version: String,
    /// "rustup", "homebrew", "system" or "other".
    pub origin: String,
    /// Its sysroot.
    pub path: PathBuf,
}

/// What asking for Rust tells the person: the version, its size, and the Rusts found that can't be used.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Need {
    pub version: String,
    pub target: String,
    pub download_bytes: u64,
    /// Measured unpacked size, when known for this computer.
    pub disk_bytes: Option<u64>,
    /// The download includes Horizon's MinGW C compiler (Windows).
    pub mingw: bool,
    /// Other Rust versions installed here.
    pub found: Vec<Found>,
}

impl Need {
    pub fn new(version: &str, target: &str, found: Vec<Found>) -> Need {
        let get = |t: &[(&str, u64)]| t.iter().find(|(x, _)| *x == target).map(|(_, b)| *b);
        Need { version: version.into(), target: target.into(), download_bytes: get(&DOWNLOAD_BYTES).unwrap_or(150_000_000),
            disk_bytes: get(&DISK_BYTES), mingw: target.contains("windows"), found }
    }
    /// The error string the UI turns into the consent step.
    pub fn error(&self) -> String { format!("{NEEDS_RUST}{}", serde_json::to_string(self).unwrap_or_default()) }
    /// The same as a sentence (for logs and the smoke test).
    pub fn sentence(&self) -> String {
        let mb = |b: u64| (b as f64 / 1e6).round() as u64;
        let size = match (self.disk_bytes, self.mingw) {
            (_, true) => format!("about {} MB to download, with the MinGW C compiler Windows needs", mb(self.download_bytes)),
            (Some(d), _) => format!("about {} MB to download, {} MB on disk", mb(self.download_bytes), mb(d)),
            (None, _) => format!("about {} MB to download", mb(self.download_bytes)),
        };
        let mut s = format!("Building native mods needs Rust {} ({size}).", self.version);
        if !self.found.is_empty() {
            let list: Vec<String> = self.found.iter().map(|f| format!("Rust {} (from {})", f.version, f.origin)).collect();
            s.push_str(&format!(" Your {} can't build them: Horizon's mods must be compiled with exactly {}.", list.join(", "), self.version));
        }
        s
    }
}

// ---------- the pinned version ----------

/// The Rust release Horizon's build tools `t` pin, read once from Horizon's repository at the
/// tool's tag and kept beside the tool (`rust-version`).
pub async fn pinned_version(http: &Http, t: &tool::Tool) -> Result<String> {
    let kept = t.path.with_file_name("rust-version");
    if let Ok(v) = std::fs::read_to_string(&kept) && valid_version(v.trim()) { return Ok(v.trim().to_string()); }
    let url = format!("https://raw.githubusercontent.com/horizon-rust/horizon/launcher%40{}/tools/ci/rust-version", t.version);
    let body = http.get_bytes(&url).await
        .map_err(|e| Error::Other(format!("Perfect Launcher couldn't learn which Rust Horizon's build tools need ({e}). Check your connection and try again.")))?;
    let v = String::from_utf8_lossy(&body).trim().to_string();
    if !valid_version(&v) { return Err(Error::Other(format!("Horizon's build tools name a Rust version Perfect Launcher doesn't understand ({v:?})."))); }
    std::fs::write(&kept, &v).at(&kept)?;
    Ok(v)
}

/// "1.99.1": three dot-separated numbers.
pub fn valid_version(v: &str) -> bool {
    let parts: Vec<&str> = v.split('.').collect();
    parts.len() == 3 && parts.iter().all(|p| !p.is_empty() && p.len() <= 4 && p.chars().all(|c| c.is_ascii_digit()))
}

/// The version in `rustc --version`'s output ("rustc 1.99.1 (5f9a3b4c1 2026-10-15)" → "1.99.1").
pub fn parse_version(out: &str) -> Option<String> {
    let rest = out.trim().strip_prefix("rustc ")?;
    let v = rest.split_whitespace().next()?;
    (!v.is_empty()).then(|| v.to_string())
}

// ---------- finding the person's Rust ----------

/// Where to look: the parts of the environment that name a Rust.
#[derive(Debug, Clone, Default)]
pub struct Env {
    pub home: Option<PathBuf>,
    pub path: Option<OsString>,
    pub rustup_home: Option<PathBuf>,
    pub cargo_home: Option<PathBuf>,
    /// Also look in Homebrew's and the system's folders (off in tests).
    pub system: bool,
}

impl Env {
    pub fn current() -> Env {
        let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
        Env { home: var("HOME").or_else(|| var("USERPROFILE")), path: std::env::var_os("PATH"), rustup_home: var("RUSTUP_HOME"), cargo_home: var("CARGO_HOME"), system: true }
    }
    fn rustup_home(&self) -> Option<PathBuf> { self.rustup_home.clone().or_else(|| self.home.as_ref().map(|h| h.join(".rustup"))) }
    fn cargo_home(&self) -> Option<PathBuf> { self.cargo_home.clone().or_else(|| self.home.as_ref().map(|h| h.join(".cargo"))) }
}

/// Where a sysroot came from, by its path.
pub fn origin_of(sysroot: &Path, env: &Env) -> &'static str {
    let s = sysroot.to_string_lossy().replace('\\', "/");
    if env.rustup_home().is_some_and(|r| sysroot.starts_with(&r) || std::fs::canonicalize(&r).is_ok_and(|r| sysroot.starts_with(r))) || s.contains("/.rustup/toolchains/") || s.contains("/rustup/toolchains/") { return "rustup"; }
    if s.contains("/Cellar/") || s.starts_with("/opt/homebrew/") || s.contains("/linuxbrew/") || s.starts_with("/usr/local/opt/") { return "homebrew"; }
    if s == "/usr" || s == "/usr/local" || s.starts_with("/usr/lib/rust") { return "system"; }
    "other"
}

/// One place a Rust may be: a sysroot, or a `rustc` to ask for its sysroot.
#[derive(Debug, Clone, PartialEq)]
pub enum Candidate { Sysroot(PathBuf), Rustc(PathBuf) }

/// Every place to look, best first: rustup's toolchains of exactly `version`, Homebrew,
/// `rustc` on PATH, Cargo's `rustc`, then every other rustup toolchain and system Rust (to
/// say which versions are there).
pub fn candidates(env: &Env, version: &str, target: &str) -> Vec<Candidate> {
    let mut out = vec![];
    if let Some(r) = env.rustup_home() {
        let t = r.join("toolchains");
        out.push(Candidate::Sysroot(t.join(format!("{version}-{target}"))));
        out.push(Candidate::Sysroot(t.join(version)));
    }
    if env.system {
        for brew in ["/opt/homebrew/opt/rust", "/usr/local/opt/rust", "/home/linuxbrew/.linuxbrew/opt/rust"] { out.push(Candidate::Sysroot(brew.into())); }
        for cellar in ["/opt/homebrew/Cellar/rust", "/usr/local/Cellar/rust", "/home/linuxbrew/.linuxbrew/Cellar/rust"] {
            for e in std::fs::read_dir(cellar).into_iter().flatten().flatten() { out.push(Candidate::Sysroot(e.path())); }
        }
    }
    if let Some(p) = &env.path {
        for d in std::env::split_paths(p) {
            let r = d.join(super::builds::exe("rustc"));
            if r.is_file() { out.push(Candidate::Rustc(r)); }
        }
    }
    if let Some(c) = env.cargo_home() { out.push(Candidate::Rustc(c.join("bin").join(super::builds::exe("rustc")))); }
    if let Some(r) = env.rustup_home() {
        for e in std::fs::read_dir(r.join("toolchains")).into_iter().flatten().flatten() { out.push(Candidate::Sysroot(e.path())); }
    }
    if env.system { for sys in ["/usr", "/usr/local"] { out.push(Candidate::Sysroot(sys.into())); } }
    out
}

/// What a candidate turned out to be.
#[derive(Debug, Clone, PartialEq)]
pub struct Probed {
    pub sysroot: PathBuf,
    /// `rustc --version`'s version.
    pub version: Option<String>,
    pub has_cargo: bool,
    /// `lib/rustlib/<target>/lib` has the standard library.
    pub has_std: bool,
}

fn command(program: &Path) -> std::process::Command {
    let mut c = std::process::Command::new(program);
    // A rustup proxy must never install anything, nor read a toolchain file where we stand.
    c.env("RUSTUP_AUTO_INSTALL", "0").env_remove("RUSTUP_TOOLCHAIN").env_remove("RUSTC_WRAPPER")
        .current_dir(std::env::temp_dir()).stdin(std::process::Stdio::null());
    #[cfg(windows)]
    { use std::os::windows::process::CommandExt; c.creation_flags(crate::platform::CREATE_NO_WINDOW); }
    c
}

fn run(program: &Path, args: &[&str]) -> Option<String> {
    let out = command(program).args(args).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

fn has_std(sysroot: &Path, target: &str) -> bool {
    std::fs::read_dir(sysroot.join("lib").join("rustlib").join(target).join("lib")).into_iter().flatten().flatten()
        .any(|e| e.file_name().to_string_lossy().starts_with("libstd-"))
}

/// Ask a sysroot what it is (`<sysroot>/bin/rustc --version`, cargo, the standard library).
pub fn probe(sysroot: &Path, target: &str) -> Option<Probed> {
    let rustc = sysroot.join("bin").join(super::builds::exe("rustc"));
    if !rustc.is_file() { return None; }
    let version = run(&rustc, &["--version"]).and_then(|o| parse_version(&o));
    Some(Probed { sysroot: sysroot.to_path_buf(), version, has_cargo: sysroot.join("bin").join(super::builds::exe("cargo")).is_file(), has_std: has_std(sysroot, target) })
}

/// What was found: the usable exact match, and every other version (for the message).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Detection { pub exact: Option<Found>, pub others: Vec<Found> }

/// Pick from what the candidates turned out to be (in order): the first of exactly `version`
/// (not a nightly or beta of it) with cargo and the standard library for the target; every other
/// version is listed once. An exact match missing a part is neither.
pub fn select(probed: &[(Probed, &str)], version: &str) -> Detection {
    let mut d = Detection::default();
    for (p, origin) in probed {
        let Some(v) = &p.version else { continue };
        let found = Found { version: v.clone(), origin: origin.to_string(), path: p.sysroot.clone() };
        if v == version {
            if p.has_cargo && p.has_std && d.exact.is_none() { d.exact = Some(found); }
        } else if !d.others.iter().any(|o| o.version == found.version && o.origin == found.origin) {
            d.others.push(found);
        }
    }
    d
}

/// Look for Rust on this computer (sysroots canonicalized and asked once each).
pub fn detect(env: &Env, version: &str, target: &str) -> Detection {
    let mut seen = std::collections::HashSet::new();
    let mut probed = vec![];
    for c in candidates(env, version, target) {
        let sysroot = match c {
            Candidate::Sysroot(p) => p,
            Candidate::Rustc(r) => {
                if !r.is_file() { continue; }
                match run(&r, &["--print", "sysroot"]) { Some(s) if !s.is_empty() => PathBuf::from(s), _ => continue }
            }
        };
        let Ok(real) = std::fs::canonicalize(&sysroot) else { continue };
        if !seen.insert(real.clone()) { continue; }
        if let Some(p) = probe(&real, target) { probed.push((p, origin_of(&real, env))); }
    }
    select(&probed, version)
}

// ---------- laying out the person's Rust as Horizon's ----------

/// Where the Rust in `hl-data/rust` came from, when it's the person's (`horizon/rust-source.json`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Adopted {
    pub version: String,
    pub target: String,
    pub source: Found,
    /// "clone" (APFS clones / reflinks: no extra space), "hardlink" (none either) or "copy".
    pub method: String,
    /// `bin/rustc`'s size and modification time when it was laid out.
    pub stamp: (u64, i64),
}

impl Adopted {
    /// Bytes of its own on disk: none unless it had to be copied.
    pub fn shares_space(&self) -> bool { self.method != "copy" }
}

fn stamp(sysroot: &Path) -> Option<(u64, i64)> {
    let m = std::fs::metadata(sysroot.join("bin").join(super::builds::exe("rustc"))).ok()?;
    let t = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    Some((m.len(), t))
}

pub fn adopted(paths: &Paths) -> Option<Adopted> { serde_json::from_slice(&std::fs::read(record_file(paths)).ok()?).ok() }

/// Remove a folder of ours without following links out of it (std's `remove_dir_all` doesn't).
fn remove(p: &Path) {
    match std::fs::symlink_metadata(p) {
        Ok(m) if m.is_dir() => { let _ = std::fs::remove_dir_all(p); }
        Ok(_) => { let _ = std::fs::remove_file(p); }
        Err(_) => {}
    }
}

/// Clone (or copy) one file: an APFS clone on macOS, a reflink on Linux, else a hard link, else
/// a copy. Returns the method used.
fn clone_file(from: &Path, to: &Path) -> std::io::Result<&'static str> {
    // Always the file a link points at: on Linux a hard link to a symbolic link is another
    // symbolic link, and Horizon refuses links in its folders.
    let from = &std::fs::canonicalize(from)?;
    #[cfg(target_os = "macos")]
    if std::process::Command::new("/bin/cp").arg("-c").arg(from).arg(to).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success()) { return Ok("clone"); }
    #[cfg(target_os = "linux")]
    if std::process::Command::new("cp").arg("--reflink=always").arg(from).arg(to).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success()) { return Ok("clone"); }
    let _ = std::fs::remove_file(to);
    if std::fs::hard_link(from, to).is_ok() { return Ok("hardlink"); }
    std::fs::copy(from, to).map(|_| "copy")
}

/// The worst of two methods (copy > hardlink > clone).
fn worse(a: &'static str, b: &'static str) -> &'static str {
    let rank = |m: &str| match m { "copy" => 2, "hardlink" => 1, _ => 0 };
    if rank(b) > rank(a) { b } else { a }
}

/// Recreate `from` at `to` as real files (links inside it resolved), each [`clone_file`]d.
fn clone_tree(from: &Path, to: &Path) -> Result<&'static str> {
    // A whole-folder clone first: one call on APFS.
    #[cfg(target_os = "macos")]
    if std::process::Command::new("/bin/cp").arg("-cR").arg(from).arg(to).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success()) {
        return resolve_links(to).map(|m| worse("clone", m));
    }
    #[cfg(target_os = "linux")]
    if std::process::Command::new("cp").arg("-R").arg("--reflink=always").arg(from).arg(to).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success()) {
        return resolve_links(to).map(|m| worse("clone", m));
    }
    remove(to);
    walk_clone(from, to)
}

fn walk_clone(from: &Path, to: &Path) -> Result<&'static str> {
    std::fs::create_dir_all(to).at(to)?;
    let mut method = "clone";
    for e in std::fs::read_dir(from).at(from)?.flatten() {
        let (src, dst) = (e.path(), to.join(e.file_name()));
        // Links are followed: Horizon refuses them in its folders.
        let m = std::fs::metadata(&src).at(&src)?;
        method = worse(method, if m.is_dir() { walk_clone(&src, &dst)? } else { clone_file(&src, &dst).at(&dst)? });
    }
    Ok(method)
}

/// Replace every symbolic link under `dir` with a clone of what it points at.
fn resolve_links(dir: &Path) -> Result<&'static str> {
    let mut method = "clone";
    for e in std::fs::read_dir(dir).at(dir)?.flatten() {
        let p = e.path();
        let t = e.file_type().at(&p)?;
        if t.is_symlink() {
            let target = std::fs::canonicalize(&p).at(&p)?;
            std::fs::remove_file(&p).at(&p)?;
            method = worse(method, if target.is_dir() { walk_clone(&target, &p)? } else { clone_file(&target, &p).at(&p)? });
        } else if t.is_dir() {
            method = worse(method, resolve_links(&p)?);
        }
    }
    Ok(method)
}

/// Horizon links `libLLVM.dylib` into the target's library folder on macOS (`ensure_tool_links`)
/// with a symbolic link its own storage then refuses; a hard link there (same folder, counted
/// once) keeps both happy, a clone where hard links can't be made.
pub fn fix_tool_links(dir: &Path, target: &str) {
    if !target.ends_with("-apple-darwin") { return; }
    let dylib = dir.join("lib").join("libLLVM.dylib");
    let link = dir.join("lib").join("rustlib").join(target).join("lib").join("libLLVM.dylib");
    if !dylib.is_file() || std::fs::symlink_metadata(&link).is_ok_and(|m| m.is_file()) { return; }
    let _ = std::fs::remove_file(&link);
    if std::fs::hard_link(&dylib, &link).is_err() { let _ = clone_file(&dylib, &link); }
}

/// Lay `found` out as Horizon's Rust `version` for `target`, never writing into it.
pub fn adopt(paths: &Paths, found: &Found, version: &str, target: &str) -> Result<Adopted> {
    let dest = dir(paths, version, target);
    let part = root(paths).join(format!(".{version}-{target}.partial"));
    remove(&part);
    std::fs::create_dir_all(root(paths)).at(root(paths))?;
    let method = clone_tree(&found.path, &part)?;
    fix_tool_links(&part, target);
    std::fs::write(part.join(COMPLETE), version).at(&part)?;
    remove(&dest);
    std::fs::rename(&part, &dest).at(&dest)?;
    let rec = Adopted { version: version.into(), target: target.into(), source: found.clone(), method: method.into(), stamp: stamp(&found.path).unwrap_or_default() };
    let f = record_file(paths);
    std::fs::write(&f, serde_json::to_vec_pretty(&rec).unwrap()).at(&f)?;
    Ok(rec)
}

/// Whether Horizon's Rust `version` is complete in `hl-data/rust` (its marker names the version).
pub fn complete(paths: &Paths, version: &str, target: &str) -> bool {
    let d = dir(paths, version, target);
    std::fs::read_to_string(d.join(COMPLETE)).is_ok_and(|v| v.trim() == version) && d.join("bin").join(super::builds::exe("rustc")).is_file()
}

/// How the build will get its Rust.
#[derive(Debug, Clone, PartialEq)]
pub enum Ready {
    /// Horizon's own download, complete.
    Own,
    /// The person's Rust, laid out as Horizon's.
    Adopted(Adopted),
    /// Neither: Horizon would download it, which needs the person's yes.
    Missing(Need),
}

/// Get Rust `version` ready for a build without downloading anything: keep a laid-out copy whose
/// source is unchanged (redo it when it changed, drop it when it's gone), else Horizon's own
/// complete copy, else an exact match on this computer (not on Windows), else [`Ready::Missing`].
/// Copies for other versions in `hl-data/rust` are removed: there's one Rust at a time.
pub fn prepare(paths: &Paths, env: &Env, version: &str, target: &str, log: &(dyn Fn(String) + Sync)) -> Result<Ready> {
    let dest = dir(paths, version, target);
    let keep = dest.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    for e in std::fs::read_dir(root(paths)).into_iter().flatten().flatten() {
        let name = e.file_name();
        if name != keep && !name.to_string_lossy().starts_with('.') { log(format!("Removing Rust {} (Horizon's build tools now use {version})", name.to_string_lossy())); remove(&e.path()); }
    }
    if let Some(rec) = adopted(paths) {
        let same = rec.version == version && rec.target == target && complete(paths, version, target)
            && probe(&rec.source.path, target).is_some_and(|p| p.version.as_deref() == Some(version)) && stamp(&rec.source.path) == Some(rec.stamp);
        if same { return Ok(Ready::Adopted(rec)); }
        log(format!("Your Rust at {} changed or is gone, so Perfect Launcher's copy of it goes too", rec.source.path.display()));
        remove(&dest);
        let _ = std::fs::remove_file(record_file(paths));
    } else if complete(paths, version, target) {
        fix_tool_links(&dest, target);
        return Ok(Ready::Own);
    }
    if cfg!(windows) { return Ok(Ready::Missing(Need::new(version, target, vec![]))); }
    let d = detect(env, version, target);
    for o in &d.others { log(format!("Found Rust {} ({}) at {}: native mods need exactly {version}", o.version, o.origin, o.path.display())); }
    if let Some(found) = d.exact {
        log(format!("Using your Rust {version} ({}) at {}: no download", found.origin, found.path.display()));
        let rec = adopt(paths, &found, version, target)?;
        log(format!("Laid out for Horizon's build tools ({})", rec.method));
        return Ok(Ready::Adopted(rec));
    }
    Ok(Ready::Missing(Need::new(version, target, d.others)))
}

// ---------- consent ----------

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Consent { #[serde(default)] versions: Vec<String> }

fn consent_file(paths: &Paths) -> PathBuf { super::native::root(paths).join("rust-consent.json") }

/// Whether the person agreed to download Rust `version`.
pub fn consented(paths: &Paths, version: &str) -> bool {
    std::fs::read(consent_file(paths)).ok().and_then(|b| serde_json::from_slice::<Consent>(&b).ok()).is_some_and(|c| c.versions.iter().any(|v| v == version))
}

pub fn set_consent(paths: &Paths, version: &str, yes: bool) -> Result<()> {
    let f = consent_file(paths);
    let mut c: Consent = std::fs::read(&f).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    c.versions.retain(|v| v != version);
    if yes { c.versions.push(version.into()); }
    crate::paths::ensure_parent(&f).at(&f)?;
    std::fs::write(&f, serde_json::to_vec_pretty(&c).unwrap()).at(&f)
}

// ---------- disk use and removal ----------

/// What Perfect Launcher made for native builds, in bytes (Settings → Advanced, the instance's Settings tab).
#[derive(Debug, Clone, Serialize, Default, PartialEq)]
pub struct Storage {
    /// Horizon's build tools (`horizon/launcher`).
    pub tool: u64,
    /// Its Rust in `hl-data/rust` (0 when it shares the person's files).
    pub rust: u64,
    pub rust_version: Option<String>,
    /// The person's Rust it uses, when it does.
    pub rust_from: Option<Found>,
    /// Mod tools (SDK), Cargo's downloads and build files.
    pub caches: u64,
    /// Finished native builds.
    pub builds: u64,
    pub total: u64,
}

/// Bytes under `p`, links skipped; files linked more than once counted once (or never, with `only_single`).
fn size(p: &Path, seen: &mut std::collections::HashSet<(u64, u64)>, only_single: bool) -> u64 {
    let Ok(m) = std::fs::symlink_metadata(p) else { return 0 };
    if m.file_type().is_symlink() { return 0; }
    if m.is_dir() { return std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| size(&e.path(), seen, only_single)).sum(); }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if m.nlink() > 1 && (only_single || !seen.insert((m.dev(), m.ino()))) { return 0; }
    }
    let _ = (&seen, only_single);
    m.len()
}

/// Everything Perfect Launcher made for native builds, by kind.
pub fn storage(paths: &Paths) -> Storage {
    let mut seen = Default::default();
    let hl = tool::data_home(paths);
    let rec = adopted(paths);
    let rust_dir = std::fs::read_dir(root(paths)).into_iter().flatten().flatten().find(|e| !e.file_name().to_string_lossy().starts_with('.'));
    let rust_version = rust_dir.as_ref().and_then(|e| std::fs::read_to_string(e.path().join(COMPLETE)).ok()).map(|v| v.trim().to_string());
    let rust = match &rec { Some(r) if r.shares_space() => 0, _ => size(&root(paths), &mut seen, false) };
    let mut caches = 0;
    for e in std::fs::read_dir(&hl).into_iter().flatten().flatten() {
        let name = e.file_name();
        if name == "rust" { continue; }
        // Installed versions are our game builds, linked file by file: only what's theirs alone counts.
        caches += size(&e.path(), &mut seen, name == "versions");
    }
    let legacy = super::native::root(paths);
    for p in [tool::game_home(paths), super::root(paths).join("downloads"), legacy.join("rust"), legacy.join("cargo")] { caches += size(&p, &mut seen, false); }
    let s = Storage {
        tool: size(&tool::dir(paths), &mut seen, false), rust, rust_version, rust_from: rec.filter(|r| r.shares_space()).map(|r| r.source),
        caches, builds: size(&super::native::builds_root(paths), &mut seen, false), total: 0,
    };
    Storage { total: s.tool + s.rust + s.caches + s.builds, ..s }
}

/// Remove Horizon's build tools and everything they made (their Rust, mod tools, caches) and the
/// finished native builds, never following a link out (the person's own Rust is never touched).
/// Horizon's own cleanup runs first where it can; the folders go either way. The next native
/// build asks again before downloading Rust.
pub async fn remove_all(paths: &Paths, log: &(dyn Fn(String) + Sync)) -> Result<Storage> {
    if let Some(t) = tool::installed(paths) {
        for what in ["rust-compiler", "build-files"] {
            match tool::command(&t, paths).args(["storage", "--clear", what, "--json"]).output().await {
                Ok(o) if o.status.success() => log(format!("Horizon's build tools cleared {what}")),
                Ok(o) => log(format!("Horizon's build tools didn't clear {what}: {}", String::from_utf8_lossy(&o.stderr).trim())),
                Err(e) => log(format!("Horizon's build tools couldn't be started: {e}")),
            }
        }
    }
    let native = super::native::root(paths);
    for p in [tool::data_home(paths), tool::game_home(paths), tool::dir(paths), super::root(paths).join("downloads"), super::native::builds_root(paths), native.join("rust"), native.join("cargo")] {
        remove(&p);
        if p.exists() { return Err(Error::Other(format!("{} couldn't be removed. Close anything using it and try again.", p.display()))); }
    }
    let _ = std::fs::remove_file(record_file(paths));
    let _ = std::fs::remove_file(consent_file(paths));
    let _ = std::fs::remove_file(super::native::log_path(paths));
    Ok(storage(paths))
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: &str = "aarch64-apple-darwin";

    #[test]
    fn reads_versions() {
        assert_eq!(parse_version("rustc 1.99.1 (5f9a3b4c1 2026-10-15)").as_deref(), Some("1.99.1"));
        assert_eq!(parse_version("rustc 1.100.1 (20ddd0171 2026-11-25) (Homebrew)").as_deref(), Some("1.100.1"));
        assert_eq!(parse_version("rustc 1.101.0-nightly (abc 2026-12-01)").as_deref(), Some("1.101.0-nightly"));
        assert_eq!(parse_version("error: no toolchain"), None);
        assert!(valid_version("1.99.1") && !valid_version("1.99") && !valid_version("1.99.1-nightly") && !valid_version("../x"));
    }

    #[test]
    fn names_where_rust_came_from() {
        let env = Env { home: Some("/Users/a".into()), rustup_home: Some("/tmp/ru".into()), ..Default::default() };
        assert_eq!(origin_of(Path::new("/Users/a/.rustup/toolchains/1.99.1-x"), &env), "rustup");
        assert_eq!(origin_of(Path::new("/tmp/ru/toolchains/1.99.1"), &env), "rustup");
        assert_eq!(origin_of(Path::new("/opt/homebrew/Cellar/rust/1.100.1"), &env), "homebrew");
        assert_eq!(origin_of(Path::new("/home/linuxbrew/.linuxbrew/Cellar/rust/1.100.1"), &env), "homebrew");
        assert_eq!(origin_of(Path::new("/usr"), &env), "system");
        assert_eq!(origin_of(Path::new("/opt/rust"), &env), "other");
    }

    fn p(root: &str, v: Option<&str>, cargo: bool, std: bool) -> Probed {
        Probed { sysroot: root.into(), version: v.map(String::from), has_cargo: cargo, has_std: std }
    }

    #[test]
    fn selects_only_a_complete_exact_match() {
        let probed = vec![
            (p("/brew", Some("1.100.1"), true, true), "homebrew"),
            (p("/r/1.99.1-nostd", Some("1.99.1"), true, false), "rustup"),
            (p("/r/nightly", Some("1.99.1-nightly"), true, true), "rustup"),
            (p("/r/1.95.0", Some("1.95.0"), true, true), "rustup"),
            (p("/r/1.99.1", Some("1.99.1"), true, true), "rustup"),
            (p("/r/1.99.1-again", Some("1.99.1"), true, true), "other"),
            (p("/broken", None, true, true), "other"),
            (p("/brew2", Some("1.100.1"), true, true), "homebrew"),
        ];
        let d = select(&probed, "1.99.1");
        assert_eq!(d.exact.as_ref().map(|f| f.path.clone()), Some(PathBuf::from("/r/1.99.1")));
        assert_eq!(d.others.iter().map(|f| (f.version.as_str(), f.origin.as_str())).collect::<Vec<_>>(),
            [("1.100.1", "homebrew"), ("1.99.1-nightly", "rustup"), ("1.95.0", "rustup")]);
        let d = select(&probed[..1], "1.99.1");
        assert!(d.exact.is_none() && d.others.len() == 1);
        assert_eq!(select(&[], "1.99.1"), Detection::default());
    }

    #[test]
    fn asks_with_the_size_and_what_was_found() {
        let n = Need::new("1.99.1", T, vec![Found { version: "1.100.1".into(), origin: "homebrew".into(), path: "/opt/homebrew/Cellar/rust/1.100.1".into() }]);
        assert_eq!(n.download_bytes, 146_893_695);
        assert_eq!(n.sentence(), "Building native mods needs Rust 1.99.1 (about 147 MB to download, 465 MB on disk). Your Rust 1.100.1 (from homebrew) can't build them: Horizon's mods must be compiled with exactly 1.99.1.");
        assert!(n.error().starts_with(NEEDS_RUST));
        let back: Need = serde_json::from_str(n.error().strip_prefix(NEEDS_RUST).unwrap()).unwrap();
        assert_eq!(back, n);
        let w = Need::new("1.99.1", "x86_64-pc-windows-gnu", vec![]);
        assert!(w.mingw && w.download_bytes > 500_000_000 && w.disk_bytes.is_none());
        assert_eq!(w.sentence(), "Building native mods needs Rust 1.99.1 (about 512 MB to download, with the MinGW C compiler Windows needs).");
    }

    #[test]
    fn rust_consent_is_per_version() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path());
        assert!(!consented(&paths, "1.99.1"));
        set_consent(&paths, "1.99.1", true).unwrap();
        assert!(consented(&paths, "1.99.1") && !consented(&paths, "1.100.0"));
        set_consent(&paths, "1.99.1", false).unwrap();
        assert!(!consented(&paths, "1.99.1"));
    }

    /// A fake toolchain whose `rustc` is a script printing `version`.
    #[cfg(unix)]
    fn fake_toolchain(at: &Path, version: &str, target: &str) {
        use std::os::unix::fs::PermissionsExt;
        let bin = at.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let rustc = bin.join("rustc");
        std::fs::write(&rustc, format!("#!/bin/sh\nif [ \"$1\" = --print ]; then echo {}; else echo 'rustc {version} (abc 2026-10-15)'; fi\n", at.display())).unwrap();
        std::fs::set_permissions(&rustc, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(bin.join("cargo"), b"cargo").unwrap();
        let lib = at.join("lib").join("rustlib").join(target).join("lib");
        std::fs::create_dir_all(&lib).unwrap();
        std::fs::write(lib.join("libstd-0123.rlib"), b"std").unwrap();
        std::fs::write(at.join("lib").join("libLLVM.dylib"), b"llvm").unwrap();
        // A link inside, as some installs have: laid out as a real file.
        std::os::unix::fs::symlink("cargo", bin.join("cargo-alias")).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn lays_out_an_exact_match_and_follows_its_changes() {
        let tmp = tempfile::tempdir().unwrap();
        let user = tmp.path().join("user-rustup");
        fake_toolchain(&user.join("toolchains").join(format!("1.99.1-{T}")), "1.99.1", T);
        fake_toolchain(&user.join("toolchains").join(format!("1.95.0-{T}")), "1.95.0", T);
        let env = Env { home: Some(tmp.path().join("nohome")), path: Some(OsString::new()), rustup_home: Some(user.clone()), cargo_home: Some(tmp.path().join("nocargo")), system: false };
        let d = detect(&env, "1.99.1", T);
        let exact = d.exact.clone().unwrap();
        assert_eq!((exact.version.as_str(), exact.origin.as_str()), ("1.99.1", "rustup"));
        assert!(d.others.iter().any(|o| o.version == "1.95.0" && o.origin == "rustup"));

        let paths = Paths::new(tmp.path().join("data"));
        // Another version's copy goes; the exact match is laid out without a download.
        std::fs::create_dir_all(dir_of(&paths, "1.98.0")).unwrap();
        let ready = prepare(&paths, &env, "1.99.1", T, &|_| {}).unwrap();
        let Ready::Adopted(rec) = ready else { panic!("{ready:?}") };
        assert_eq!(rec.source.path, std::fs::canonicalize(user.join("toolchains").join(format!("1.99.1-{T}"))).unwrap());
        assert!(!dir_of(&paths, "1.98.0").exists());
        let ours = dir(&paths, "1.99.1", T);
        assert!(complete(&paths, "1.99.1", T));
        assert_eq!(std::fs::read_to_string(ours.join(".installed")).unwrap(), "1.99.1");
        // Real files only (Horizon refuses links), libLLVM where Horizon wants it on macOS.
        for e in walk(&ours) { assert!(!std::fs::symlink_metadata(&e).unwrap().file_type().is_symlink(), "{e:?} is a link"); }
        assert!(ours.join("lib/rustlib").join(T).join("lib/libLLVM.dylib").is_file());
        assert_eq!(std::fs::read(ours.join("bin/cargo-alias")).unwrap(), b"cargo");
        // The person's toolchain is untouched.
        let theirs = user.join("toolchains").join(format!("1.99.1-{T}"));
        assert!(std::fs::symlink_metadata(theirs.join("bin/cargo-alias")).unwrap().file_type().is_symlink());
        assert!(!theirs.join(".installed").exists() && !theirs.join("lib/rustlib").join(T).join("lib/libLLVM.dylib").exists());
        // Unchanged: kept as it is.
        assert!(matches!(prepare(&paths, &env, "1.99.1", T, &|_| {}).unwrap(), Ready::Adopted(_)));
        // Their toolchain is gone: so is our copy, and the person is asked (the other version named).
        std::fs::remove_dir_all(&theirs).unwrap();
        let Ready::Missing(need) = prepare(&paths, &env, "1.99.1", T, &|_| {}).unwrap() else { panic!() };
        assert!(!ours.exists() && adopted(&paths).is_none());
        assert_eq!(need.found.iter().map(|f| f.version.as_str()).collect::<Vec<_>>(), ["1.95.0"]);
        // Horizon's own complete download is used as it is.
        fake_toolchain(&ours, "1.99.1", T);
        std::fs::write(ours.join(".installed"), "1.99.1").unwrap();
        assert_eq!(prepare(&paths, &env, "1.99.1", T, &|_| {}).unwrap(), Ready::Own);
        // Removing everything leaves the person's other toolchain alone.
        let s = futures_lite(remove_all(&paths, &|_| {})).unwrap();
        assert_eq!(s.total, 0);
        assert!(!ours.exists() && user.join("toolchains").join(format!("1.95.0-{T}/bin/rustc")).is_file());
    }

    #[cfg(unix)]
    fn dir_of(paths: &Paths, v: &str) -> PathBuf { dir(paths, v, T) }

    #[cfg(unix)]
    fn walk(p: &Path) -> Vec<PathBuf> {
        let mut out = vec![];
        for e in std::fs::read_dir(p).unwrap().flatten() {
            out.push(e.path());
            if e.file_type().unwrap().is_dir() { out.extend(walk(&e.path())); }
        }
        out
    }

    #[cfg(unix)]
    fn futures_lite<F: std::future::Future>(f: F) -> F::Output { tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(f) }

    #[test]
    fn storage_counts_a_shared_rust_as_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path());
        let ours = dir_of_any(&paths);
        std::fs::create_dir_all(ours.join("bin")).unwrap();
        std::fs::write(ours.join("bin").join("rustc"), vec![0u8; 1000]).unwrap();
        std::fs::write(ours.join(".installed"), "1.99.1").unwrap();
        std::fs::create_dir_all(tool::data_home(&paths).join("native")).unwrap();
        std::fs::write(tool::data_home(&paths).join("native").join("sdk"), vec![0u8; 300]).unwrap();
        std::fs::create_dir_all(super::super::native::builds_root(&paths).join("k")).unwrap();
        std::fs::write(super::super::native::builds_root(&paths).join("k").join("game"), vec![0u8; 50]).unwrap();
        let s = storage(&paths);
        assert_eq!((s.rust, s.caches, s.builds, s.rust_version.as_deref()), (1006, 300, 50, Some("1.99.1")));
        let rec = Adopted { version: "1.99.1".into(), target: T.into(), source: Found { version: "1.99.1".into(), origin: "rustup".into(), path: "/x".into() }, method: "clone".into(), stamp: (1, 1) };
        std::fs::write(record_file(&paths), serde_json::to_vec(&rec).unwrap()).unwrap();
        let s = storage(&paths);
        assert_eq!((s.rust, s.total), (0, 350));
        assert_eq!(s.rust_from.map(|f| f.origin), Some("rustup".into()));
    }

    fn dir_of_any(paths: &Paths) -> PathBuf { dir(paths, "1.99.1", T) }
}
