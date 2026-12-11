//! Turning a version id into everything on disk that's needed to launch it.

use crate::download::{download_all, Job, ProgressFn};
use crate::error::IoCtx;
use crate::http::Http;
use crate::maven::Coord;
use crate::meta::{self, AssetIndex, Library, VersionJson, VersionManifest};
use crate::paths::{ensure_parent, Paths};
use crate::platform::{Arch, Os, Platform};
use crate::rules::{allowed, Features};
use crate::{Error, Result};
use std::path::{Path, PathBuf};

/// Steps reported to the UI.
#[derive(Debug, Clone, Copy, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage { Metadata, Java, Libraries, Assets, Loader, Natives, Done }

pub type StageFn = std::sync::Arc<dyn Fn(Stage, Option<crate::download::Progress>) + Send + Sync>;

#[derive(Debug, Clone)]
pub struct Resolved {
    pub version: VersionJson,
    /// The vanilla version id whose jar is used (root of inheritsFrom chain).
    pub jar_id: String,
    pub classpath: Vec<PathBuf>,
    pub natives_dir: PathBuf,
    /// Apple Silicon running a version without arm64 natives: use Intel Java.
    pub needs_rosetta: bool,
    pub assets_index: Option<AssetIndex>,
}

pub async fn version_manifest(http: &Http, paths: &Paths) -> Result<VersionManifest> {
    let cache = paths.cache().join("version_manifest_v2.json");
    match http.get_json::<VersionManifest>(meta::VERSION_MANIFEST_URL).await {
        Ok(m) => {
            if let Ok(bytes) = serde_json::to_vec(&m) { let _ = ensure_parent(&cache); let _ = std::fs::write(&cache, bytes); }
            Ok(m)
        }
        Err(e) => {
            // Offline: fall back to the last copy we saw.
            let data = std::fs::read(&cache).map_err(|_| e)?;
            serde_json::from_slice(&data).map_err(|source| Error::Json { what: "cached version manifest".into(), source })
        }
    }
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    let data = std::fs::read(path).at(path)?;
    serde_json::from_slice(&data).map_err(|source| Error::Json { what: path.display().to_string(), source })
}

/// Load a version JSON, downloading vanilla ones from Mojang when needed.
/// Loader profiles must already be written to `versions/<id>/<id>.json`.
pub async fn load_version(http: &Http, paths: &Paths, id: &str) -> Result<VersionJson> {
    let path = paths.version_json(id);
    if let Ok(v) = read_json::<VersionJson>(&path) { return Ok(v); }
    let manifest = version_manifest(http, paths).await?;
    let entry = manifest.versions.iter().find(|v| v.id == id).ok_or_else(|| Error::UnknownVersion(id.into()))?;
    let job = Job::new(&entry.url, &path).sha1(entry.sha1.clone());
    download_all(http, vec![job], 1, None).await?;
    read_json(&path)
}

/// Follow `inheritsFrom` and merge into one flat profile.
pub async fn resolve_chain(http: &Http, paths: &Paths, id: &str) -> Result<(VersionJson, String)> {
    let mut v = load_version(http, paths, id).await?;
    let mut root = v.id.clone();
    let mut depth = 0;
    while let Some(parent_id) = v.inherits_from.clone() {
        depth += 1;
        if depth > 5 { return Err(Error::Other(format!("Version {id} has a circular inheritsFrom chain"))); }
        let parent = load_version(http, paths, &parent_id).await?;
        root = parent.id.clone();
        v = v.merge_onto(parent);
    }
    Ok((v, root))
}

struct LibPlan { jobs: Vec<Job>, classpath: Vec<PathBuf>, extract: Vec<(PathBuf, Vec<String>)> }

