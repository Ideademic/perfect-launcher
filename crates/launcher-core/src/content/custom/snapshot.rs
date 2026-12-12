//! A local copy of a custom source's files, so searching, listing versions and
//! recognising files by hash need no network. Refreshing re-reads
//! `index.json` (with ETag / Last-Modified) and only the projects whose
//! `date_modified` changed.

use super::format::{self, DepTarget, Index, IndexHit, Problem, Project, SourceMeta, Version};
use super::host::{fetch, FetchError, Fetched, Location};
use crate::content::browse::{pretty_tag, License, Link, ProjectPage};
use crate::content::{loader_slug, Compat, FileRef, Hit, Kind, ProjectInfo, ProjectRef, SearchQuery, Sort, Source};
use crate::http::Http;
use crate::instance::LoaderKind;
use crate::{Error, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Largest repository icon inlined into the snapshot.
const MAX_ICON: usize = 256 * 1024;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Snapshot {
    pub meta: SourceMeta,
    /// The last refresh that worked.
    #[serde(default)]
    pub refreshed: Option<DateTime<Utc>>,
    /// The last time a refresh was tried.
    #[serde(default)]
    pub checked: Option<DateTime<Utc>>,
    /// Why the last refresh failed, as a sentence.
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub index_etag: Option<String>,
    #[serde(default)]
    pub index_modified: Option<String>,
    #[serde(default)]
    pub hits: Vec<IndexHit>,
    /// Usable projects by id.
    #[serde(default)]
    pub projects: BTreeMap<String, Entry>,
    /// What the last refresh found wrong (projects with errors are left out).
    #[serde(default)]
    pub problems: Vec<Problem>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Entry {
    /// The index's `date_modified` when this was read.
    pub stamp: String,
    pub project: Project,
    pub versions: Vec<Version>,
    /// The icon as a URL the UI can show (a repository icon, inlined).
    #[serde(default)]
    pub icon: Option<String>,
}

/// A sentence for a failed read of `file` from source `name`.
pub fn describe(name: &str, file: &str, e: &FetchError, keyed: bool) -> String {
    match e {
        FetchError::Denied if keyed => format!("{name} refused the API key. Check that it's right and can read the repository."),
        FetchError::Denied => format!("{name} needs an API key: the repository is private."),
        FetchError::NotFound if keyed => format!("{file} wasn't found in {name}. Check the address, the branch and that the API key can read the repository."),
        FetchError::NotFound => format!("{file} wasn't found in {name}. Check the address and the branch; if the repository is private, add an API key."),
        FetchError::Other(m) => format!("Couldn't read {file} from {name}: {m}"),
    }
}

async fn read_json<T: serde::de::DeserializeOwned>(http: &Http, loc: &Location, key: Option<&str>, name: &str, file: &str) -> Result<T> {
    match fetch(http, loc, key, file, None, None).await {
        Ok(Fetched::Body { bytes, .. }) => serde_json::from_slice(&bytes).map_err(|e| Error::Other(format!("{file} in {name} isn't valid: {e}"))),
        Ok(Fetched::NotModified) => Err(Error::Other(format!("Couldn't read {file} from {name}."))),
        Err(e) => Err(Error::Other(describe(name, file, &e, key.is_some()))),
    }
}

impl Snapshot {
    /// Read the source again, reusing `prev`'s projects whose `date_modified`
    /// didn't change. Fatal problems (no access, no source.json or index.json)
    /// are errors; a broken project is left out and listed in `problems`.
    pub async fn refresh(http: &Http, loc: &Location, key: Option<&str>, name: &str, prev: Option<&Snapshot>) -> Result<Snapshot> {
        let meta: SourceMeta = read_json(http, loc, key, name, "source.json").await?;
        let mut problems = format::check_meta(&meta);
        if problems.iter().any(Problem::is_error) {
            return Err(Error::Other(format!("{name} isn't a valid source: {}", problems.iter().filter(|p| p.is_error()).map(|p| p.message.clone()).collect::<Vec<_>>().join(" "))));
        }
        let usable_prev = prev.filter(|p| p.refreshed.is_some());
        let (etag, modified) = usable_prev.map(|p| (p.index_etag.as_deref(), p.index_modified.as_deref())).unwrap_or((None, None));
        let (hits, index_etag, index_modified) = match fetch(http, loc, key, "index.json", etag, modified).await {
            Ok(Fetched::NotModified) => {
                let p = usable_prev.unwrap();
                (p.hits.clone(), p.index_etag.clone(), p.index_modified.clone())
            }
            Ok(Fetched::Body { bytes, etag, modified }) => {
                let ix: Index = serde_json::from_slice(&bytes).map_err(|e| Error::Other(format!("index.json in {name} isn't valid: {e}")))?;
                let ip = format::check_index(&ix);
                if let Some(bad) = ip.iter().find(|p| p.is_error() && p.message.contains("\"format\"")) {
                    return Err(Error::Other(format!("{name} isn't a valid source: {}", bad.message)));
                }
                problems.extend(ip);
                (ix.projects, etag, modified)
            }
            Err(e) => return Err(Error::Other(describe(name, "index.json", &e, key.is_some()))),
        };

        // Projects with a bad id or type in the index are skipped.
        let mut seen = HashSet::new();
        let wanted: Vec<&IndexHit> = hits.iter()
            .filter(|h| format::valid_project_id(&h.project_id) && format::PROJECT_TYPES.contains(&h.project_type.as_str()) && seen.insert(h.project_id.clone()))
            .collect();
        let same: HashSet<&str> = wanted.iter().map(|h| h.project_id.as_str()).collect();

        use futures::StreamExt;
        let jobs: Vec<(&IndexHit, Option<Entry>)> = wanted.iter().map(|h| (*h, usable_prev.and_then(|p| p.projects.get(&h.project_id)).filter(|e| !h.date_modified.is_empty() && e.stamp == h.date_modified).cloned())).collect();
        let fetched: Vec<(String, std::result::Result<Entry, Vec<Problem>>)> = futures::stream::iter(
            jobs.into_iter().map(|(h, reused)| read_project(http, loc, key, name, h, reused)).collect::<Vec<_>>()).buffer_unordered(8).collect().await;

        let mut projects = BTreeMap::new();
        for (id, r) in fetched {
            match r {
                Ok(mut e) => {
                    let hit = wanted.iter().find(|h| h.project_id == id).unwrap();
                    let p = format::check_project(hit, &e.project, &e.versions, &same);
                    let broken = p.iter().any(|p| p.is_error());
                    problems.extend(p);
                    if broken {
                        // Keep the version that worked before, if any.
                        if let Some(old) = usable_prev.and_then(|s| s.projects.get(&id)) { projects.insert(id, old.clone()); }
                        continue;
                    }
                    if e.icon.is_none() { e.icon = icon(http, loc, key, &e.project).await; }
                    projects.insert(id, e);
                }
                Err(p) => {
                    problems.extend(p);
                    if let Some(old) = usable_prev.and_then(|s| s.projects.get(&id)) { projects.insert(id, old.clone()); }
                }
            }
        }
        let now = Utc::now();
        Ok(Snapshot { meta, refreshed: Some(now), checked: Some(now), error: None, index_etag, index_modified, hits, projects, problems })
    }

    fn entry(&self, project: &str) -> Option<&Entry> {
        self.projects.get(project).or_else(|| {
            let p = project.to_lowercase();
            self.projects.values().find(|e| e.project.slug.to_lowercase() == p)
        })
    }

    /// Minecraft versions and loaders of a project: its own lists plus its versions'.
    fn tags(e: &Entry) -> (HashSet<&str>, HashSet<&str>) {
        let mut mc: HashSet<&str> = e.project.game_versions.iter().map(String::as_str).collect();
        let mut loaders: HashSet<&str> = e.project.loaders.iter().map(String::as_str).collect();
        for v in &e.versions {
            mc.extend(v.game_versions.iter().map(String::as_str));
            loaders.extend(v.loaders.iter().map(String::as_str));
        }
        (mc, loaders)
    }

    fn is_kind(e: &Entry, kind: Kind) -> bool {
        let (_, loaders) = Self::tags(e);
        let datapack_only = !loaders.is_empty() && loaders.iter().all(|l| *l == "datapack");
        match (kind, e.project.project_type.as_str()) {
            (Kind::Modpack, t) => t == "modpack",
            (Kind::ResourcePack, t) => t == "resourcepack",
            (Kind::Shader, t) => t == "shader",
            (Kind::DataPack, t) => t == "datapack" || (t == "mod" && loaders.contains("datapack")),
            (Kind::Mod, t) => t == "mod" && !datapack_only,
        }
    }

    /// The project's page: its source_url or wiki, else the source's page.
    fn page(e: &Entry, fallback: &str) -> String {
        e.project.source_url.clone().or_else(|| e.project.wiki_url.clone()).filter(|u| u.starts_with("https://")).unwrap_or_else(|| fallback.to_string())
    }

    fn hit(&self, e: &Entry, source: &Source, page: &str) -> Hit {
        let ix = self.hits.iter().find(|h| h.project_id == e.project.id);
        Hit {
            source: source.clone(), id: e.project.id.clone(), slug: e.project.slug.clone(), title: e.project.title.clone(),
            summary: e.project.description.clone(),
            author: if e.project.author.is_empty() { ix.map(|h| h.author.clone()).unwrap_or_default() } else { e.project.author.clone() },
            icon: e.icon.clone().or_else(|| e.project.icon_url.clone().filter(|u| u.starts_with("https://") || u.starts_with("data:image/"))),
            downloads: e.project.downloads.max(ix.map(|h| h.downloads).unwrap_or(0)), url: Self::page(e, page), others: vec![],
            platform: format::platform_of(e.project.platform.as_deref()), native: e.versions.iter().any(|v| v.native),
        }
    }

    /// A project's categories: its own and the index's.
    fn categories_of<'a>(&'a self, e: &'a Entry) -> HashSet<&'a str> {
        let ix = self.hits.iter().find(|h| h.project_id == e.project.id);
        e.project.categories.iter().chain(ix.into_iter().flat_map(|h| h.categories.iter())).map(String::as_str).collect()
    }

    /// Every category used by projects of `kind`, sorted.
    pub fn categories(&self, kind: Kind) -> Vec<String> {
        let mut all: Vec<String> = self.projects.values().filter(|e| Self::is_kind(e, kind))
            .flat_map(|e| self.categories_of(e).into_iter().map(String::from).collect::<Vec<_>>())
            .filter(|c| !c.trim().is_empty()).collect();
        all.sort_by_key(|c| c.to_lowercase());
        all.dedup();
        all
    }

    /// A project's page details (description is Markdown).
    pub fn entry_of(&self, project: &str) -> Option<&Entry> { self.entry(project) }

    /// A project's page as Browse shows it (`name`: the source's name, for the error).
    pub fn project_page(&self, source: &Source, name: &str, project: &str) -> Result<ProjectPage> {
        let e = self.entry(project).ok_or_else(|| Error::Other(format!("{name} doesn't have this project any more.")))?;
        let p = &e.project;
        let mut links = vec![];
        let https = |u: &Option<String>| u.clone().filter(|u| u.starts_with("https://"));
        if let Some(u) = https(&p.source_url) { links.push(Link { kind: "source".into(), url: u }); }
        if let Some(u) = https(&p.issues_url) { links.push(Link { kind: "issues".into(), url: u }); }
        if let Some(u) = https(&p.wiki_url) { links.push(Link { kind: "wiki".into(), url: u }); }
        if let Some(u) = https(&p.discord_url) { links.push(Link { kind: "discord".into(), url: u }); }
        let updated = e.versions.iter().map(|v| v.date_published.as_str()).max().unwrap_or(p.updated.as_str()).to_string();
        Ok(ProjectPage {
            source: source.clone(), id: p.id.clone(), slug: p.slug.clone(), title: p.title.clone(), summary: p.description.clone(),
            author: p.author.clone(), icon: self.icon_of(&p.id), body: p.body.clone(), body_format: "markdown".into(), gallery: vec![], links,
            categories: p.categories.iter().map(|c| pretty_tag(c)).collect(), downloads: p.downloads, followers: None,
            published: p.published.clone(), updated,
            license: p.license.as_ref().filter(|l| !l.id.is_empty() || !l.name.is_empty()).map(|l| License { id: l.id.clone(), name: l.name.clone(), url: l.url.clone() }),
            client_side: p.client_side.clone(), server_side: p.server_side.clone(), notices: vec![],
        })
    }

    /// A version's changelog (Markdown), "" when it has none.
    pub fn changelog(&self, project: &str, version: &str) -> Option<String> {
        self.entry(project)?.versions.iter().find(|v| v.id == version).map(|v| v.changelog.clone())
    }

    /// The project with this id or slug as a search hit, when it's of `kind`.
    pub fn hit_of_kind(&self, source: &Source, page: &str, project: &str, kind: Kind) -> Option<Hit> {
        self.entry(project).filter(|e| Self::is_kind(e, kind)).map(|e| self.hit(e, source, page))
    }

    /// One project as a search hit.
    pub fn project_hit(&self, source: &Source, page: &str, project: &str) -> Option<Hit> { self.entry(project).map(|e| self.hit(e, source, page)) }

    /// Search like Modrinth does: by kind, Minecraft version, loader (mods
    /// and modpacks) and words in the title, slug, summary or author.
    pub fn search(&self, source: &Source, page: &str, q: &SearchQuery) -> (Vec<Hit>, u64) {
        let words: Vec<String> = q.text.to_lowercase().split_whitespace().map(String::from).collect();
        let want_loaders: Vec<&str> = match q.loader.filter(|_| matches!(q.kind, Kind::Mod | Kind::Modpack)) {
            Some(LoaderKind::Quilt) => vec!["quilt", "fabric"],
            Some(k) => loader_slug(k).into_iter().collect(),
            None => vec![],
        };
        let want_tags: Vec<&str> = q.categories.get(source).into_iter().flatten().map(String::as_str).collect();
        let mut found: Vec<(u32, &Entry)> = self.projects.values().filter(|e| Self::is_kind(e, q.kind) && format::platform_of(e.project.platform.as_deref()) == q.platform).filter_map(|e| {
            if !want_tags.is_empty() {
                let has = self.categories_of(e);
                if !want_tags.iter().all(|t| has.contains(t)) { return None; }
            }
            let (mc, loaders) = Self::tags(e);
            if let Some(v) = &q.minecraft && !mc.is_empty() && !mc.contains(v.as_str()) { return None; }
            if !want_loaders.is_empty() && !loaders.is_empty() && !want_loaders.iter().any(|l| loaders.contains(l)) { return None; }
            let title = e.project.title.to_lowercase();
            let hay = format!("{title} {} {} {}", e.project.slug.to_lowercase(), e.project.description.to_lowercase(), e.project.author.to_lowercase());
            if !words.iter().all(|w| hay.contains(w.as_str())) { return None; }
            let text = q.text.trim().to_lowercase();
            let score = if text.is_empty() { 0 } else if title == text { 3 } else if title.starts_with(&text) { 2 } else if title.contains(&text) { 1 } else { 0 };
            Some((score, e))
        }).collect();
        let updated = |e: &Entry| e.versions.iter().map(|v| v.date_published.as_str()).max().unwrap_or(e.project.updated.as_str()).to_string();
        match q.sort() {
            Sort::Downloads => found.sort_by_key(|(_, e)| std::cmp::Reverse(e.project.downloads)),
            Sort::Updated => found.sort_by_key(|(_, e)| std::cmp::Reverse(updated(e))),
            Sort::Relevance => found.sort_by_key(|(s, e)| (std::cmp::Reverse(*s), std::cmp::Reverse(e.project.downloads))),
        }
        let total = found.len() as u64;
        let hits = found.into_iter().skip(q.offset as usize).take(q.limit.clamp(1, 100) as usize).map(|(_, e)| self.hit(e, source, page)).collect();
        (hits, total)
    }

    fn file_ref(e: &Entry, v: &Version, source: &Source, page: &str, datapack: bool) -> Option<FileRef> {
        let zip = if datapack { v.files.iter().find(|f| f.filename.ends_with(".zip")) } else { None };
        let f = zip.or(v.files.iter().find(|f| f.primary)).or(v.files.first())?;
        let required = v.dependencies.iter().filter(|d| d.dependency_type == "required");
        Some(FileRef {
            source: source.clone(), project_id: v.project_id.clone(), version_id: v.id.clone(),
            version_name: if v.version_number.is_empty() { v.name.clone() } else { v.version_number.clone() },
            filename: f.filename.clone(), url: Some(f.url.clone()),
            sha1: f.hashes.sha1.clone().filter(|h| !h.is_empty()).map(|h| h.to_lowercase()),
            sha512: f.hashes.sha512.clone().filter(|h| !h.is_empty()).map(|h| h.to_lowercase()),
            size: Some(f.size).filter(|s| *s > 0),
            required_deps: required.clone().filter_map(|d| match d.target()? { DepTarget::Same(id) => Some(id), _ => None }).collect(),
            external_deps: required.filter_map(|d| match d.target()? {
                DepTarget::Modrinth(id) => Some(ProjectRef { source: Source::Modrinth, id }),
                DepTarget::CurseForge(id) => Some(ProjectRef { source: Source::CurseForge, id }),
                DepTarget::Same(_) => None,
            }).collect(),
            page: Self::page(e, page), published: v.date_published.clone(), game_versions: v.game_versions.clone(), loaders: v.loaders.clone(),
            sha256: f.hashes.sha256.clone().filter(|h| !h.is_empty()).map(|h| h.to_lowercase()), native: v.native,
        })
    }

    /// Versions of a project that fit `compat`, newest first.
    pub fn versions(&self, source: &Source, page: &str, project: &str, compat: Option<Compat<'_>>, kind: Kind) -> Result<Vec<FileRef>> {
        let e = self.entry(project).ok_or_else(|| Error::Other(format!("{} doesn't have the project {project} any more.", self.meta.name)))?;
        let datapack = kind == Kind::DataPack;
        if let Some(c) = compat && !crate::content::platform_fits(format::platform_of(e.project.platform.as_deref()), c.platform, kind) { return Ok(vec![]); }
        let mut out: Vec<FileRef> = e.versions.iter().filter(|v| {
            if let Some(c) = compat {
                if let Some(mc) = c.minecraft && !v.game_versions.is_empty() && !v.game_versions.iter().any(|g| g == mc) { return false; }
                let ok = |l: &str| v.loaders.iter().any(|x| x == l);
                match c.loader {
                    Some(LoaderKind::Quilt) if !v.loaders.is_empty() && !(ok("quilt") || ok("fabric")) => return false,
                    Some(k) if k != LoaderKind::Quilt && !v.loaders.is_empty() && !loader_slug(k).is_some_and(ok) => return false,
                    _ => {}
                }
            }
            // A project with both mod jars and data pack zips: the "datapack" loader picks the zips.
            if datapack && e.project.project_type != "datapack" { return v.loaders.iter().any(|l| l == "datapack"); }
            true
        }).filter_map(|v| Self::file_ref(e, v, source, page, datapack)).collect();
        crate::content::sort_newest_first(&mut out);
        Ok(out)
    }

    /// One version by id.
    pub fn version(&self, source: &Source, page: &str, version: &str) -> Result<FileRef> {
        for e in self.projects.values() {
            if let Some(v) = e.versions.iter().find(|v| v.id == version) {
                let datapack = !v.loaders.is_empty() && v.loaders.iter().all(|l| l == "datapack");
                return Self::file_ref(e, v, source, page, datapack).ok_or_else(|| Error::Other("That version has no files to download.".into()));
            }
        }
        Err(Error::Other(format!("{} doesn't have that version any more.", self.meta.name)))
    }

    pub fn info(&self, project: &str) -> Result<ProjectInfo> {
        let e = self.entry(project).ok_or_else(|| Error::Other(format!("{} doesn't have the project {project} any more.", self.meta.name)))?;
        let kind = match e.project.project_type.as_str() {
            "resourcepack" => Kind::ResourcePack, "shader" => Kind::Shader, "modpack" => Kind::Modpack, "datapack" => Kind::DataPack,
            _ if Self::is_kind(e, Kind::DataPack) && !Self::is_kind(e, Kind::Mod) => Kind::DataPack,
            _ => Kind::Mod,
        };
        Ok(ProjectInfo { title: e.project.title.clone(), slug: e.project.slug.clone(), kind })
    }

    pub fn icon_of(&self, project: &str) -> Option<String> {
        let e = self.entry(project)?;
        e.icon.clone().or_else(|| e.project.icon_url.clone().filter(|u| u.starts_with("https://") || u.starts_with("data:image/")))
    }

    /// Files this source has, by SHA-1 or SHA-512 (lowercase hex).
    pub fn hashes(&self) -> HashMap<String, (String, String)> { format::hash_index(self.projects.values().flat_map(|e| e.versions.iter())) }

    /// What a file with one of `hashes` is: (project id, version id, version name, title, requires).
    pub fn known(&self, index: &HashMap<String, (String, String)>, hashes: &[&str]) -> Option<super::super::modrinth::Known> {
        let (pid, vid) = hashes.iter().find_map(|h| index.get(&h.to_lowercase()))?;
        let e = self.projects.get(pid)?;
        let v = e.versions.iter().find(|v| &v.id == vid)?;
        let requires = v.dependencies.iter().filter(|d| d.dependency_type == "required").filter_map(|d| match d.target()? {
            DepTarget::Same(id) => Some(id),
            DepTarget::Modrinth(id) => Some(format!("modrinth:{id}")),
            DepTarget::CurseForge(id) => Some(format!("curseforge:{id}")),
        }).collect();
        Some(super::super::modrinth::Known { project_id: pid.clone(), version_id: vid.clone(), version_name: v.version_number.clone(), title: e.project.title.clone(), requires })
    }

    /// The download URL of a file this source has, by hash.
    pub fn url_of(&self, sha1: &str, sha512: &str) -> Option<String> {
        self.projects.values().flat_map(|e| e.versions.iter()).flat_map(|v| v.files.iter()).find(|f| {
            f.hashes.sha1.as_deref().is_some_and(|h| h.eq_ignore_ascii_case(sha1)) || f.hashes.sha512.as_deref().is_some_and(|h| h.eq_ignore_ascii_case(sha512))
        }).map(|f| f.url.clone())
    }
}

/// Read one project's two files (or take the copy that's still current).
async fn read_project(http: &Http, loc: &Location, key: Option<&str>, name: &str, h: &IndexHit, reused: Option<Entry>) -> (String, std::result::Result<Entry, Vec<Problem>>) {
    if let Some(e) = reused { return (h.project_id.clone(), Ok(e)); }
    let pf = format!("projects/{}.json", h.project_id);
    let vf = format!("projects/{}/versions.json", h.project_id);
    let (p, v) = futures::join!(fetch(http, loc, key, &pf, None, None), fetch(http, loc, key, &vf, None, None));
    let body = |r: std::result::Result<Fetched, FetchError>, file: &str| -> std::result::Result<Vec<u8>, Problem> {
        match r {
            Ok(Fetched::Body { bytes, .. }) => Ok(bytes),
            Ok(Fetched::NotModified) => Err(Problem::error(file, "The server sent nothing.")),
            Err(e) => Err(Problem::error(file, describe(name, file, &e, key.is_some()))),
        }
    };
    let project = body(p, &pf).and_then(|b| serde_json::from_slice::<Project>(&b).map_err(|e| Problem::error(&pf, format!("Not a valid project: {e}"))));
    let versions = body(v, &vf).and_then(|b| serde_json::from_slice::<Vec<Version>>(&b).map_err(|e| Problem::error(&vf, format!("Not a valid version list: {e}"))));
    match (project, versions) {
        (Ok(project), Ok(versions)) => (h.project_id.clone(), Ok(Entry { stamp: h.date_modified.clone(), project, versions, icon: None })),
        (p, v) => (h.project_id.clone(), Err([p.err(), v.err()].into_iter().flatten().collect())),
    }
}

/// A project's icon the UI can show: https:// and data: URLs as they are; a
/// path in the repository is read (with the key) and inlined.
async fn icon(http: &Http, loc: &Location, key: Option<&str>, p: &Project) -> Option<String> {
    let i = p.icon_url.as_deref().filter(|i| !i.is_empty())?;
    if i.starts_with("https://") || i.starts_with("data:image/") { return Some(i.to_string()); }
    if !crate::content::modpack::safe_rel(i) { return None; }
    let Ok(Fetched::Body { bytes, .. }) = fetch(http, loc, key, i, None, None).await else { return None };
    if bytes.len() > MAX_ICON { return None; }
    Some(crate::content::icons::data_url(i, &bytes))
}
