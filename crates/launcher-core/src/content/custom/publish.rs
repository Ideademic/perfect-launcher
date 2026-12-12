//! Perfect Source Tool's engine: read a source from a GitHub repository,
//! apply edits (source details, a project, a version) to it, check the
//! result with the same validator the launcher uses, and write them back as
//! one commit through the Git Data API (blobs → tree → commit → ref).
//!
//! Edits are staged first as unsaved changes (see [`super::drafts`]: an op
//! log replayed on the source as it is on GitHub, kept on disk) and saved
//! together by [`Session::commit_all`]. `index.json` is regenerated on every
//! commit and changed projects get a fresh `date_modified`, so launchers
//! notice. A branch that moved since the source was loaded is never
//! overwritten ([`super::github::CHANGED`]); [`Session::rebase`] replays the
//! changes on the new commit instead.

use super::format::{self, Index, IndexHit, Problem, Project, SourceMeta, Version, FORMAT};
use super::github::{GitHub, CHANGED};
use super::host::{self, HostKind, Location};
use crate::http::Http;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};

/// Largest icon the tool writes (the launcher inlines repository icons up to 256 KiB).
pub const MAX_ICON: usize = 256 * 1024;

/// `source.json`, keeping fields this launcher doesn't know.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct MetaDoc {
    #[serde(flatten)]
    pub meta: SourceMeta,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// `projects/<id>.json`, keeping unknown fields.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct ProjectDoc {
    #[serde(flatten)]
    pub project: Project,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// An element of `versions.json`, keeping unknown fields.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct VersionDoc {
    #[serde(flatten)]
    pub version: Version,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct DraftProject {
    pub project: ProjectDoc,
    pub versions: Vec<VersionDoc>,
    /// index.json's `date_modified`.
    #[serde(default)]
    pub date_modified: String,
    /// The icon as a URL the tool can show (a repository icon becomes a data: URL). Not written.
    #[serde(default)]
    pub icon: Option<String>,
    /// Why the project's files couldn't be read. Such a project is left as it is.
    #[serde(default)]
    pub broken: Option<String>,
    /// A broken project's index.json entry, written back unchanged.
    #[serde(skip)]
    pub hit: Option<IndexHit>,
}

/// A source as the tool edits it.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Draft {
    pub meta: MetaDoc,
    pub projects: Vec<DraftProject>,
    /// Whether the repository has a source.json yet.
    pub initialized: bool,
}

/// A new icon for a project.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum IconChange { #[default] Keep, Set(Vec<u8>), Remove }

/// One edit (kept in the unsaved changes; its size doesn't matter).
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Edit {
    /// Write source.json, index.json and a README into a repository without them.
    Init { meta: MetaDoc },
    Source { meta: MetaDoc },
    Project {
        project: ProjectDoc,
        #[serde(default)]
        is_new: bool,
        #[serde(skip)]
        icon: Box<IconChange>,
    },
    DeleteProject { id: String },
    /// Add a version (`original_id` None) or replace the one with `original_id`.
    Version {
        project_id: String,
        version: VersionDoc,
        #[serde(default)]
        original_id: Option<String>,
    },
    DeleteVersion { project_id: String, version_id: String },
}

/// What an edit writes: (repository path, new bytes or None to delete).
#[derive(Debug, Clone, Default)]
pub struct Change {
    pub message: String,
    pub writes: Vec<(String, Option<Vec<u8>>)>,
    /// The project the edit was about (its id, which is new for a new project).
    pub project: Option<String>,
    /// The version the edit was about (its id, which is new for a new version).
    pub version: Option<String>,
}

fn pretty<T: Serialize>(v: &T) -> Vec<u8> {
    let mut b = serde_json::to_vec_pretty(v).expect("JSON");
    b.push(b'\n');
    b
}

/// Lowercase letters, digits and '-' (and '.' when `dots`), up to 64.
pub fn slugify(s: &str, dots: bool) -> String {
    let mut out: String = s.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() || (dots && (c == '.' || c == '_')) { c } else { '-' }).collect();
    while out.contains("--") { out = out.replace("--", "-"); }
    let out: String = out.trim_matches(['-', '.']).chars().take(64).collect();
    out.trim_matches(['-', '.']).to_string()
}

/// `base`, or `base-2`, `base-3`… (within 64 characters) until `taken` says no.
fn unique_id(base: &str, taken: impl Fn(&str) -> bool) -> String {
    let base = if base.is_empty() { "project".to_string() } else { base.to_string() };
    if !taken(&base) { return base; }
    (2..).map(|n| { let s = format!("-{n}"); format!("{}{s}", &base[..base.len().min(64 - s.len())]) }).find(|c| !taken(c)).unwrap()
}