fn plan_libraries(paths: &Paths, libs: &[Library], p: &Platform) -> LibPlan {
    let features = Features::default();
    let mut plan = LibPlan { jobs: vec![], classpath: vec![], extract: vec![] };
    for lib in libs {
        if !allowed(&lib.rules, p, &features) { continue; }
        let coord = Coord::parse(&lib.name);
        let excludes = lib.extract.as_ref().map(|e| e.exclude.clone()).unwrap_or_default();

        // Legacy natives: a classifier picked per OS, extracted, not on classpath.
        if let Some(natives) = &lib.natives {
            if let Some(classifier) = natives.get(p.rule_os_name()) {
                let classifier = classifier.replace("${arch}", p.bits());
                let dl = lib.downloads.as_ref().and_then(|d| d.classifiers.as_ref()).and_then(|c| c.get(&classifier));
                if let Some(dl) = dl {
                    let rel = dl.path.clone().or_else(|| coord.as_ref().map(|c| Coord { classifier: Some(classifier.clone()), ..c.clone() }.path()));
                    if let Some(rel) = rel {
                        let dest = paths.library(&rel);
                        plan.jobs.push(Job::new(&dl.url, &dest).sha1(dl.sha1.clone()).size(dl.size));
                        plan.extract.push((dest, excludes.clone()));
                    }
                }
            }
            // Some legacy natives entries also carry a normal artifact.
            if lib.downloads.as_ref().and_then(|d| d.artifact.as_ref()).is_none() { continue; }
        }

        let (url, rel, sha1, size) = if let Some(a) = lib.downloads.as_ref().and_then(|d| d.artifact.as_ref()) {
            let rel = a.path.clone().or_else(|| coord.as_ref().map(Coord::path));
            (a.url.clone(), rel, a.sha1.clone(), a.size)
        } else if let Some(c) = &coord {
            let base = lib.url.clone().unwrap_or_else(|| meta::LIBRARIES_URL.to_string());
            let base = base.trim_end_matches('/');
            (format!("{base}/{}", c.path()), Some(c.path()), lib.sha1.clone(), lib.size)
        } else { continue };
        let Some(rel) = rel else { continue };
        let dest = paths.library(&rel);
        // Forge-style libraries with an empty URL are produced by the installer.
        if !url.is_empty() {
            plan.jobs.push(Job::new(url, &dest).sha1(sha1).size(size));
        }
        if coord.as_ref().and_then(|c| c.classifier.as_deref()).is_some_and(|c| c.starts_with("natives-")) {
            plan.extract.push((dest.clone(), excludes));
        }
        plan.classpath.push(dest);
    }
    plan
}

/// Download jobs for the libraries of `libs` this computer uses (Horizon's pinned version JSON).
pub fn library_jobs(paths: &Paths, libs: &[Library]) -> Vec<Job> {
    plan_libraries(paths, libs, &Platform::current()).jobs
}

fn has_arm64_natives(libs: &[Library], p: &Platform) -> bool {
    libs.iter().filter(|l| allowed(&l.rules, p, &Features::default()))
        .any(|l| l.name.contains("natives-macos-arm64") || l.name.contains("natives-osx-arm64"))
}

/// Apple Silicon + a version whose LWJGL has no arm64 natives (pre-1.19):
/// run under Rosetta with Intel Java, which works with zero setup beyond
/// macOS's own one-time Rosetta prompt.
pub fn needs_rosetta(v: &VersionJson) -> bool {
    let p = Platform::current();
    p.os == Os::MacOs && p.arch == Arch::Aarch64 && uses_lwjgl(&v.libraries) && !has_arm64_natives(&v.libraries, &p)
}

fn uses_lwjgl(libs: &[Library]) -> bool { libs.iter().any(|l| l.name.starts_with("org.lwjgl")) }

fn extract_natives(jar: &Path, dest: &Path, excludes: &[String]) -> Result<()> {
    let file = std::fs::File::open(jar).at(jar)?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| Error::Archive { path: jar.into(), msg: e.to_string() })?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| Error::Archive { path: jar.into(), msg: e.to_string() })?;
        let name = entry.name().map(|n| n.to_string()).unwrap_or_default();
        if entry.is_dir() || name.starts_with("META-INF") || excludes.iter().any(|x| name.starts_with(x.as_str())) { continue; }
        let lower = name.to_ascii_lowercase();
        let is_native = [".dylib", ".jnilib", ".so", ".dll"].iter().any(|ext| lower.ends_with(ext));
        if !is_native { continue; }
        let Some(safe) = entry.enclosed_name() else { continue };
        // Flatten: LWJGL 2 expects natives at the top level of java.library.path.
        // For multi-arch jars keep only our arch's copy.
        let fname = safe.file_name().map(PathBuf::from).unwrap_or(safe.clone());
        let lower_path = safe.to_string_lossy().to_ascii_lowercase();
        let p = Platform::current();
        let wrong_arch = match p.arch {
            Arch::Aarch64 => lower_path.contains("/x64/") || lower_path.contains("x86_64/"),
            _ => lower_path.contains("/arm64/") || lower_path.contains("aarch64/"),
        };
        if wrong_arch { continue; }
        let out = dest.join(fname);
        let mut f = std::fs::File::create(&out).at(&out)?;
        std::io::copy(&mut entry, &mut f).at(&out)?;
    }
    Ok(())
}

