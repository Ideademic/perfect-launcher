//! Mods, resource packs, shaders and modpacks from Modrinth and CurseForge,
//! behind one set of types so the UI shows a single combined list.

pub mod curseforge;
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
        let mut manifest = Manifest::load(paths, inst);
        let mut manual = vec![];
        let mut queue = vec![(project.to_string(), title.to_string(), false)];
        let mut seen = HashSet::new();
        let mut jobs = vec![];
        let game_dir = inst.game_dir(paths);
        while let Some((pid, ptitle, is_dep)) = queue.pop() {
            if !seen.insert(pid.clone()) { continue; }
            if is_dep && manifest.has(source, &pid) { continue; }
            let files = self.versions(source, &pid, Some(inst)).await?;
            let Some(f) = files.into_iter().next() else {
                if is_dep { continue; }
                return Err(Error::Other(format!("{ptitle} has no version for Minecraft {} with {:?}.", inst.minecraft, inst.loader.kind)));
            };
            // Remove an older version of the same project first.
            if let Some(old) = manifest.items.iter().position(|i| i.source == source && i.project_id == pid) {
                let _ = std::fs::remove_file(game_dir.join(&manifest.items[old].path));
                manifest.items.remove(old);
            }
            let rel = format!("{}/{}", kind.folder(), f.filename);
            match &f.url {
                Some(url) => jobs.push(self.job(url, game_dir.join(&rel), &f)),
                None => manual.push((if is_dep { pid.clone() } else { ptitle.clone() }, f.page.clone())),
            }
            manifest.items.push(Installed {
                source, project_id: pid.clone(), version_id: f.version_id.clone(), version_name: f.version_name.clone(),
                title: ptitle.clone(), kind, path: rel, dependency: is_dep,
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