/// Sort Minecraft versions: releases by number, oldest first, then anything else in its order.
pub fn sort_game_versions(v: &mut Vec<String>) {
    let mut seen = HashSet::new();
    v.retain(|x| seen.insert(x.clone()));
    let num = |s: &str| s.split('.').all(|p| p.parse::<u64>().is_ok());
    v.sort_by(|a, b| match (num(a), num(b)) {
        (true, true) => super::fileinfo::cmp_mc(a, b),
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        _ => std::cmp::Ordering::Equal,
    });
}

/// The release tag the tool suggests for a day: `MM-DD-YYYY-update`.
pub fn default_tag(day: chrono::NaiveDate) -> String { day.format("%m-%d-%Y-update").to_string() }

/// `name`, or `name-2`, `name-3`… so it isn't in `taken`.
pub fn unique_tag(name: &str, taken: &[String]) -> String {
    if !taken.iter().any(|t| t == name) { return name.to_string(); }
    (2..).map(|n| format!("{name}-{n}")).find(|c| !taken.contains(c)).unwrap()
}

/// A release file name GitHub keeps as it is: letters, digits, `.`, `-`, `_` and `+`.
pub fn asset_name(filename: &str) -> String {
    let s: String = filename.trim().chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+') { c } else { '.' }).collect();
    let s = s.trim_matches('.').to_string();
    if s.is_empty() { "file".into() } else { s }
}

/// `name`, or `name-2.jar`, `name-3.jar`… so no other file in the release has it.
pub fn unique_asset_name(name: &str, taken: &[String]) -> String {
    if !taken.iter().any(|t| t.eq_ignore_ascii_case(name)) { return name.to_string(); }
    let (stem, ext) = match name.rfind('.') { Some(i) if i > 0 => (&name[..i], &name[i..]), _ => (name, "") };
    (2..).map(|n| format!("{stem}-{n}{ext}")).find(|c| !taken.iter().any(|t| t.eq_ignore_ascii_case(c))).unwrap()
}

/// Whether `bytes` is a PNG; its (width, height).
pub fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 24 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" || &bytes[12..16] != b"IHDR" { return None; }
    let n = |i: usize| u32::from_be_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
    Some((n(16), n(20)))
}

/// The README the tool writes when it sets a source up.
pub fn readme(meta: &SourceMeta, repo: &str) -> String {
    let desc = if meta.description.trim().is_empty() { String::new() } else { format!("{}\n\n", meta.description.trim()) };
    format!("# {}\n\n{desc}This is a content source for [Perfect Launcher](https://github.com/LazerThings/perfect-launcher).\n\n\
        To use it, open Perfect Launcher, go to **Settings → Sources → Add source** and paste\n\n```\nhttps://github.com/{repo}\n```\n\n\
        If the repository is private, also paste the read-only API key you were given.\n\n\
        The files follow the format in [SOURCES.md](https://github.com/LazerThings/perfect-launcher/blob/main/SOURCES.md). They're made with Perfect Source Tool.\n",
        meta.name.trim())
}

impl DraftProject {
    pub fn id(&self) -> &str { &self.project.project.id }
    pub(crate) fn title(&self) -> String {
        let p = &self.project.project;
        if p.title.trim().is_empty() { p.id.clone() } else { p.title.trim().to_string() }
    }

    /// The project's Minecraft versions and loaders are its versions'.
    fn refresh(&mut self) {
        if self.broken.is_some() { return; }
        let (mut mc, mut loaders) = (vec![], vec![]);
        for v in &self.versions {
            mc.extend(v.version.game_versions.iter().cloned());
            for l in &v.version.loaders { if !loaders.contains(l) { loaders.push(l.clone()); } }
        }
        if !self.versions.is_empty() {
            sort_game_versions(&mut mc);
            self.project.project.game_versions = mc;
            self.project.project.loaders = loaders;
        }
    }

    fn hit(&self) -> IndexHit {
        if let (Some(_), Some(h)) = (&self.broken, &self.hit) { return h.clone(); }
        let p = &self.project.project;
        let mut versions = p.game_versions.clone();
        for v in &self.versions { versions.extend(v.version.game_versions.iter().cloned()); }
        sort_game_versions(&mut versions);
        IndexHit {
            project_id: p.id.clone(), slug: p.slug.clone(), title: p.title.clone(), description: p.description.clone(), author: p.author.clone(),
            icon_url: p.icon_url.clone().filter(|i| !i.is_empty()), project_type: p.project_type.clone(), downloads: p.downloads,
            categories: p.categories.clone(), versions, date_modified: self.date_modified.clone(), platform: p.platform.clone(),
        }
    }