/// Download and prepare everything for `version_id` (vanilla or a loader id
/// whose profile is already on disk).
pub async fn install_version(http: &Http, paths: &Paths, version_id: &str, concurrency: usize, stage: Option<StageFn>) -> Result<Resolved> {
    let report = |s: Stage, pr: Option<crate::download::Progress>| if let Some(cb) = &stage { cb(s, pr) };
    report(Stage::Metadata, None);
    let p = Platform::current();
    let (version, jar_id) = resolve_chain(http, paths, version_id).await?;

    // Client jar, libraries, logging config.
    report(Stage::Libraries, None);
    let mut plan = plan_libraries(paths, &version.libraries, &p);
    let vanilla_jar = paths.version_jar(&jar_id);
    if let Some(client) = version.downloads.get("client") {
        plan.jobs.push(Job::new(&client.url, &vanilla_jar).sha1(client.sha1.clone()).size(client.size));
    }
    if let Some(log) = version.logging.as_ref().and_then(|l| l.client.as_ref()) {
        plan.jobs.push(Job::new(&log.file.url, paths.log_config(&log.file.id)).sha1(log.file.sha1.clone()).size(log.file.size));
    }
    let pcb = stage.clone().map(|cb| std::sync::Arc::new(move |pr| cb(Stage::Libraries, Some(pr))) as ProgressFn);
    download_all(http, std::mem::take(&mut plan.jobs), concurrency, pcb).await?;
    // Like Mojang's launcher, an inherited profile runs the client jar under
    // its own id (versions/<child>/<child>.jar). Forge/NeoForge rely on this:
    // their `-DignoreList` names `${version_name}.jar`, and a jar under the
    // vanilla name would load as a second, clashing `minecraft` module.
    let client_jar = if version.id != jar_id {
        let child_jar = paths.version_jar(&version.id);
        let up_to_date = std::fs::metadata(&child_jar).ok().map(|m| m.len()) == std::fs::metadata(&vanilla_jar).ok().map(|m| m.len());
        if !up_to_date {
            ensure_parent(&child_jar).at(&child_jar)?;
            let _ = std::fs::remove_file(&child_jar);
            if std::fs::hard_link(&vanilla_jar, &child_jar).is_err() {
                std::fs::copy(&vanilla_jar, &child_jar).at(&child_jar)?;
            }
        }
        child_jar
    } else { vanilla_jar };
    plan.classpath.push(client_jar);

    // Natives.
    report(Stage::Natives, None);
    let natives_dir = paths.natives(&version.id);
    let _ = std::fs::remove_dir_all(&natives_dir);
    std::fs::create_dir_all(&natives_dir).at(&natives_dir)?;
    for (jar, excludes) in &plan.extract { extract_natives(jar, &natives_dir, excludes)?; }

    // Assets.
    report(Stage::Assets, None);
    let mut assets_index = None;
    if let Some(ai) = &version.asset_index {
        let index_path = paths.asset_index(&ai.id);
        download_all(http, vec![Job::new(&ai.url, &index_path).sha1(ai.sha1.clone()).size(ai.size)], 1, None).await?;
        let index: AssetIndex = read_json(&index_path)?;
        let jobs = index.objects.values().map(|o| {
            Job::new(format!("{}/{}/{}", meta::RESOURCES_URL, &o.hash[..2], o.hash), paths.asset_object(&o.hash))
                .sha1(Some(o.hash.clone())).size(Some(o.size))
        }).collect();
        let pcb = stage.clone().map(|cb| std::sync::Arc::new(move |pr| cb(Stage::Assets, Some(pr))) as ProgressFn);
        download_all(http, jobs, concurrency, pcb).await?;
        if index.is_virtual {
            let vdir = paths.assets().join("virtual").join(&ai.id);
            for (name, o) in &index.objects {
                let dest = vdir.join(name);
                if dest.exists() { continue; }
                ensure_parent(&dest).at(&dest)?;
                std::fs::copy(paths.asset_object(&o.hash), &dest).at(&dest)?;
            }
        }
        assets_index = Some(index);
    }

    let needs_rosetta = needs_rosetta(&version);

    report(Stage::Done, None);
    Ok(Resolved { version, jar_id, classpath: plan.classpath, natives_dir, needs_rosetta, assets_index })
}
