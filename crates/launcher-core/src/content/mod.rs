//! Mods, resource packs, shaders and modpacks from Modrinth and CurseForge,
//! behind one set of types so the UI shows a single combined list.

pub mod curseforge;
pub mod export;
pub mod modpack;
pub mod modrinth;

use crate::download::{download_all, Job};
use crate::error::IoCtx;
use crate::http::Http;
use crate::instance::{Instance, LoaderKind};
use crate::paths::Paths;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source { Modrinth, CurseForge }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind { Mod, Modpack, ResourcePack, Shader }

impl Kind {
    pub fn folder(&self) -> &'static str {
        match self { Kind::Mod => "mods", Kind::ResourcePack => "resourcepacks", Kind::Shader => "shaderpacks", Kind::Modpack => "" }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchQuery {
    pub text: String,
    pub kind: Kind,
    pub minecraft: Option<String>,
    pub loader: Option<LoaderKind>,
    pub offset: u32,
    pub limit: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Hit {
    pub source: Source,
    pub id: String,
    pub slug: String,
    pub title: String,
    pub summary: String,
    pub author: String,
    pub icon: Option<String>,
    pub downloads: u64,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SearchResults {
    pub hits: Vec<Hit>,
    pub total: u64,
    /// Per-source problems (e.g. CurseForge key missing); the other source still returns.
    pub notices: Vec<String>,
}

/// A downloadable file for a specific project version.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileRef {
    pub source: Source,
    pub project_id: String,
    pub version_id: String,
    pub version_name: String,
    pub filename: String,
    /// None when the author blocks third-party downloads (CurseForge).
    pub url: Option<String>,
    pub sha1: Option<String>,
    pub size: Option<u64>,
    pub required_deps: Vec<String>,
    pub page: String,
}

/// What's installed in an instance, so we can show, update and remove it.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Manifest { pub items: Vec<Installed> }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Installed {
    pub source: Source,
    pub project_id: String,
    pub version_id: String,
    pub version_name: String,
    pub title: String,
    pub kind: Kind,
    pub path: String,
    #[serde(default)]
    pub dependency: bool,
    /// Kept at its current version: updates skip it.
    #[serde(default)]
    pub locked: bool,
}

/// A file in a content folder that the launcher didn't install.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalFile { pub name: String, pub kind: Kind, pub path: String }

/// Fill in project ids for Modrinth pack files we only know by path, by
/// looking up their hashes. Best effort: files Modrinth doesn't know stay as they are.
pub(crate) async fn identify_modrinth(http: &Http, manifest: &mut Manifest, game_dir: &std::path::Path) -> bool {
    let unknown: Vec<(usize, String)> = manifest.items.iter().enumerate()
        .filter(|(_, i)| i.source == Source::Modrinth && i.project_id.is_empty())
        .filter_map(|(n, i)| crate::download::sha1_file(&game_dir.join(&i.path)).ok().map(|h| (n, h.to_lowercase())))
        .collect();
    if unknown.is_empty() { return false; }
    let hashes: Vec<String> = unknown.iter().map(|(_, h)| h.clone()).collect();
    let Ok(known) = modrinth::identify(http, &hashes).await else { return false };
    let mut changed = false;
    for (n, h) in unknown {
        let Some(k) = known.get(&h) else { continue };
        // A pack can list the same project twice; keep one entry per project.
        if manifest.has(Source::Modrinth, &k.project_id) { continue; }
        let item = &mut manifest.items[n];
        item.project_id = k.project_id.clone();
        item.version_id = k.version_id.clone();
        item.version_name = k.version_name.clone();
        if !k.title.is_empty() { item.title = k.title.clone(); }
        changed = true;
    }
    changed
}

/// A newer version of something installed.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Update {
    pub source: Source,
    pub project_id: String,
    pub title: String,
    pub current: String,
    pub latest: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct UpdateCheck {
    pub updates: Vec<Update>,
    /// Per-source problems (e.g. CurseForge key missing); the rest is still checked.
    pub notices: Vec<String>,
}

impl Manifest {
    fn file(paths: &Paths, inst: &Instance) -> std::path::PathBuf { paths.instance_dir(&inst.id).join("content.json") }
    pub fn load(paths: &Paths, inst: &Instance) -> Self {
        std::fs::read(Self::file(paths, inst)).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default()
    }
    pub fn save(&self, paths: &Paths, inst: &Instance) -> Result<()> {
        let f = Self::file(paths, inst);
        std::fs::write(&f, serde_json::to_vec_pretty(self).unwrap()).at(&f)
    }
    pub fn has(&self, source: Source, project: &str) -> bool {
        self.items.iter().any(|i| i.source == source && i.project_id == project)
    }
    /// Files in the content folders that weren't installed from Modrinth or
    /// CurseForge (or a modpack): the person put them there.
    pub fn local_files(&self, paths: &Paths, inst: &Instance) -> Vec<LocalFile> {
        let game = inst.game_dir(paths);
        let known: HashSet<&str> = self.items.iter().map(|i| i.path.as_str()).collect();
        let mut out = vec![];
        for kind in [Kind::Mod, Kind::ResourcePack, Kind::Shader] {
            let Ok(rd) = std::fs::read_dir(game.join(kind.folder())) else { continue };
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') { continue; }
                let is_file = e.file_type().map(|t| t.is_file()).unwrap_or(false);
                // Mods are jars; packs and shaders can be zips or folders.
                if kind == Kind::Mod && !(is_file && (name.ends_with(".jar") || name.ends_with(".jar.disabled"))) { continue; }
                let rel = format!("{}/{name}", kind.folder());
                if !known.contains(rel.as_str()) { out.push(LocalFile { name, kind, path: rel }); }
            }
        }
        out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        out
    }