    fn icon_path(&self) -> Option<String> {
        self.project.project.icon_url.clone().filter(|i| !i.is_empty() && !i.contains("://") && !i.starts_with("data:"))
    }
}

/// index.json for a draft.
pub fn build_index(d: &Draft) -> Index {
    Index { format: FORMAT, projects: d.projects.iter().filter(|p| p.broken.is_none() || p.hit.is_some()).map(DraftProject::hit).collect() }
}

/// Every problem the launcher would report for the draft.
pub fn check(d: &Draft) -> Vec<Problem> {
    let mut p = format::check_meta(&d.meta.meta);
    let ix = build_index(d);
    p.extend(format::check_index(&ix));
    let same: HashSet<&str> = ix.projects.iter().map(|h| h.project_id.as_str()).collect();
    for dp in d.projects.iter().filter(|p| p.broken.is_none()) {
        let hit = dp.hit();
        let versions: Vec<Version> = dp.versions.iter().map(|v| v.version.clone()).collect();
        p.extend(format::check_project(&hit, &dp.project.project, &versions, &same));
    }
    p
}

/// The draft as Perfect Launcher would read it once it's saved (a
/// [`Snapshot`](super::snapshot::Snapshot), like `Snapshot::refresh` makes):
/// projects with errors, bad ids or unknown types are left out, and their
/// problems listed. Perfect Source Tool's "Preview in Browse" shows this with
/// the launcher's own search, project page and versions code.
pub fn snapshot_of(d: &Draft) -> super::snapshot::Snapshot {
    use super::snapshot::{Entry, Snapshot};
    let ix = build_index(d);
    let mut problems = format::check_meta(&d.meta.meta);
    problems.extend(format::check_index(&ix));
    let mut seen = HashSet::new();
    let wanted: Vec<&IndexHit> = ix.projects.iter()
        .filter(|h| format::valid_project_id(&h.project_id) && format::PROJECT_TYPES.contains(&h.project_type.as_str()) && seen.insert(h.project_id.clone()))
        .collect();
    let same: HashSet<&str> = wanted.iter().map(|h| h.project_id.as_str()).collect();
    let mut projects = std::collections::BTreeMap::new();
    for h in &wanted {
        let Some(dp) = d.projects.iter().find(|p| p.id() == h.project_id && p.broken.is_none()) else { continue };
        let versions: Vec<Version> = dp.versions.iter().map(|v| v.version.clone()).collect();
        let p = format::check_project(h, &dp.project.project, &versions, &same);
        let broken = p.iter().any(Problem::is_error);
        problems.extend(p);
        if broken { continue; }
        projects.insert(h.project_id.clone(), Entry { stamp: h.date_modified.clone(), project: dp.project.project.clone(), versions, icon: dp.icon.clone() });
    }
    let now = chrono::Utc::now();
    let hits = ix.projects.clone();
    Snapshot { meta: d.meta.meta.clone(), refreshed: Some(now), checked: Some(now), error: None, index_etag: None, index_modified: None, hits, projects, problems }
}

fn normalize_meta(m: &mut MetaDoc) {
    m.meta.format = FORMAT;
    m.meta.name = m.meta.name.trim().to_string();
    m.meta.description = m.meta.description.trim().to_string();
    m.meta.color = m.meta.color.take().filter(|c| !c.is_empty());
    m.meta.homepage = m.meta.homepage.take().map(|h| h.trim().to_string()).filter(|h| !h.is_empty());
}

fn trim_opt(o: &mut Option<String>) { *o = o.take().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()); }

