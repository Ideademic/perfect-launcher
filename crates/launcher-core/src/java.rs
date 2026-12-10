//! Java runtimes from Mojang's own runtime index, so the user never has to
//! install Java. Files are fetched by us (not a browser), so macOS never
//! quarantines them and no `xattr` is needed.

use crate::download::{download_all, Job, ProgressFn};
use crate::error::IoCtx;
use crate::http::Http;
use crate::paths::Paths;
use crate::platform::{Os, Platform};
use crate::{Error, Result};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::PathBuf;

pub const RUNTIME_INDEX_URL: &str =
    "https://launchermeta.mojang.com/v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";

type RuntimeIndex = HashMap<String, HashMap<String, Vec<RuntimeEntry>>>;

#[derive(Debug, Deserialize)]
struct RuntimeEntry { manifest: ManifestRef, version: RuntimeVersion }
#[derive(Debug, Deserialize)]
struct ManifestRef { url: String, sha1: Option<String> }
#[derive(Debug, Deserialize)]
struct RuntimeVersion { name: String }

#[derive(Debug, Deserialize)]
struct RuntimeManifest { files: HashMap<String, RuntimeFile> }

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum RuntimeFile {
    Directory,
    File { #[serde(default)] executable: bool, downloads: FileDownloads },
    Link { target: String },
}
#[derive(Debug, Deserialize)]
struct FileDownloads { raw: crate::meta::Download }

#[derive(Debug, Clone, serde::Serialize)]
pub struct JavaRuntime {
    pub component: String,
    pub version: String,
    pub java: PathBuf,
    /// True when an Intel runtime is used on Apple Silicon (runs under Rosetta).
    pub rosetta: bool,
}

fn java_binary(home: &std::path::Path, p: &Platform) -> PathBuf {
    match p.os {
        Os::MacOs => home.join("jre.bundle/Contents/Home/bin/java"),
        Os::Windows => home.join("bin/javaw.exe"),
        Os::Linux => home.join("bin/java"),
    }
}

/// Ensure the runtime `component` (e.g. "java-runtime-delta") is installed.
pub async fn ensure_runtime(http: &Http, paths: &Paths, component: &str, force_intel: bool, progress: Option<ProgressFn>) -> Result<JavaRuntime> {
    let platform = Platform::current();
    let index: RuntimeIndex = http.get_json(RUNTIME_INDEX_URL).await?;

    // Prefer native; on Apple Silicon fall back to the Intel build (old
    // Java 8 has no arm64 build from Mojang) which runs under Rosetta.
    let mut candidates = Vec::new();
    if !force_intel { candidates.push((platform.java_runtime_key(), false)); }
    if platform.java_runtime_key() == "mac-os-arm64" { candidates.push(("mac-os", true)); }

    let mut chosen = None;
    for (key, rosetta) in candidates {
        if let Some(entry) = index.get(key).and_then(|m| m.get(component)).and_then(|v| v.first()) {
            chosen = Some((key, rosetta, entry));
            break;
        }
    }
    let Some((key, rosetta, entry)) = chosen else {
        return Err(Error::NoJava { component: component.into(), platform: platform.java_runtime_key().into() });
    };

    let home = paths.runtimes().join(component).join(key);
    let marker = home.join(".version");
    let java = java_binary(&home, &platform);
    if std::fs::read_to_string(&marker).ok().as_deref() == Some(entry.version.name.as_str()) && java.exists() {
        return Ok(JavaRuntime { component: component.into(), version: entry.version.name.clone(), java, rosetta });
    }

    let manifest: RuntimeManifest = http.get_json(&entry.manifest.url).await?;
    let _ = &entry.manifest.sha1;
    let mut jobs = Vec::new();
    let mut links = Vec::new();
    for (rel, f) in &manifest.files {
        let dest = home.join(rel);
        match f {
            RuntimeFile::Directory => { std::fs::create_dir_all(&dest).at(&dest)?; }
            RuntimeFile::File { executable, downloads } => {
                let mut j = Job::new(&downloads.raw.url, dest).sha1(downloads.raw.sha1.clone()).size(downloads.raw.size);
                j.executable = *executable;
                jobs.push(j);
            }
            RuntimeFile::Link { target } => links.push((dest, target.clone())),
        }
    }
    download_all(http, jobs, 16, progress).await?;
    #[cfg(unix)]
    for (dest, target) in links {
        crate::paths::ensure_parent(&dest).at(&dest)?;
        let _ = std::fs::remove_file(&dest);
        std::os::unix::fs::symlink(&target, &dest).at(&dest)?;
    }
    #[cfg(not(unix))]
    let _ = links;
    std::fs::write(&marker, &entry.version.name).at(&marker)?;
    Ok(JavaRuntime { component: component.into(), version: entry.version.name.clone(), java, rosetta })
}

/// Default runtime component for versions whose JSON predates `javaVersion`.
pub fn default_component() -> &'static str { "jre-legacy" }

/// Mojang runtime for `component` that is already on disk, without touching
/// the network. Used to avoid asking for a download that already happened.
pub fn installed_runtime(paths: &Paths, component: &str, force_intel: bool) -> Option<JavaRuntime> {
    let platform = Platform::current();
    let mut keys = Vec::new();
    if !force_intel { keys.push((platform.java_runtime_key(), false)); }
    if platform.java_runtime_key() == "mac-os-arm64" { keys.push(("mac-os", true)); }
    keys.into_iter().find_map(|(key, rosetta)| {
        let home = paths.runtimes().join(component).join(key);
        let version = std::fs::read_to_string(home.join(".version")).ok()?;
        let java = java_binary(&home, &platform);
        java.exists().then(|| JavaRuntime { component: component.into(), version, java, rosetta })
    })
}

// ---------- Java already installed on the system ----------

/// A JDK/JRE found on the system (Temurin, Zulu, Homebrew, ...).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct SystemJava {
    /// The `java` executable.
    pub path: PathBuf,
    /// JAVA_HOME of this install.
    pub home: PathBuf,
    pub major: u32,
    pub version: String,
    pub vendor: Option<String>,
    /// "aarch64" or "x86_64" (as in the `release` file's OS_ARCH).
    pub arch: String,
    /// Where it was found, e.g. "/Library/Java/JavaVirtualMachines".
    pub source: String,
}