    pub fn set_locked(paths: &Paths, inst: &Instance, source: Source, project: &str, locked: bool) -> Result<()> {
        let mut m = Self::load(paths, inst);
        for i in m.items.iter_mut().filter(|i| i.source == source && i.project_id == project) { i.locked = locked; }
        m.save(paths, inst)
    }
}

/// "Site: error", unless the error already names the site.
fn prefixed(site: &str, e: impl std::fmt::Display) -> String {
    let e = e.to_string();
    if e.starts_with(site) { e } else { format!("{site}: {e}") }
}

pub struct Content { pub http: Http, pub curseforge_key: Option<String> }

impl Content {
    fn cf(&self) -> Result<curseforge::Client<'_>> {
        match self.curseforge_key.as_deref().filter(|k| !k.is_empty()) {
            Some(k) => Ok(curseforge::Client { http: &self.http, key: k }),
            None => Err(Error::Other("CurseForge needs an API key (Settings → Advanced).".into())),
        }
    }

    /// Search both sites at once and interleave results by popularity so
    /// neither site dominates the first page.
    pub async fn search(&self, q: &SearchQuery) -> SearchResults {
        let mr = modrinth::search(&self.http, q);
        let cf = async { match self.cf() { Ok(c) => c.search(q).await, Err(e) => Err(e) } };
        let (mr, cf) = futures::join!(mr, cf);
        let mut out = SearchResults::default();
        let mut lists = vec![];
        match mr { Ok((h, t)) => { out.total += t; lists.push(h) } Err(e) => out.notices.push(prefixed("Modrinth", e)) }
        match cf { Ok((h, t)) => { out.total += t; lists.push(h) } Err(e) => out.notices.push(prefixed("CurseForge", e)) }
        let max = lists.iter().map(Vec::len).max().unwrap_or(0);
        for i in 0..max { for l in &lists { if let Some(h) = l.get(i) { out.hits.push(h.clone()); } } }
        out
    }

    pub async fn versions(&self, source: Source, project: &str, inst: Option<&Instance>) -> Result<Vec<FileRef>> {
        match source {
            Source::Modrinth => modrinth::versions(&self.http, project, inst).await,
            Source::CurseForge => self.cf()?.files(project, inst).await,
        }
    }

    /// Install a project (and its required dependencies) into an instance.
    /// Returns files that must be downloaded by hand (author disallows
    /// third-party downloads) as (title, page url).
    pub async fn install(&self, paths: &Paths, inst: &Instance, source: Source, project: &str, title: &str, kind: Kind) -> Result<Vec<(String, String)>> {
        self.install_many(paths, inst, source, vec![(project.to_string(), title.to_string(), false)], kind).await
    }

    /// Install each (project, title, is_dependency) at its newest version,
    /// replacing what's there, plus any required dependencies not yet installed.
    async fn install_many(&self, paths: &Paths, inst: &Instance, source: Source, roots: Vec<(String, String, bool)>, kind: Kind) -> Result<Vec<(String, String)>> {
        let mut manifest = Manifest::load(paths, inst);
        let mut manual = vec![];
        let forced: HashSet<String> = roots.iter().map(|r| r.0.clone()).collect();
        let mut queue = roots;
        let mut seen = HashSet::new();
        let mut jobs = vec![];
        let game_dir = inst.game_dir(paths);
        while let Some((pid, ptitle, is_dep)) = queue.pop() {
            if !seen.insert(pid.clone()) { continue; }
            if is_dep && !forced.contains(&pid) && manifest.has(source, &pid) { continue; }
            let files = self.versions(source, &pid, Some(inst)).await?;
            let Some(f) = files.into_iter().next() else {
                if is_dep { continue; }
                return Err(Error::Other(format!("{ptitle} has no version for Minecraft {} with {:?}.", inst.minecraft, inst.loader.kind)));
            };
            // Remove an older version of the same project first, keeping its lock and kind.
            let mut locked = false;
            let mut kind = kind;
            if let Some(old) = manifest.items.iter().position(|i| i.source == source && i.project_id == pid) {
                let old = manifest.items.remove(old);
                let _ = std::fs::remove_file(game_dir.join(&old.path));
                locked = old.locked;
                kind = old.kind;
            }
            let rel = format!("{}/{}", kind.folder(), f.filename);
            match &f.url {
                Some(url) => jobs.push(self.job(url, game_dir.join(&rel), &f)),
                None => manual.push((if is_dep { pid.clone() } else { ptitle.clone() }, f.page.clone())),
            }
            manifest.items.push(Installed {
                source, project_id: pid.clone(), version_id: f.version_id.clone(), version_name: f.version_name.clone(),
                title: ptitle.clone(), kind, path: rel, dependency: is_dep, locked,
            });
            for d in &f.required_deps { queue.push((d.clone(), d.clone(), true)); }
        }
        download_all(&self.http, jobs, 8, None).await?;
        // Fill in titles for dependencies we only knew by id.
        for item in manifest.items.iter_mut().filter(|i| i.dependency && i.title == i.project_id) {
            if let Ok(t) = self.title(item.source, &item.project_id).await { item.title = t; }
        }
        manifest.save(paths, inst)?;
        Ok(manual)
    }

    /// Newer versions of everything installed that isn't locked.
    pub async fn check_updates(&self, paths: &Paths, inst: &Instance) -> UpdateCheck {
        let mut manifest = Manifest::load(paths, inst);
        if identify_modrinth(&self.http, &mut manifest, &inst.game_dir(paths)).await { let _ = manifest.save(paths, inst); }
        let items: Vec<&Installed> = manifest.items.iter().filter(|i| !i.locked && !i.project_id.is_empty()).collect();
        // Eight at a time, so a big pack doesn't flood the sites.
        let mut results = vec![];
        for chunk in items.chunks(8) {
            let rs = futures::future::join_all(chunk.iter().map(|i| self.versions(i.source, &i.project_id, Some(inst)))).await;
            results.extend(chunk.iter().copied().zip(rs));
        }
        let mut out = UpdateCheck::default();
        for (i, r) in results {
            match r {
                Ok(files) => if let Some(f) = files.into_iter().next().filter(|f| f.version_id != i.version_id) {
                    out.updates.push(Update { source: i.source, project_id: i.project_id.clone(), title: i.title.clone(), current: i.version_name.clone(), latest: f.version_name });
                },
                Err(e) => {
                    let n = prefixed(match i.source { Source::Modrinth => "Modrinth", Source::CurseForge => "CurseForge" }, e);
                    if !out.notices.contains(&n) { out.notices.push(n); }
                }
            }
        }
        out.updates.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
        out
    }

    /// Update one project, or everything that isn't locked when `only` is None.
    /// Returns what was updated, per-source problems, and files that must be
    /// downloaded by hand as (title, page url).
    pub async fn update(&self, paths: &Paths, inst: &Instance, only: Option<(Source, &str)>) -> Result<(Vec<Update>, Vec<String>, Vec<(String, String)>)> {
        let mut check = self.check_updates(paths, inst).await;
        if let Some((src, pid)) = only {
            check.updates.retain(|u| u.source == src && u.project_id == pid);
            if check.updates.is_empty() {
                if let Some(n) = check.notices.into_iter().next() { return Err(Error::Other(n)); }
                return Ok((vec![], vec![], vec![]));
            }
            check.notices.clear();
        }
        let manifest = Manifest::load(paths, inst);
        let mut manual = vec![];
        for source in [Source::Modrinth, Source::CurseForge] {
            let roots: Vec<_> = check.updates.iter().filter(|u| u.source == source).filter_map(|u| {
                let item = manifest.items.iter().find(|i| i.source == source && i.project_id == u.project_id)?;
                Some((item.project_id.clone(), item.title.clone(), item.dependency))
            }).collect();
            if roots.is_empty() { continue; }
            manual.extend(self.install_many(paths, inst, source, roots, Kind::Mod).await?);
        }
        Ok((check.updates, check.notices, manual))
    }

    /// CurseForge's CDN wants the API key on downloads too.
    pub(crate) fn job(&self, url: &str, dest: std::path::PathBuf, f: &FileRef) -> Job {
        let mut j = Job::new(url, dest).sha1(f.sha1.clone()).size(f.size);
        if f.source == Source::CurseForge && url.contains("forgecdn.net") {
            if let Some(k) = &self.curseforge_key { j.headers.push(("x-api-key".into(), k.clone())); }
        }
        j
    }

    async fn title(&self, source: Source, project: &str) -> Result<String> {
        match source {
            Source::Modrinth => modrinth::title(&self.http, project).await,
            Source::CurseForge => self.cf()?.title(project).await,
        }
    }

    pub fn remove(&self, paths: &Paths, inst: &Instance, source: Source, project: &str) -> Result<()> {
        let mut m = Manifest::load(paths, inst);
        if let Some(i) = m.items.iter().position(|i| i.source == source && i.project_id == project) {
            let _ = std::fs::remove_file(inst.game_dir(paths).join(&m.items[i].path));
            m.items.remove(i);
        }
        m.save(paths, inst)
    }
}