/// Apply `edit` to `d` (as of `now`, RFC 3339). `author` fills a new project's empty author.
/// Errors are sentences for the person (a slug that's taken, a project that's gone…).
pub fn apply(d: &mut Draft, edit: Edit, now: &str, author: &str, repo: &str) -> Result<Change> {
    if !d.initialized && !matches!(edit, Edit::Init { .. }) { return Err(Error::Other("Set this repository up as a source first.".into())); }
    let mut c = Change::default();
    let project_files = |p: &DraftProject, versions: bool| -> Vec<(String, Option<Vec<u8>>)> {
        let mut w = vec![(format!("projects/{}.json", p.id()), Some(pretty(&p.project)))];
        if versions { w.push((format!("projects/{}/versions.json", p.id()), Some(pretty(&p.versions)))); }
        w
    };
    match edit {
        Edit::Init { mut meta } => {
            normalize_meta(&mut meta);
            if meta.meta.name.is_empty() { return Err(Error::Other("Give the source a name.".into())); }
            d.initialized = true;
            c.message = format!("Set up {} as a Perfect Launcher source", meta.meta.name);
            c.writes.push(("README.md".into(), Some(readme(&meta.meta, repo).into_bytes())));
            c.writes.push(("source.json".into(), Some(pretty(&meta))));
            d.meta = meta;
        }
        Edit::Source { mut meta } => {
            normalize_meta(&mut meta);
            if meta.meta.name.is_empty() { return Err(Error::Other("Give the source a name.".into())); }
            c.message = "Edit source details".into();
            c.writes.push(("source.json".into(), Some(pretty(&meta))));
            d.meta = meta;
        }
        Edit::Project { mut project, is_new, icon } => {
            let icon = *icon;
            let p = &mut project.project;
            p.title = p.title.trim().to_string();
            p.description = p.description.trim().to_string();
            p.author = p.author.trim().to_string();
            for o in [&mut p.source_url, &mut p.issues_url, &mut p.wiki_url, &mut p.discord_url, &mut p.client_side, &mut p.server_side] { trim_opt(o); }
            if p.license.as_ref().is_some_and(|l| l.id.trim().is_empty() && l.name.trim().is_empty() && l.url.as_deref().unwrap_or("").trim().is_empty()) { p.license = None; }
            p.categories.retain(|x| !x.trim().is_empty());
            if p.title.is_empty() { return Err(Error::Other("Give the project a title.".into())); }
            if !format::PROJECT_TYPES.contains(&p.project_type.as_str()) { return Err(Error::Other("Pick what kind of project it is.".into())); }
            let ids: HashSet<String> = d.projects.iter().map(|x| x.id().to_string()).collect();
            if is_new {
                let wanted = if p.id.trim().is_empty() { slugify(if p.slug.trim().is_empty() { &p.title } else { &p.slug }, false) } else { p.id.trim().to_string() };
                p.id = unique_id(&wanted, |c| ids.contains(c) || !format::valid_project_id(c));
                p.published = now.to_string();
                if p.author.is_empty() { p.author = author.to_string(); }
            } else if !ids.contains(&p.id) {
                return Err(Error::Other(format!("The project {} isn't in this source any more. Reload it.", p.title)));
            }
            p.slug = slugify(if p.slug.trim().is_empty() { &p.id } else { &p.slug }, false);
            if p.slug.is_empty() { p.slug = p.id.clone(); }
            if let Some(other) = d.projects.iter().find(|x| x.id() != p.id && x.project.project.slug.eq_ignore_ascii_case(&p.slug)) {
                return Err(Error::Other(format!("{} already uses the slug “{}”. Pick another one.", other.title(), p.slug)));
            }
            p.updated = now.to_string();
            let id = p.id.clone();
            let mut dp = if is_new {
                DraftProject { project, versions: vec![], date_modified: now.into(), icon: None, broken: None, hit: None }
            } else {
                let old = d.projects.iter().find(|x| x.id() == id).expect("checked above");
                if old.broken.is_some() { return Err(Error::Other("This project's files couldn't be read, so it can only be deleted.".into())); }
                project.project.downloads = old.project.project.downloads;
                project.project.published = old.project.project.published.clone();
                let mut n = DraftProject { project, versions: old.versions.clone(), date_modified: now.into(), icon: old.icon.clone(), broken: None, hit: None };
                n.refresh();
                n
            };
            match icon {
                IconChange::Keep => {}
                IconChange::Set(bytes) => {
                    let (w, h) = png_size(&bytes).ok_or_else(|| Error::Other("The icon has to be a PNG image.".into()))?;
                    if bytes.len() > MAX_ICON { return Err(Error::Other("The icon is too big: keep it under 256 KB (512 × 512 pixels or smaller is plenty).".into())); }
                    if w == 0 || h == 0 || w > 1024 || h > 1024 { return Err(Error::Other("The icon should be at most 1024 × 1024 pixels.".into())); }
                    let path = format!("icons/{id}.png");
                    if let Some(old) = dp.icon_path().filter(|o| *o != path) { c.writes.push((old, None)); }
                    dp.icon = Some(crate::content::icons::data_url(&path, &bytes));
                    dp.project.project.icon_url = Some(path.clone());
                    c.writes.push((path, Some(bytes)));
                }
                IconChange::Remove => {
                    if let Some(old) = dp.icon_path() { c.writes.push((old, None)); }
                    dp.project.project.icon_url = None;
                    dp.icon = None;
                }
            }
            if let Some(u) = dp.project.project.icon_url.clone().filter(|u| u.starts_with("https://") || u.starts_with("data:image/")) { dp.icon = Some(u); }
            c.message = if is_new { format!("Add project {}", dp.title()) } else { format!("Edit {}", dp.title()) };
            c.writes.extend(project_files(&dp, is_new));
            c.project = Some(id);
            match d.projects.iter().position(|x| x.id() == dp.id()) { Some(i) => d.projects[i] = dp, None => d.projects.push(dp) }
        }
        Edit::DeleteProject { id } => {
            let i = d.projects.iter().position(|x| x.id() == id || x.hit.as_ref().is_some_and(|h| h.project_id == id))
                .ok_or_else(|| Error::Other("That project isn't in this source any more.".into()))?;
            let dp = d.projects.remove(i);
            c.message = format!("Delete project {}", dp.title());
            c.writes.push((format!("projects/{id}.json"), None));
            c.writes.push((format!("projects/{id}/versions.json"), None));
            if let Some(icon) = dp.icon_path().or_else(|| dp.hit.as_ref().and_then(|h| h.icon_url.clone()).filter(|i| !i.contains(':'))) { c.writes.push((icon, None)); }
        }
        Edit::Version { project_id, mut version, original_id } => {
            let dp = d.projects.iter_mut().find(|x| x.id() == project_id).ok_or_else(|| Error::Other("That project isn't in this source any more. Reload it.".into()))?;
            if dp.broken.is_some() { return Err(Error::Other("This project's files couldn't be read, so it can only be deleted.".into())); }
            let title = dp.title();
            let v = &mut version.version;
            v.project_id = project_id.clone();
            v.version_number = v.version_number.trim().to_string();
            v.name = v.name.trim().to_string();
            if v.version_number.is_empty() { return Err(Error::Other("Give the version a version number.".into())); }
            if v.files.is_empty() { return Err(Error::Other("Add at least one file to the version.".into())); }
            if v.name.is_empty() { v.name = format!("{title} {}", v.version_number); }
            if v.version_type.is_empty() { v.version_type = "release".into(); }
            if v.date_published.trim().is_empty() { v.date_published = now.to_string(); }
            sort_game_versions(&mut v.game_versions);
            v.loaders.dedup();
            v.dependencies.retain(|x| x.project_id.as_deref().is_some_and(|p| !p.trim().is_empty()) || x.version_id.is_some());
            if v.files.len() == 1 { v.files[0].primary = true; }
            else if v.files.iter().filter(|f| f.primary).count() != 1 {
                let first = v.files.iter().position(|f| f.primary).unwrap_or(0);
                for (i, f) in v.files.iter_mut().enumerate() { f.primary = i == first; }
            }
            let taken = |c: &str, skip: Option<&str>| dp.versions.iter().any(|x| x.version.id == c && Some(c) != skip);
            match original_id.as_deref() {
                Some(orig) => {
                    let i = dp.versions.iter().position(|x| x.version.id == orig).ok_or_else(|| Error::Other("That version isn't in this project any more. Reload it.".into()))?;
                    if v.id.trim().is_empty() { v.id = orig.to_string(); }
                    if v.id != orig && (taken(&v.id, Some(orig)) || !format::valid_project_id(&v.id)) {
                        return Err(Error::Other(format!("The version id “{}” is taken or uses characters other than letters, digits, '-', '_' and '.'.", v.id)));
                    }
                    c.message = format!("Edit {title} {}", v.version_number);
                    c.version = Some(v.id.clone());
                    dp.versions[i] = version;
                }
                None => {
                    let wanted = if v.id.trim().is_empty() { slugify(&format!("{project_id}-{}", v.version_number), true) } else { v.id.trim().to_string() };
                    v.id = unique_id(&wanted, |c| taken(c, None) || !format::valid_project_id(c));
                    c.message = format!("Add {title} {}", v.version_number);
                    c.version = Some(v.id.clone());
                    dp.versions.push(version);
                }
            }
            dp.versions.sort_by(|a, b| b.version.date_published.cmp(&a.version.date_published));
            dp.project.project.updated = now.to_string();
            dp.date_modified = now.to_string();
            dp.refresh();
            c.writes.extend(project_files(dp, true));
            c.project = Some(project_id);
        }
        Edit::DeleteVersion { project_id, version_id } => {
            let dp = d.projects.iter_mut().find(|x| x.id() == project_id).ok_or_else(|| Error::Other("That project isn't in this source any more. Reload it.".into()))?;
            let i = dp.versions.iter().position(|x| x.version.id == version_id).ok_or_else(|| Error::Other("That version isn't in this project any more. Reload it.".into()))?;
            let v = dp.versions.remove(i);
            c.message = format!("Delete {} {}", dp.title(), v.version.version_number);
            c.version = Some(version_id);
            dp.project.project.updated = now.to_string();
            dp.date_modified = now.to_string();
            dp.refresh();
            c.writes.extend(project_files(dp, true));
            c.project = Some(project_id);
        }
    }
    c.writes.push(("index.json".into(), Some(pretty(&build_index(d)))));
    Ok(c)
}