/// Major version from a JAVA_VERSION value: "1.8.0_402" -> 8, "21.0.5" -> 21, "25" -> 25.
pub fn parse_major(version: &str) -> Option<u32> {
    let mut parts = version.trim().trim_matches('"').split(|c: char| c == '.' || c == '_' || c == '+' || c == '-');
    let first: u32 = parts.next()?.parse().ok()?;
    if first == 1 { parts.next()?.parse().ok() } else { Some(first) }
}

fn normalize_arch(a: &str) -> String {
    match a { "amd64" | "x86_64" | "x64" => "x86_64".into(), "arm64" | "aarch64" => "aarch64".into(), other => other.into() }
}

/// Parse a JDK `release` file (KEY="value" lines) into (major, version, vendor, arch).
pub fn parse_release(text: &str) -> Option<(u32, String, Option<String>, String)> {
    let mut kv = HashMap::new();
    for line in text.lines() {
        if let Some((k, v)) = line.split_once('=') { kv.insert(k.trim(), v.trim().trim_matches('"').to_string()); }
    }
    let version = kv.get("JAVA_VERSION")?.clone();
    let major = parse_major(&version)?;
    let vendor = kv.get("IMPLEMENTOR").cloned().filter(|s| !s.is_empty());
    let arch = normalize_arch(kv.get("OS_ARCH").map(String::as_str).unwrap_or(""));
    Some((major, version, vendor, arch))
}

fn java_exe(home: &std::path::Path) -> PathBuf {
    if cfg!(windows) { home.join("bin/javaw.exe") } else { home.join("bin/java") }
}