pub(crate) fn loader_slug(k: LoaderKind) -> Option<&'static str> {
    match k {
        LoaderKind::Vanilla => None,
        LoaderKind::Fabric => Some("fabric"),
        LoaderKind::Quilt => Some("quilt"),
        LoaderKind::Forge => Some("forge"),
        LoaderKind::NeoForge => Some("neoforge"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instance::Loader;

    #[test]
    fn old_manifests_load_unlocked() {
        let m: Manifest = serde_json::from_str(r#"{"items":[{"source":"modrinth","project_id":"P","version_id":"V","version_name":"1.0","title":"T","kind":"mod","path":"mods/a.jar"}]}"#).unwrap();
        assert!(!m.items[0].locked && !m.items[0].dependency);
    }

    #[test]
    fn local_files_are_untracked_ones() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path());
        let inst = Instance::new(&paths, "Test", "1.21.4", Loader { kind: LoaderKind::Fabric, version: None });
        let game = inst.game_dir(&paths);
        for f in ["mods/tracked.jar", "mods/mine.jar", "mods/notes.txt", "mods/.DS_Store", "resourcepacks/pack.zip"] {
            std::fs::create_dir_all(game.join(f).parent().unwrap()).unwrap();
            std::fs::write(game.join(f), b"x").unwrap();
        }
        std::fs::create_dir_all(game.join("resourcepacks/Folder Pack")).unwrap();
        let m = Manifest { items: vec![Installed {
            source: Source::Modrinth, project_id: "P".into(), version_id: "V".into(), version_name: "1".into(),
            title: "Tracked".into(), kind: Kind::Mod, path: "mods/tracked.jar".into(), dependency: false, locked: true,
        }] };
        let names: Vec<String> = m.local_files(&paths, &inst).into_iter().map(|f| f.path).collect();
        assert_eq!(names, ["resourcepacks/Folder Pack", "mods/mine.jar", "resourcepacks/pack.zip"]);
    }
}