/// A source loaded from GitHub for editing.
#[derive(Debug, Clone, Serialize)]
pub struct Session {
    /// "owner/name".
    pub repo: String,
    pub branch: String,
    /// The commit the draft is as of ("" for an empty repository).
    pub head: String,
    pub private: bool,
    /// The repository's page.
    pub page: String,
    pub draft: Draft,
    /// Problems found while reading (unreadable files).
    pub problems: Vec<Problem>,
    /// Files in the repository, to know which can be deleted.
    #[serde(skip)]
    pub files: HashSet<String>,
    /// The source as it is on GitHub at `head`; `draft` is this with `ops` replayed on it.
    #[serde(skip)]
    pub base: Draft,
    /// Unsaved changes, oldest first.
    #[serde(skip)]
    pub ops: Vec<super::drafts::DraftOp>,
    /// Why each of `ops` couldn't be replayed (None: it was).
    #[serde(skip)]
    pub conflicts: Vec<Option<super::drafts::Conflict>>,
}

/// What a save did.
#[derive(Debug, Clone, Serialize)]
pub struct Saved {
    /// False when the edit would add errors (listed in `problems`); nothing was written.
    pub saved: bool,
    /// The new errors (not saved), or the warnings left (saved).
    pub problems: Vec<Problem>,
    pub message: String,
    pub project: Option<String>,
}