/// JAVA_HOME candidates to look at, with a label saying where they came from.
fn candidate_homes() -> Vec<(PathBuf, String)> {
    let mut out: Vec<(PathBuf, String)> = Vec::new();
    fn scan(out: &mut Vec<(PathBuf, String)>, dir: PathBuf, suffix: &str) {
        let label = dir.display().to_string();
        if let Ok(rd) = std::fs::read_dir(&dir) {
            for e in rd.flatten() { out.push((e.path().join(suffix), label.clone())); }
        }
    }
    let home = dirs::home_dir().unwrap_or_default();
    if cfg!(target_os = "macos") {
        scan(&mut out, "/Library/Java/JavaVirtualMachines".into(), "Contents/Home");
        scan(&mut out, home.join("Library/Java/JavaVirtualMachines"), "Contents/Home");
        for brew in ["/opt/homebrew/opt", "/usr/local/opt"] {
            if let Ok(rd) = std::fs::read_dir(brew) {
                for e in rd.flatten() {
                    if e.file_name().to_string_lossy().starts_with("openjdk") {
                        out.push((e.path().join("libexec/openjdk.jdk/Contents/Home"), "Homebrew".into()));
                    }
                }
            }
        }
    } else if cfg!(windows) {
        for pf in [std::env::var("ProgramFiles").ok(), std::env::var("ProgramFiles(x86)").ok()].into_iter().flatten() {
            for vendor in ["Eclipse Adoptium", "Java", "Microsoft", "Zulu", "BellSoft", "Amazon Corretto"] {
                scan(&mut out, PathBuf::from(&pf).join(vendor), "");
            }
        }
    } else {
        // Debian/Ubuntu/Arch, Fedora/openSUSE, Oracle, hand-unpacked, IntelliJ downloads.
        for dir in ["/usr/lib/jvm", "/usr/lib64/jvm", "/usr/java", "/opt/java", "/opt/jdk"] { scan(&mut out, dir.into(), ""); }
        scan(&mut out, home.join(".jdks"), "");
    }
    scan(&mut out, home.join(".sdkman/candidates/java"), "");
    if let Some(jh) = std::env::var_os("JAVA_HOME") { out.push((PathBuf::from(jh), "JAVA_HOME".into())); }
    out
}

/// Every Java installed on this computer, newest major first. Reads each
/// install's `release` file instead of running it. `exclude` (our own
/// runtimes folder) is skipped.
pub fn detect_system_javas(exclude: Option<&std::path::Path>) -> Vec<SystemJava> {
    let exclude = exclude.and_then(|p| p.canonicalize().ok());
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for (home, source) in candidate_homes() {
        let Ok(canon) = home.canonicalize() else { continue };
        if exclude.as_ref().is_some_and(|x| canon.starts_with(x)) || !seen.insert(canon.clone()) { continue; }
        let path = java_exe(&canon);
        if !path.exists() { continue; }
        let Ok(text) = std::fs::read_to_string(canon.join("release")) else { continue };
        let Some((major, version, vendor, arch)) = parse_release(&text) else { continue };
        out.push(SystemJava { path, home: canon, major, version, vendor, arch, source });
    }
    out.sort_by(|a, b| b.major.cmp(&a.major).then_with(|| version_key(&b.version).cmp(&version_key(&a.version))));
    out
}

/// The Java at `path`: a `java` / `javaw.exe` program, a JAVA_HOME folder, or a
/// macOS `.jdk` bundle. None when it isn't a Java install with a `release` file.
pub fn inspect_java(path: &std::path::Path) -> Option<SystemJava> {
    let path = path.canonicalize().ok()?;
    let home = if path.is_dir() {
        [path.clone(), path.join("Contents/Home")].into_iter().find(|h| java_exe(h).exists() && h.join("release").is_file())?
    } else {
        let home = path.parent()?.parent()?.to_path_buf();
        home.join("release").is_file().then_some(home)?
    };
    let (major, version, vendor, arch) = parse_release(&std::fs::read_to_string(home.join("release")).ok()?)?;
    let exe = if path.is_file() { path.clone() } else { java_exe(&home) };
    Some(SystemJava { path: exe, home, major, version, vendor, arch, source: "Chosen by you".into() })
}

fn version_key(v: &str) -> Vec<u32> {
    v.split(|c: char| !c.is_ascii_digit()).filter_map(|p| p.parse().ok()).collect()
}

