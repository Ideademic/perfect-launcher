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