async fn read_blob<T: serde::de::DeserializeOwned>(gh: &GitHub, repo: &str, tree: &HashMap<String, String>, path: &str) -> Option<std::result::Result<T, String>> {
    let sha = tree.get(path)?;
    Some(match gh.blob(repo, sha).await {
        Ok(b) => serde_json::from_slice(b.strip_prefix(b"\xef\xbb\xbf".as_slice()).unwrap_or(&b)).map_err(|e| format!("{path} isn't valid: {e}")),
        Err(e) => Err(e.to_string()),
    })
}

impl Session {
    /// Read `repo` (on `branch`, or its default branch). The token must be able to write to it.
    pub async fn load(gh: &GitHub, repo: &str, branch: Option<&str>) -> Result<Session> {
        let r = gh.repo(repo).await?;
        if !(r.permissions.push || r.permissions.admin) {
            return Err(Error::Other(format!("The token can read {repo} but can't change it. Give it Contents: read and write on this repository.")));
        }
        let branch = branch.map(str::trim).filter(|b| !b.is_empty()).unwrap_or(&r.default_branch).to_string();
        let mut s = Session { repo: r.full_name.clone(), branch: branch.clone(), head: String::new(), private: r.private, page: r.html_url.clone(),
            draft: Draft { meta: MetaDoc { meta: SourceMeta { format: FORMAT, name: r.name.clone(), description: r.description.clone().unwrap_or_default(), ..Default::default() }, extra: Map::new() }, ..Default::default() },
            problems: vec![], files: HashSet::new(), base: Draft::default(), ops: vec![], conflicts: vec![] };
        s.base = s.draft.clone();
        let Some(head) = gh.head(repo, &branch).await? else { return Ok(s) };
        s.head = head;
        let tree: HashMap<String, String> = gh.tree(repo, &gh.commit_tree(repo, &s.head).await?).await?.into_iter().map(|e| (e.path, e.sha)).collect();
        s.files = tree.keys().cloned().collect();
        let Some(meta) = read_blob::<MetaDoc>(gh, repo, &tree, "source.json").await else { return Ok(s) };
        s.draft.initialized = true;
        match meta {
            Ok(m) => s.draft.meta = m,
            Err(e) => { s.problems.push(Problem::error("source.json", e)); }
        }
        let index = match read_blob::<Index>(gh, repo, &tree, "index.json").await {
            Some(Ok(ix)) => ix,
            Some(Err(e)) => { s.problems.push(Problem::error("index.json", e)); Index::default() }
            None => { s.problems.push(Problem::warning("index.json", "There's no index.json; saving writes one.")); Index::default() }
        };
        // Projects in the index, then project files the index doesn't list.
        let mut hits: Vec<IndexHit> = index.projects.clone();
        let mut extra: Vec<&String> = tree.keys().filter(|p| p.starts_with("projects/") && p.ends_with(".json") && p.matches('/').count() == 1).collect();
        extra.sort();
        for p in extra {
            let id = &p["projects/".len()..p.len() - 5];
            if !hits.iter().any(|h| h.project_id == id) { hits.push(IndexHit { project_id: id.to_string(), ..Default::default() }); }
        }
        use futures::StreamExt;
        let jobs = hits.into_iter().map(|h| { let tree = &tree; async move {
            let pf = format!("projects/{}.json", h.project_id);
            let vf = format!("projects/{}/versions.json", h.project_id);
            let (p, v) = futures::join!(read_blob::<ProjectDoc>(gh, repo, tree, &pf), read_blob::<Vec<VersionDoc>>(gh, repo, tree, &vf));
            let mut problems = vec![];
            let dp = match (p, v) {
                (Some(Ok(project)), v) => {
                    let versions = match v { Some(Ok(v)) => v, Some(Err(e)) => { problems.push(Problem::error(&vf, e.clone())); return (DraftProject { broken: Some(e), hit: Some(h), ..Default::default() }, problems) }
                        None => { problems.push(Problem::warning(&vf, "Missing; saving the project writes it.")); vec![] } };
                    let icon = match project.project.icon_url.as_deref().filter(|i| !i.is_empty()) {
                        Some(u) if u.starts_with("https://") || u.starts_with("data:image/") => Some(u.to_string()),
                        Some(path) => match tree.get(path) { Some(sha) => gh.blob(repo, sha).await.ok().filter(|b| b.len() <= MAX_ICON).map(|b| crate::content::icons::data_url(path, &b)), None => None },
                        None => None,
                    };
                    let stamp = if h.date_modified.is_empty() { project.project.updated.clone() } else { h.date_modified.clone() };
                    DraftProject { project, versions, date_modified: stamp, icon, broken: None, hit: None }
                }
                (Some(Err(e)), _) => { problems.push(Problem::error(&pf, e.clone())); DraftProject { broken: Some(e), hit: Some(h), ..Default::default() } }
                (None, _) => { let e = format!("{pf} is missing."); problems.push(Problem::error(&pf, e.clone())); DraftProject { broken: Some(e), hit: Some(h), ..Default::default() } }
            };
            (dp, problems)
        }});
        let loaded: Vec<(DraftProject, Vec<Problem>)> = futures::stream::iter(jobs).buffered(8).collect().await;
        for (mut dp, p) in loaded {
            if dp.broken.is_some() && let Some(h) = &dp.hit { { dp.project.project.id = h.project_id.clone(); dp.project.project.title = h.title.clone(); dp.project.project.project_type = h.project_type.clone(); } }
            s.problems.extend(p);
            s.draft.projects.push(dp);
        }
        s.base = s.draft.clone();
        Ok(s)
    }