/// Pick a system Java for a game that needs Java `required` (the version
/// JSON's javaVersion.majorVersion, 8 when missing).
///
/// - Architecture must match: the Mac's own, or x86_64 when the game needs Intel (Rosetta).
/// - The exact major is preferred (newest patch).
/// - Otherwise a newer major only where that is known to work: any newer one
///   for 21+, and 21 for a 17 game on vanilla/Fabric/Quilt (Forge 1.18–1.20 breaks on 21).
/// - Java 8 games never get a substitute.
pub fn pick_java(installed: &[SystemJava], required: u32, needs_intel: bool, loader: crate::instance::LoaderKind) -> Option<SystemJava> {
    use crate::instance::LoaderKind::*;
    let want_arch = if needs_intel { "x86_64".to_string() } else {
        match Platform::current().arch { crate::platform::Arch::Aarch64 => "aarch64".into(), _ => "x86_64".into() }
    };
    let ok_arch: Vec<&SystemJava> = installed.iter().filter(|j| j.arch == want_arch).collect();
    let newest = |major: u32| ok_arch.iter().filter(|j| j.major == major).max_by_key(|j| version_key(&j.version)).map(|j| (*j).clone());
    if let Some(j) = newest(required) { return Some(j); }
    let allowed: Vec<u32> = match required {
        r if r >= 21 => ok_arch.iter().map(|j| j.major).filter(|m| *m > r).collect(),
        17 if matches!(loader, Vanilla | Fabric | Quilt) => vec![21],
        _ => vec![],
    };
    // Closest newer major first.
    let mut allowed = allowed; allowed.sort(); allowed.dedup();
    allowed.into_iter().find_map(newest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instance::LoaderKind;

    #[test]
    fn majors() {
        assert_eq!(parse_major("1.8.0_402"), Some(8));
        assert_eq!(parse_major("21.0.5"), Some(21));
        assert_eq!(parse_major("25"), Some(25));
        assert_eq!(parse_major("\"17.0.13\""), Some(17));
        assert_eq!(parse_major("garbage"), None);
    }

    #[test]
    fn release_file() {
        let t = "IMPLEMENTOR=\"Eclipse Adoptium\"\nJAVA_VERSION=\"21.0.13\"\nOS_ARCH=\"aarch64\"\n";
        assert_eq!(parse_release(t), Some((21, "21.0.13".into(), Some("Eclipse Adoptium".into()), "aarch64".into())));
        let t = "JAVA_VERSION=\"1.8.0_402\"\nOS_ARCH=\"amd64\"\n";
        assert_eq!(parse_release(t), Some((8, "1.8.0_402".into(), None, "x86_64".into())));
        assert_eq!(parse_release("OS_ARCH=\"aarch64\""), None);
    }

    fn j(major: u32, version: &str, arch: &str) -> SystemJava {
        SystemJava { path: format!("/j/{version}-{arch}/bin/java").into(), home: "/j".into(), major, version: version.into(), vendor: None, arch: arch.into(), source: "test".into() }
    }

    #[test]
    fn policy() {
        let native = match Platform::current().arch { crate::platform::Arch::Aarch64 => "aarch64", _ => "x86_64" };
        let have = vec![j(21, "21.0.5", native), j(21, "21.0.13", native), j(25, "25.0.5", native)];
        // Exact major, newest patch.
        assert_eq!(pick_java(&have, 21, false, LoaderKind::Vanilla).unwrap().version, "21.0.13");
        // 25 requirement with 25 present.
        assert_eq!(pick_java(&have, 25, false, LoaderKind::Vanilla).unwrap().major, 25);
        // 17: 21 is fine for vanilla/Fabric, not for Forge/NeoForge.
        assert_eq!(pick_java(&have, 17, false, LoaderKind::Fabric).unwrap().major, 21);
        assert!(pick_java(&have, 17, false, LoaderKind::Forge).is_none());
        assert!(pick_java(&have, 17, false, LoaderKind::NeoForge).is_none());
        // Java 8 never substituted.
        assert!(pick_java(&have, 8, false, LoaderKind::Vanilla).is_none());
        // 21 missing: newer allowed for 21+.
        let only25 = vec![j(25, "25.0.5", native)];
        assert_eq!(pick_java(&only25, 21, false, LoaderKind::Forge).unwrap().major, 25);
        // Intel-only game wants x86_64.
        assert!(pick_java(&have, 21, true, LoaderKind::Vanilla).is_none() || native == "x86_64");
        let intel = vec![j(8, "1.8.0_402", "x86_64")];
        assert_eq!(pick_java(&intel, 8, true, LoaderKind::Vanilla).unwrap().major, 8);
    }

    #[test]
    fn inspects_a_chosen_java() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("jdk-21.jdk/Contents/Home");
        std::fs::create_dir_all(home.join("bin")).unwrap();
        let exe = if cfg!(windows) { home.join("bin/javaw.exe") } else { home.join("bin/java") };
        std::fs::write(&exe, b"").unwrap();
        std::fs::write(home.join("release"), "JAVA_VERSION=\"21.0.5\"\nIMPLEMENTOR=\"Eclipse Adoptium\"\nOS_ARCH=\"aarch64\"\n").unwrap();
        for p in [exe.clone(), home.clone(), dir.path().join("jdk-21.jdk")] {
            let j = inspect_java(&p).unwrap_or_else(|| panic!("{}", p.display()));
            assert_eq!((j.major, j.vendor.as_deref()), (21, Some("Eclipse Adoptium")));
            assert!(j.path.ends_with(exe.file_name().unwrap()));
        }
        assert!(inspect_java(dir.path()).is_none());
    }
}