    /// Apply `edit` and commit it (with any other unsaved changes), if the
    /// branch is still at `expected` and the edit adds no errors. Nothing is
    /// left staged when it isn't saved.
    pub async fn save(&mut self, gh: &GitHub, edit: Edit, expected: &str, author: &str) -> Result<Saved> {
        if expected != self.head { return Err(Error::Other(CHANGED.into())); }
        let (ops, draft, conflicts) = (self.ops.clone(), self.draft.clone(), self.conflicts.clone());
        let staged = self.stage(edit, author, vec![], vec![])?;
        if !staged.staged {
            return Ok(Saved { saved: false, problems: staged.problems, message: staged.message, project: staged.project });
        }
        match self.commit_all(gh, expected, None).await {
            Ok(c) if c.saved => Ok(Saved { saved: true, problems: c.problems, message: staged.message, project: staged.project }),
            r => {
                (self.ops, self.draft, self.conflicts) = (ops, draft, conflicts);
                let c = r?;
                Ok(Saved { saved: false, problems: c.problems, message: staged.message, project: staged.project })
            }
        }
    }
}

/// Write `writes` on top of `branch` as one commit, if the branch is still at
/// `expected` ("" for an empty repository, which first gets a README through
/// the contents API). Returns the new commit.
pub async fn commit(gh: &GitHub, repo: &str, branch: &str, expected: &str, message: &str, writes: &[(String, Option<Vec<u8>>)]) -> Result<String> {
    let mut head = gh.head(repo, branch).await?;
    if expected.is_empty() {
        if head.is_some() { return Err(Error::Other(CHANGED.into())); }
        let readme = writes.iter().find(|(p, _)| p == "README.md").and_then(|(_, b)| b.clone()).unwrap_or_else(|| b"# Perfect Launcher source\n".to_vec());
        gh.put_file(repo, "README.md", &readme, message).await?;
        head = gh.head(repo, branch).await?;
    } else if head.as_deref() != Some(expected) {
        return Err(Error::Other(CHANGED.into()));
    }
    let head = head.ok_or_else(|| Error::Other(format!("The branch {branch} of {repo} wasn't found.")))?;
    let base = gh.commit_tree(repo, &head).await?;
    let mut entries = vec![];
    for (path, bytes) in writes {
        let sha = match bytes { Some(b) => Some(gh.create_blob(repo, b).await?), None => None };
        entries.push((path.clone(), sha));
    }
    let tree = gh.create_tree(repo, &base, &entries).await?;
    let c = gh.create_commit(repo, message, &tree, &head).await?;
    gh.update_ref(repo, branch, &c).await?;
    Ok(c)
}

/// One file checked by "Preview as a friend".
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FileCheck {
    pub project: String,
    pub filename: String,
    pub ok: bool,
    pub error: Option<String>,
}

/// The source as Perfect Launcher reads it.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Preview {
    pub name: String,
    pub description: String,
    pub projects: usize,
    pub versions: usize,
    pub problems: Vec<Problem>,
    /// Why the source couldn't be read at all.
    pub error: Option<String>,
    /// The newest file of each project (up to 6), downloaded the way the launcher does.
    pub files: Vec<FileCheck>,
}

/// Read the source at `url` the way the launcher does (with `key` when given),
/// and try downloading the newest file of a few projects.
pub async fn preview(http: &Http, url: &str, git_ref: Option<&str>, key: Option<&str>) -> Preview {
    let key = key.map(str::trim).filter(|k| !k.is_empty());
    let loc = match Location::parse(url, git_ref, Some(HostKind::Github)) { Ok(l) => l, Err(e) => return Preview { error: Some(e.to_string()), ..Default::default() } };
    let snap = match super::snapshot::Snapshot::refresh(http, &loc, key, "The source", None).await {
        Ok(s) => s,
        Err(e) => return Preview { error: Some(e.to_string()), ..Default::default() },
    };
    let memo = host::AssetMemo::default();
    let mut files = vec![];
    for e in snap.projects.values().take(6) {
        let Some(v) = e.versions.iter().max_by(|a, b| a.date_published.cmp(&b.date_published)) else { continue };
        let Some(f) = v.files.iter().find(|f| f.primary).or(v.files.first()) else { continue };
        let r: Result<()> = async {
            let (u, headers) = host::resolve_download(http, &loc, key, &f.url, &memo).await?;
            let mut rb = http.client.get(&u).header("Range", "bytes=0-0");
            for (k, v) in headers { rb = rb.header(k, v); }
            let resp = rb.send().await.map_err(|e| crate::http::net_err(&u, e))?;
            match resp.status().as_u16() {
                200 | 206 => Ok(()),
                401 | 403 if key.is_none() => Err(Error::Other("Refused: it needs the API key.".into())),
                401 | 403 => Err(Error::Other("Refused: the API key can't read it.".into())),
                404 => Err(Error::Other("Not found at its link.".into())),
                s => Err(Error::Other(format!("The server answered {s}."))),
            }
        }.await;
        files.push(FileCheck { project: e.project.title.clone(), filename: f.filename.clone(), ok: r.is_ok(), error: r.err().map(|e| e.to_string()) });
    }
    Preview {
        name: snap.meta.name.clone(), description: snap.meta.description.clone(), projects: snap.projects.len(),
        versions: snap.projects.values().map(|e| e.versions.len()).sum(), problems: snap.problems.clone(), error: None, files,
    }
}

#[cfg(test)]
#[path = "publish_tests.rs"]
mod tests;
