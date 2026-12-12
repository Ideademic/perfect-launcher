//! Mods, resource packs, shaders and modpacks from Modrinth and CurseForge,
//! behind one set of types so the UI shows a single combined list.

pub mod browse;
pub mod curseforge;
pub mod custom;
pub mod dropped;
pub mod export;
pub mod hpack;
pub mod icons;
pub mod identify;
pub mod modcheck;
pub mod modmeta;
pub mod modpack;
pub mod modversion;
pub mod modrinth;
pub mod pager;
pub mod retarget;

use crate::download::{download_all, Job};
use crate::error::IoCtx;
use crate::http::Http;
use crate::instance::{Instance, LoaderKind};
use crate::paths::Paths;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Where content comes from: one of the built-in sources (Modrinth and
/// CurseForge for Java, Horizon's mod registry for Horizon), or a custom
/// source (a git repository in Modrinth's format, see SOURCES.md) by its id.
///
/// Serialized as a string: "modrinth", "curseforge", "horizon" or
/// "custom:<id>", so manifests from before custom sources load unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Source { Modrinth, CurseForge, Custom(String), Horizon }

/// Which game content is for: Minecraft: Java Edition, or Horizon (a separate
/// game with its own mods). Java and Horizon content never mix, except that
/// Java resource packs also work in Horizon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Platform { #[default] Java, Horizon }

impl Platform {
    /// The platform of an instance with this loader.
    pub fn of(loader: LoaderKind) -> Platform { if loader == LoaderKind::Horizon { Platform::Horizon } else { Platform::Java } }
}

impl Source {
    /// "modrinth", "curseforge" or "custom:<id>".
    pub fn key(&self) -> String {
        match self { Source::Modrinth => "modrinth".into(), Source::CurseForge => "curseforge".into(), Source::Horizon => "horizon".into(), Source::Custom(id) => format!("custom:{id}") }
    }
    /// Read [`Source::key`].
    pub fn parse(s: &str) -> Option<Source> {
        match s {
            "modrinth" => Some(Source::Modrinth),
            "curseforge" => Some(Source::CurseForge),
            "horizon" => Some(Source::Horizon),
            _ => s.strip_prefix("custom:").filter(|id| custom::valid_id(id)).map(|id| Source::Custom(id.to_string())),
        }
    }
    /// The source for a settings id ("modrinth", "curseforge" or a custom source's id).
    pub fn from_id(id: &str) -> Source {
        match id { "modrinth" => Source::Modrinth, "curseforge" => Source::CurseForge, "horizon" => Source::Horizon, _ => Source::Custom(id.to_string()) }
    }
    /// The settings id: "modrinth", "curseforge" or the custom source's id.
    pub fn id(&self) -> &str {
        match self { Source::Modrinth => "modrinth", Source::CurseForge => "curseforge", Source::Horizon => "horizon", Source::Custom(id) => id }
    }
    pub fn custom_id(&self) -> Option<&str> { match self { Source::Custom(id) => Some(id), _ => None } }
    /// Whether the source can have content for `p` (custom sources can have both).
    pub fn serves(&self, p: Platform) -> bool {
        match self { Source::Modrinth | Source::CurseForge => p == Platform::Java, Source::Horizon => p == Platform::Horizon, Source::Custom(_) => true }
    }
}

impl std::fmt::Display for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(&self.key()) }
}

impl Serialize for Source {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> { s.serialize_str(&self.key()) }
}

impl<'de> Deserialize<'de> for Source {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Source::parse(&s).ok_or_else(|| serde::de::Error::custom(format!("unknown content source \"{s}\"")))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind { Mod, Modpack, ResourcePack, Shader, DataPack }

impl Kind {
    /// Data packs go to the instance's `datapacks/` folder; worlds get copies from there.
    pub fn folder(&self) -> &'static str {
        match self { Kind::Mod => "mods", Kind::ResourcePack => "resourcepacks", Kind::Shader => "shaderpacks", Kind::DataPack => "datapacks", Kind::Modpack => "" }
    }
    /// The folder in an instance of `platform`: Horizon's mods go to `horizon-mods/`.
    pub fn folder_for(&self, platform: Platform) -> &'static str {
        if platform == Platform::Horizon && *self == Kind::Mod { crate::horizon::hmod::MODS_DIR } else { self.folder() }
    }
    /// The folder for this kind in `inst`.
    pub fn folder_in(&self, inst: &Instance) -> &'static str { self.folder_for(Platform::of(inst.loader.kind)) }
    /// The folder a file of this kind goes in, in `inst`: Horizon's native mods in
    /// `horizon-native-mods/` (Horizon builds them into a game of their own).
    pub fn folder_for_file(&self, inst: &Instance, native: bool) -> &'static str {
        if native && *self == Kind::Mod && Platform::of(inst.loader.kind) == Platform::Horizon { crate::horizon::hmod::NATIVE_DIR } else { self.folder_in(inst) }
    }
    /// The kind of a file by its game-dir relative path (a mod when unsure).
    pub fn of_path(path: &str) -> Kind {
        match path.split('/').next() {
            Some("horizon-mods") | Some("horizon-native-mods") => Kind::Mod,
            Some("resourcepacks") => Kind::ResourcePack,
            Some("shaderpacks") => Kind::Shader,
            Some("datapacks") => Kind::DataPack,
            _ => Kind::Mod,
        }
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
    /// "relevance" (the default), "downloads" or "updated".
    #[serde(default)]
    pub sort: Option<String>,
    /// Only these sources' results (None: every enabled source). Other
    /// sources are still asked whether they have the same projects (badges).
    #[serde(default)]
    pub sources: Option<Vec<Source>>,
    /// Tags per source (Modrinth category names, CurseForge category ids,
    /// a custom source's categories): results must have all of a source's
    /// tags, and once any tag is picked only sources with tags are searched.
    #[serde(default)]
    pub categories: std::collections::BTreeMap<Source, Vec<String>>,
    /// Java or Horizon content (Browse's "Java Content" / "Horizon Content").
    #[serde(default)]
    pub platform: Platform,
}

/// How a search is ordered on both sites.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort { Relevance, Downloads, Updated }

impl SearchQuery {
    /// Everything of `kind` matching `text`, first page of 20.
    pub fn new(text: &str, kind: Kind) -> Self {
        SearchQuery { text: text.into(), kind, minecraft: None, loader: None, offset: 0, limit: 20, sort: None, sources: None, categories: Default::default(), platform: Platform::Java }
    }

    /// The sources this query searches, out of `order` (enabled, by priority).
    pub fn searched(&self, order: &[Source]) -> Vec<Source> {
        let tagged = self.categories.values().any(|v| !v.is_empty());
        order.iter().filter(|s| s.serves(self.platform)).filter(|s| self.sources.as_ref().is_none_or(|w| w.contains(s)))
            .filter(|s| !tagged || self.categories.get(s).is_some_and(|v| !v.is_empty()))
            .cloned().collect()
    }

    pub fn sort(&self) -> Sort {
        match self.sort.as_deref() {
            Some("downloads") => Sort::Downloads,
            Some("updated") => Sort::Updated,
            // Without words to match, relevance means popular.
            _ if self.text.trim().is_empty() => Sort::Downloads,
            _ => Sort::Relevance,
        }
    }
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
    /// Sum over every platform when `others` isn't empty.
    pub downloads: u64,
    pub url: String,
    /// The same project on the other platform(s), when search found it on both.
    #[serde(default)]
    pub others: Vec<HitRef>,
    /// Java or Horizon content.
    #[serde(default)]
    pub platform: Platform,
    /// A Horizon native mod: the game is built with it before it runs (a one-time build).
    #[serde(default)]
    pub native: bool,
}

/// Where else a search hit lives (see [`Hit::others`]).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HitRef {
    pub source: Source,
    pub id: String,
    pub slug: String,
    pub url: String,
    pub downloads: u64,
}

/// A project on one platform. Extra fields (e.g. a whole [`HitRef`]) are ignored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectRef { pub source: Source, pub id: String }

/// Versions of a project from every platform it's on, newest first.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct VersionList {
    pub versions: Vec<FileRef>,
    /// Per-source problems (e.g. CurseForge key missing); the other source still returns.
    pub notices: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SearchResults {
    pub hits: Vec<Hit>,
    pub total: u64,
    /// A source has more results after this page (paging; grouping and
    /// other-source lookups change how many hits there are).
    #[serde(default)]
    pub has_more: bool,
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
    /// When it was published (RFC 3339), empty if unknown.
    #[serde(default)]
    pub published: String,
    #[serde(default)]
    pub game_versions: Vec<String>,
    /// Lowercase loader slugs ("fabric", "forge", ...).
    #[serde(default)]
    pub loaders: Vec<String>,
    /// Checked along with `sha1` when given.
    #[serde(default)]
    pub sha512: Option<String>,
    /// Required projects on other sources (custom sources can depend on Modrinth or CurseForge).
    #[serde(default)]
    pub external_deps: Vec<ProjectRef>,
    /// Checked along with the others when given (Horizon's registry pins SHA-256).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// A Horizon native mod (built into the game before it runs).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub native: bool,
}

impl FileRef {
    /// What [`Installed::requires`] records for this version: same-source
    /// project ids, and "<source key>:<id>" for projects elsewhere.
    pub fn requires(&self) -> Vec<String> {
        let mut r = self.required_deps.clone();
        r.extend(self.external_deps.iter().map(|d| format!("{}:{}", d.source.key(), d.id)));
        r
    }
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
    /// The project's icon URL once looked up; "" when it has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// Project ids (on `source`) this version requires, so removing one of
    /// those can warn and unused dependencies can be cleaned up. Projects on
    /// another source are "<source key>:<id>" ("modrinth:P7dR8mSH").
    #[serde(default)]
    pub requires: Vec<String>,
    /// The person's own copy of a project the instance's modpack also has
    /// (they installed another version of it): the pack's file stays beside
    /// it, disabled, so the two are one entry each for the same project.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub over_pack: bool,
}

/// A disabled file keeps its name with ".disabled" on the end, like Modrinth's app.
pub fn is_disabled(path: &str) -> bool { path.ends_with(".disabled") }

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
        if manifest.has(&Source::Modrinth, &k.project_id) { continue; }
        let item = &mut manifest.items[n];
        item.project_id = k.project_id.clone();
        item.version_id = k.version_id.clone();
        item.version_name = k.version_name.clone();
        item.requires = k.requires.clone();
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
    /// What the installed item is (a project can be both a mod and a data pack).
    #[serde(default = "kind_mod")]
    pub kind: Kind,
}
fn kind_mod() -> Kind { Kind::Mod }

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
    pub fn has(&self, source: &Source, project: &str) -> bool {
        self.items.iter().any(|i| &i.source == source && i.project_id == project)
    }

    /// Whether something installed from a source other than `except` looks
    /// like the project called `title` (slug `slug`): the same normalized title or slug.
    pub fn same_elsewhere(&self, except: &Source, title: &str, slug: &str) -> bool {
        let (t, s) = (norm_title(title), norm(slug));
        self.items.iter().filter(|i| &i.source != except && !i.project_id.is_empty()).any(|i| {
            let it = norm_title(&i.title);
            (!t.is_empty() && it == t) || (!s.is_empty() && it == s)
        })
    }

    /// Add `item`, replacing any entry for the same path (one path, one entry).
    pub(crate) fn put(&mut self, item: Installed) {
        self.items.retain(|i| i.path != item.path);
        self.items.push(item);
    }

    /// The installed entry a new install of (`source`, `project`) as `kind`
    /// replaces: one of the same kind, else (unless installing a data pack)
    /// one of any kind, so updates keep an item's kind. A data pack never
    /// replaces the same project's mod jar or the other way round.
    /// When the person has their own copy beside the modpack's, it's theirs.
    pub(crate) fn find_installed(&self, source: &Source, project: &str, kind: Kind) -> Option<usize> {
        let same = |i: &Installed| &i.source == source && i.project_id == project;
        self.best(|i| same(i) && i.kind == kind)
            .or_else(|| self.best(|i| same(i) && kind != Kind::DataPack && i.kind != Kind::DataPack))
    }

    /// The first item matching `f`, preferring the person's own copy of a pack item.
    fn best(&self, f: impl Fn(&Installed) -> bool) -> Option<usize> {
        let mut first = None;
        for (n, i) in self.items.iter().enumerate().filter(|(_, i)| f(i)) {
            if i.over_pack { return Some(n); }
            first.get_or_insert(n);
        }
        first
    }

    /// The other entry for the same project and kind as the item at `path`:
    /// a modpack's file and the person's own version of it.
    pub fn partner(&self, path: &str) -> Option<&Installed> {
        let item = self.items.iter().find(|i| i.path == path).filter(|i| !i.project_id.is_empty())?;
        self.items.iter().find(|o| o.path != item.path && o.source == item.source && o.project_id == item.project_id && o.kind == item.kind)
    }

    /// Paths of modpack files the person replaced with their own version (kept, disabled).
    pub fn shadowed(&self) -> HashSet<String> {
        self.items.iter().filter(|i| !i.over_pack && self.partner(&i.path).is_some_and(|o| o.over_pack)).map(|i| i.path.clone()).collect()
    }

    /// Whether enabled item `o` requires `item` (on its own source, or named
    /// "<source key>:<id>" on another).
    fn needs(o: &Installed, item: &Installed) -> bool {
        o.path != item.path && !is_disabled(&o.path) && !item.project_id.is_empty()
            && o.requires.iter().any(|r| qualified(&o.source, r) == qualified(&item.source, &item.project_id))
    }

    /// Enabled installed items that require the item at `path`, so removing
    /// or disabling it would break them.
    pub fn dependents(&self, path: &str) -> Vec<&Installed> {
        let Some(item) = self.items.iter().find(|i| i.path == path) else { return vec![] };
        // The other copy (the pack's or the person's) still provides it.
        if self.partner(path).is_some_and(|o| !is_disabled(&o.path)) { return vec![]; }
        self.items.iter().filter(|o| Self::needs(o, item)).collect()
    }

    /// Items installed as dependencies that no enabled item needs any more,
    /// including ones only needed by other such items.
    pub fn orphans(&self) -> Vec<&Installed> {
        let mut gone: HashSet<&str> = HashSet::new();
        loop {
            let more: Vec<&str> = self.items.iter()
                .filter(|i| i.dependency && !gone.contains(i.path.as_str())
                    && !self.items.iter().any(|o| !gone.contains(o.path.as_str()) && Self::needs(o, i)))
                .map(|i| i.path.as_str()).collect();
            if more.is_empty() { break; }
            gone.extend(more);
        }
        self.items.iter().filter(|i| gone.contains(i.path.as_str())).collect()
    }

    /// The orphans that were (directly or through other orphans) required by
    /// something requiring `requires` on `source`: what removing or disabling
    /// that thing left behind.
    pub fn orphans_of(&self, source: &Source, requires: &[String]) -> Vec<&Installed> {
        let orphans = self.orphans();
        let mut want: HashSet<String> = requires.iter().map(|r| qualified(source, r)).collect();
        let mut picked: HashSet<&str> = HashSet::new();
        loop {
            let more: Vec<&Installed> = orphans.iter().copied()
                .filter(|o| want.contains(&qualified(&o.source, &o.project_id)) && !picked.contains(o.path.as_str())).collect();
            if more.is_empty() { break; }
            for o in more { picked.insert(o.path.as_str()); want.extend(o.requires.iter().map(|r| qualified(&o.source, r))); }
        }
        orphans.into_iter().filter(|o| picked.contains(o.path.as_str())).collect()
    }
    /// Files in the content folders that weren't installed from Modrinth or
    /// CurseForge (or a modpack): the person put them there.
    pub fn local_files(&self, paths: &Paths, inst: &Instance) -> Vec<LocalFile> {
        let game = inst.game_dir(paths);
        let known: HashSet<&str> = self.items.iter().map(|i| i.path.as_str()).collect();
        let mut out = vec![];
        let horizon = Platform::of(inst.loader.kind) == Platform::Horizon;
        let mut folders: Vec<(Kind, &str)> = [Kind::Mod, Kind::ResourcePack, Kind::Shader, Kind::DataPack].into_iter().map(|k| (k, k.folder_in(inst))).collect();
        if horizon { folders.insert(1, (Kind::Mod, crate::horizon::hmod::NATIVE_DIR)); }
        for (kind, folder) in folders {
            let Ok(rd) = std::fs::read_dir(game.join(folder)) else { continue };
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.starts_with('.') { continue; }
                let is_file = e.file_type().map(|t| t.is_file()).unwrap_or(false);
                // Mods are jars (Horizon's: .hmod files or mod folders); packs and shaders can be zips or folders.
                if kind == Kind::Mod && !horizon && !(is_file && (name.ends_with(".jar") || name.ends_with(".jar.disabled"))) { continue; }
                if kind == Kind::Mod && horizon && !((is_file && (name.ends_with(".hmod") || name.ends_with(".hmod.disabled"))) || e.path().join("horizon-mod.toml").is_file()) { continue; }
                // Data packs are zips or folders.
                if kind == Kind::DataPack && is_file && !(name.ends_with(".zip") || name.ends_with(".zip.disabled")) { continue; }
                let rel = format!("{folder}/{name}");
                if !known.contains(rel.as_str()) { out.push(LocalFile { name, kind, path: rel }); }
            }
        }
        out.sort_by_key(|a| a.name.to_lowercase());
        out
    }

    /// Pin (or release) a project's version. With the person's own copy beside
    /// a modpack's file, only theirs: the pack's file follows the pack.
    pub fn set_locked(paths: &Paths, inst: &Instance, source: &Source, project: &str, locked: bool) -> Result<()> {
        let mut m = Self::load(paths, inst);
        let same = |i: &Installed| &i.source == source && i.project_id == project;
        let own_only = m.items.iter().any(|i| same(i) && i.over_pack);
        for i in m.items.iter_mut().filter(|i| same(i) && (!own_only || i.over_pack)) { i.locked = locked; }
        m.save(paths, inst)
    }

    /// Enable or disable a content file (tracked or local) by adding or
    /// removing ".disabled". Returns its new path. Enabling one of a pair (a
    /// modpack's file and the person's own version) disables the other, so
    /// two versions of a mod are never on together.
    pub fn set_enabled(paths: &Paths, inst: &Instance, path: &str, enabled: bool) -> Result<String> {
        let new = Self::rename_enabled(paths, inst, path, enabled)?;
        if enabled
            && let Some(other) = Self::load(paths, inst).partner(&new).filter(|o| !is_disabled(&o.path)).map(|o| o.path.clone()) {
                Self::rename_enabled(paths, inst, &other, false)?;
            }
        sync_horizon(paths, inst);
        Ok(new)
    }

    fn rename_enabled(paths: &Paths, inst: &Instance, path: &str, enabled: bool) -> Result<String> {
        check_content_path(path)?;
        if is_disabled(path) != enabled { return Ok(path.to_string()); }
        let new = if enabled { path.trim_end_matches(".disabled").to_string() } else { format!("{path}.disabled") };
        let game = inst.game_dir(paths);
        if game.join(&new).exists() {
            return Err(Error::Other(format!("Can't rename it: {new} already exists.")));
        }
        std::fs::rename(game.join(path), game.join(&new)).at(game.join(path))?;
        let mut m = Self::load(paths, inst);
        let mut changed = false;
        for i in m.items.iter_mut().filter(|i| i.path == path) { i.path = new.clone(); changed = true; }
        if changed { m.save(paths, inst)?; }
        Ok(new)
    }

    /// Move a content file, installed or local, to the Trash and forget it.
    pub fn remove_path(paths: &Paths, inst: &Instance, path: &str) -> Result<()> {
        check_content_path(path)?;
        crate::recycle::remove(&inst.game_dir(paths).join(path))?;
        let mut m = Self::load(paths, inst);
        let before = m.items.len();
        m.items.retain(|i| i.path != path);
        if m.items.len() != before { m.save(paths, inst)?; }
        sync_horizon(paths, inst);
        Ok(())
    }
}

/// A required project as "<source key>:<id>": `r` as it is when it already
/// names a source, else on `source`.
pub(crate) fn qualified(source: &Source, r: &str) -> String {
    if r.starts_with("modrinth:") || r.starts_with("curseforge:") || r.starts_with("custom:") || r.starts_with("horizon:") { r.to_string() } else { format!("{}:{r}", source.key()) }
}

/// In a Horizon instance, make `horizon-mods.txt` and `horizon-graphics.txt` follow the files
/// (Horizon only loads mods turned on there). Best effort: the launch does it again.
pub(crate) fn sync_horizon(paths: &Paths, inst: &Instance) {
    if inst.loader.kind != LoaderKind::Horizon { return; }
    crate::horizon::native::migrate(paths, inst);
    let game = inst.game_dir(paths);
    let _ = crate::horizon::hmod::sync_enabled(&game, &[]);
    let _ = crate::horizon::hmod::sync_shader(&game);
}

impl Manifest {
    /// Forget everything installed from `source` (a removed custom source):
    /// the files stay and show as local files. Returns how many were tracked.
    pub fn forget_source(paths: &Paths, inst: &Instance, source: &Source) -> Result<usize> {
        let mut m = Self::load(paths, inst);
        let before = m.items.len();
        m.items.retain(|i| &i.source != source);
        let n = before - m.items.len();
        if n > 0 { m.save(paths, inst)?; }
        Ok(n)
    }
}

/// Only a direct child of a content folder may be renamed or deleted.
fn check_content_path(path: &str) -> Result<()> {
    let ok = path.split_once('/').is_some_and(|(folder, name)| {
        ["mods", "horizon-mods", "horizon-native-mods", "resourcepacks", "shaderpacks", "datapacks"].contains(&folder)
            && !name.is_empty() && !name.contains(['/', '\\']) && name != "." && name != ".."
    });
    if ok { Ok(()) } else { Err(Error::Other(format!("{path} isn't in a content folder."))) }
}

/// "Site: error", unless the error already names the site.
fn prefixed(site: &str, e: impl std::fmt::Display) -> String {
    let e = e.to_string();
    if e.starts_with(site) { e } else { format!("{site}: {e}") }
}

/// Lowercase letters and digits only, so "Jade 🔍" and "jade" compare equal.
fn norm(s: &str) -> String { s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect() }

/// A normalized title without one trailing "(…)" note, so
/// "Just Enough Items (JEI)" and "Just Enough Items" compare equal.
fn norm_title(t: &str) -> String {
    let t = t.trim();
    let t = match (t.ends_with(')'), t.rfind('(')) {
        (true, Some(i)) if i > 0 => &t[..i],
        _ => t,
    };
    norm(t)
}

/// Whether two hits from different platforms are the same project: same
/// title, and the same slug or the same author. Deliberately strict, since
/// merging two different projects is worse than showing one twice.
pub fn same_project(a: &Hit, b: &Hit) -> bool {
    if a.source == b.source { return false; }
    let t = norm_title(&a.title);
    if t.is_empty() || t != norm_title(&b.title) { return false; }
    let eq = |x: &str, y: &str| { let x = norm(x); !x.is_empty() && x == norm(y) };
    eq(&a.slug, &b.slug) || eq(&a.author, &b.author)
}

/// Fold hits that are the same project on different sources into one entry,
/// in the slot of the group's first hit: the hit from the highest-priority
/// source (by `order`) is the main entry, the rest go into `others` (in
/// priority order) and downloads are summed. Only unambiguous matches merge:
/// two hits pair up only when each is the one match the other has on its
/// source, and a group never holds two hits from one source. Order is
/// otherwise kept.
pub fn group_hits(hits: Vec<Hit>, order: &[Source]) -> Vec<Hit> {
    let n = hits.len();
    let rank = |s: &Source| order.iter().position(|o| o == s).unwrap_or(usize::MAX);
    // matches[i][source] = the hits of that source that look like hit i.
    let matches_on = |i: usize, s: &Source| (0..n).filter(|&j| &hits[j].source == s && same_project(&hits[i], &hits[j])).collect::<Vec<_>>();
    let mut group: Vec<usize> = (0..n).collect();
    fn root(g: &mut [usize], mut i: usize) -> usize { while g[i] != i { g[i] = g[g[i]]; i = g[i]; } i }
    for i in 0..n {
        for j in i + 1..n {
            if hits[i].source == hits[j].source || !same_project(&hits[i], &hits[j]) { continue; }
            if matches_on(i, &hits[j].source).len() == 1 && matches_on(j, &hits[i].source).len() == 1 {
                let (a, b) = (root(&mut group, i), root(&mut group, j));
                group[a.max(b)] = a.min(b);
            }
        }
    }
    let roots: Vec<usize> = (0..n).map(|i| root(&mut group, i)).collect();
    // A group with two hits from one source is ambiguous: leave its hits apart.
    let ok = |r: usize| {
        let members: Vec<&Hit> = (0..n).filter(|&i| roots[i] == r).map(|i| &hits[i]).collect();
        members.iter().enumerate().all(|(a, x)| members.iter().skip(a + 1).all(|y| x.source != y.source))
    };
    let valid: Vec<bool> = (0..n).map(|i| roots[i] == i && ok(i)).collect();
    let mut slots: Vec<Vec<Hit>> = Vec::with_capacity(n);
    let mut slot_of = vec![usize::MAX; n];
    for (i, h) in hits.into_iter().enumerate() {
        let r = roots[i];
        if valid[r] {
            if slot_of[r] == usize::MAX { slot_of[r] = slots.len(); slots.push(vec![]); }
            slots[slot_of[r]].push(h);
        } else { slots.push(vec![h]); }
    }
    slots.into_iter().map(|mut members| {
        members.sort_by_key(|h| rank(&h.source));
        let mut it = members.into_iter();
        let mut main = it.next().unwrap();
        for h in it {
            main.downloads += h.downloads;
            main.others.push(HitRef { source: h.source, id: h.id, slug: h.slug, url: h.url, downloads: h.downloads });
        }
        main
    }).collect()
}

/// What versions must work with: a Minecraft version (any when None), for mods a loader,
/// and the game (Java or Horizon: their content never mixes, except Java resource packs in Horizon).
#[derive(Debug, Clone, Copy)]
pub struct Compat<'a> { pub minecraft: Option<&'a str>, pub loader: Option<LoaderKind>, pub platform: Platform }

/// Whether content for `content` works in a game of `game` (Java resource packs also work in Horizon).
pub fn platform_fits(content: Platform, game: Platform, kind: Kind) -> bool {
    content == game || (game == Platform::Horizon && content == Platform::Java && kind == Kind::ResourcePack)
}

impl<'a> Compat<'a> {
    /// Resource packs, shaders and data packs don't depend on the mod loader, and modpacks
    /// make their own instance, so only mods are filtered by loader.
    pub fn of(inst: Option<&'a Instance>, kind: Kind) -> Option<Self> {
        if kind == Kind::Modpack { return None; }
        let i = inst?;
        let loader = Some(i.loader.kind).filter(|k| kind == Kind::Mod && *k != LoaderKind::Vanilla);
        Some(Compat { minecraft: Some(&i.minecraft), loader, platform: Platform::of(i.loader.kind) })
    }
}

/// Newest first; versions without a readable date go last.
pub(crate) fn sort_newest_first(v: &mut [FileRef]) {
    let t = |f: &FileRef| chrono::DateTime::parse_from_rfc3339(&f.published).map(|d| d.timestamp_millis()).unwrap_or(i64::MIN);
    v.sort_by_key(|f| std::cmp::Reverse(t(f)));
}

/// A project to install: (project id, title, is_dependency, specific version).
pub(crate) type Root = (String, String, bool, Option<String>);

/// A project's title, slug and kind on one site.
#[derive(Debug, Clone)]
pub struct ProjectInfo { pub title: String, pub slug: String, pub kind: Kind }

/// What `install_many` did.
#[derive(Debug, Default)]
pub(crate) struct ManyResult {
    /// Files that must be downloaded by hand, as (title, page url).
    pub manual: Vec<(String, String)>,
    /// Projects whose new version needs a manual download, so wasn't installed.
    pub not_installed: Vec<String>,
}

/// One file `install_many` is putting in.
struct Planned {
    item: Installed,
    /// The entry it replaces.
    old: Option<Installed>,
    /// Where it was downloaded to; None when it must be downloaded by hand.
    staged: Option<std::path::PathBuf>,
    /// The modpack's file of this project, kept but disabled once this one is in.
    shadow: Option<String>,
    filename: String,
}

/// A content path's file name without ".disabled".
fn file_base(path: &str) -> &str { path.rsplit('/').next().unwrap_or(path).trim_end_matches(".disabled") }

pub struct Content {
    pub http: Http,
    pub curseforge_key: Option<String>,
    /// Enabled sources, highest priority first.
    pub order: Vec<Source>,
    /// Every custom source in Settings (on or off), with its key.
    pub custom: Vec<custom::CustomSource>,
    /// Display names by source key ("modrinth", "custom:<id>", ...).
    pub names: std::collections::HashMap<String, String>,
    /// `<data>/cache/sources`, where custom sources are cached; None keeps them in memory.
    pub cache: Option<std::path::PathBuf>,
    snapshots: std::sync::Mutex<std::collections::HashMap<String, std::sync::Arc<custom::snapshot::Snapshot>>>,
    assets: custom::host::AssetMemo,
    /// Project versions fetched this run (see [`pager::VersionCache`]); None fetches every time.
    versions: Option<std::sync::Arc<pager::VersionCache>>,
    /// The data folder (Horizon's signed lists, registry cache and builds); None in tests and examples.
    pub data: Option<std::path::PathBuf>,
    horizon: std::sync::Mutex<Option<std::sync::Arc<crate::horizon::registry::Cached>>>,
}

impl Content {
    /// Modrinth and CurseForge only, in that order.
    pub fn new(http: Http, curseforge_key: Option<String>) -> Self {
        Self::configured(http, &custom::builtins(), &[("curseforge".to_string(), curseforge_key.unwrap_or_default())].into(), None)
    }

    /// The sources in `list` (Settings → Sources, in priority order) with
    /// their API keys by id ("modrinth", "curseforge", custom ids).
    pub fn configured(http: Http, list: &[custom::SourceConfig], keys: &std::collections::HashMap<String, String>, cache: Option<std::path::PathBuf>) -> Self {
        let key = |id: &str| keys.get(id).map(|k| k.trim().to_string()).filter(|k| !k.is_empty());
        // Modrinth's key (optional) only ever goes to its API.
        let http = match key("modrinth") { Some(k) => http.with_scoped("api.modrinth.com", "Authorization", &k), None => http };
        let custom = list.iter().filter(|s| !s.builtin())
            .filter_map(|s| Some(custom::CustomSource { config: s.clone(), location: s.location().ok()?, key: key(&s.id) })).collect();
        Content {
            http, curseforge_key: key("curseforge"),
            order: list.iter().filter(|s| s.enabled).map(|s| s.source()).collect(),
            custom,
            names: list.iter().map(|s| (s.source().key(), s.name.clone())).collect(),
            cache, snapshots: Default::default(), assets: Default::default(), versions: None,
            data: None, horizon: Default::default(),
        }
    }

    /// Use the data folder at `root` for Horizon's lists, registry cache and builds.
    pub fn with_data(mut self, root: std::path::PathBuf) -> Self { self.data = Some(root); self }

    /// Horizon's mod registry (read again when the cached copy is old).
    pub async fn horizon_registry(&self) -> Result<std::sync::Arc<crate::horizon::registry::Cached>> {
        if let Some(c) = self.horizon.lock().unwrap().clone() { return Ok(c); }
        self.load_horizon(false).await
    }

    /// Read Horizon's registry again now (Settings → Sources → Refresh).
    pub async fn refresh_horizon(&self) -> Result<std::sync::Arc<crate::horizon::registry::Cached>> { self.load_horizon(true).await }

    async fn load_horizon(&self, force: bool) -> Result<std::sync::Arc<crate::horizon::registry::Cached>> {
        let paths = self.data.as_ref().map(Paths::new);
        let store = paths.as_ref().map(crate::horizon::lists);
        let cache = paths.as_ref().map(crate::horizon::cache_dir);
        let c = std::sync::Arc::new(crate::horizon::registry::load(&self.http, store.as_ref(), cache.as_deref(), force).await?);
        *self.horizon.lock().unwrap() = Some(c.clone());
        Ok(c)
    }

    /// What Horizon content `inst`'s build loads (else the newest downloaded build's, else the current API).
    pub fn horizon_support(&self, inst: Option<&Instance>) -> crate::horizon::registry::Support {
        let Some(d) = &self.data else { return Default::default() };
        let paths = Paths::new(d);
        if let Some(i) = inst.filter(|i| i.loader.kind == LoaderKind::Horizon)
            && let Some(r) = i.loader.version.as_deref().and_then(|v| crate::horizon::builds::read_record(&paths, v)) { return r.content(); }
        crate::horizon::builds::installed(&paths).first().map(|r| r.content()).unwrap_or_default()
    }

    /// The Minecraft version Horizon builds are made for.
    pub fn horizon_minecraft(&self) -> String {
        self.data.as_ref().and_then(|d| crate::horizon::builds::installed(&Paths::new(d)).into_iter().next()).map(|r| r.minecraft)
            .unwrap_or_else(|| crate::horizon::FALLBACK_MINECRAFT.into())
    }

    /// A source's display name.
    pub fn name_of(&self, s: &Source) -> String {
        self.names.get(&s.key()).cloned().unwrap_or_else(|| match s {
            Source::Modrinth => "Modrinth".into(), Source::CurseForge => "CurseForge".into(), Source::Horizon => "Horizon Mods".into(), Source::Custom(id) => id.clone(),
        })
    }

    pub fn enabled(&self, s: &Source) -> bool { self.order.contains(s) }

    fn cf(&self) -> Result<curseforge::Client<'_>> {
        match self.curseforge_key.as_deref().filter(|k| !k.is_empty()) {
            Some(k) => Ok(curseforge::Client { http: &self.http, key: k }),
            None => Err(Error::Other("CurseForge needs an API key (Settings → Sources).".into())),
        }
    }

    /// The page shown for a custom source's projects that have none of their own.
    fn custom_page(&self, id: &str) -> String { self.custom_source(id).map(|c| c.location.page()).unwrap_or_default() }

    /// Search every enabled source at once and interleave results by
    /// popularity, in priority order, so no source dominates the first page.
    async fn search_one(&self, s: &Source, q: &SearchQuery) -> Result<(Vec<Hit>, u64)> {
        match s {
            Source::Modrinth => modrinth::search(&self.http, q).await,
            Source::CurseForge => self.cf()?.search(q).await,
            Source::Custom(id) => Ok(self.snapshot(id).await?.search(s, &self.custom_page(id), q)),
            Source::Horizon => {
                let reg = self.horizon_registry().await?;
                Ok(reg.index.search(q, &self.horizon_support(None)))
            }
        }
    }

    /// Search one platform's sources and fold their hits (see [`group_hits`]).
    async fn search_side(&self, q: &SearchQuery, out: &mut SearchResults) -> Vec<Hit> {
        let searched = q.searched(&self.order);
        let results = futures::future::join_all(searched.iter().map(|s| self.search_one(s, q))).await;
        let mut lists = vec![];
        for (s, r) in searched.iter().zip(results) {
            match r {
                Ok((h, t)) => {
                    out.total += t;
                    if u64::from(q.offset) + (h.len() as u64) < t && !h.is_empty() { out.has_more = true; }
                    lists.push(h)
                }
                // No CurseForge key: just Modrinth (and the rest), as before.
                Err(e) => out.notices.push(prefixed(&self.name_of(s), e)),
            }
        }
        let max = lists.iter().map(Vec::len).max().unwrap_or(0);
        let mut hits = vec![];
        for i in 0..max { for l in &lists { if let Some(h) = l.get(i) { hits.push(h.clone()); } } }
        let hits = group_hits(hits, &self.order);
        // A project on several sources may have made only one source's page: look for it on the others.
        if q.platform == Platform::Java { self.enrich(hits, q.kind).await } else { hits }
    }

    /// Search every enabled source of the query's platform at once and interleave results by
    /// popularity, in priority order, so no source dominates the first page. Java and Horizon
    /// projects are never folded together; in Horizon's resource packs, Java's come along
    /// (they work in both), as separate entries.
    pub async fn search(&self, q: &SearchQuery) -> SearchResults {
        let mut out = SearchResults::default();
        let own = self.search_side(q, &mut out).await;
        let java = if q.platform == Platform::Horizon && q.kind == Kind::ResourcePack {
            let mut jq = q.clone();
            jq.platform = Platform::Java;
            jq.loader = None;
            if jq.minecraft.is_none() { jq.minecraft = Some(self.horizon_minecraft()); }
            self.search_side(&jq, &mut out).await
        } else { vec![] };
        let max = own.len().max(java.len());
        for i in 0..max {
            if let Some(h) = own.get(i) { out.hits.push(h.clone()); }
            if let Some(h) = java.get(i) { out.hits.push(h.clone()); }
        }
        // Every source sorted by downloads: one list by downloads too (stable, so ties keep the interleave).
        // Not with Java's resource packs beside Horizon's: their numbers would bury Horizon's own.
        if q.sort() == Sort::Downloads && java.is_empty() { out.hits.sort_by_key(|h| std::cmp::Reverse(h.downloads)); }
        out
    }

    /// Versions of a project, newest first, compatible with `inst` when given.
    pub async fn versions(&self, source: &Source, project: &str, inst: Option<&Instance>, kind: Kind) -> Result<Vec<FileRef>> {
        let compat = Compat::of(inst, kind);
        // Java mods, shaders and data packs don't work in Horizon (resource packs do), nor Horizon's in Java.
        if let Some(c) = compat && !source.serves(c.platform) && !(source.serves(Platform::Java) && platform_fits(Platform::Java, c.platform, kind)) {
            return Ok(vec![]);
        }
        match source {
            Source::Modrinth => pager::modrinth_versions(self, project, compat, kind).await,
            Source::CurseForge => self.cf()?.files(project, compat).await,
            Source::Custom(id) => self.snapshot(id).await?.versions(source, &self.custom_page(id), project, compat, kind),
            Source::Horizon => {
                let reg = self.horizon_registry().await?;
                reg.index.versions(project, compat.and_then(|c| c.minecraft), &self.horizon_support(inst))
            }
        }
    }

    /// Versions from every platform a project is on (see [`Hit::others`]),
    /// merged newest first. A platform that fails becomes a notice.
    pub async fn project_versions(&self, refs: &[ProjectRef], inst: Option<&Instance>, kind: Kind) -> VersionList {
        let rs = futures::future::join_all(refs.iter().map(|r| self.versions(&r.source, &r.id, inst, kind))).await;
        let mut out = VersionList::default();
        for (r, res) in refs.iter().zip(rs) {
            match res {
                Ok(v) => out.versions.extend(v),
                Err(e) => { let n = prefixed(&self.name_of(&r.source), e); if !out.notices.contains(&n) { out.notices.push(n); } }
            }
        }
        sort_newest_first(&mut out.versions);
        out
    }

    /// One specific version of a project.
    pub(crate) async fn version_file(&self, source: &Source, project: &str, version: &str) -> Result<FileRef> {
        let f = match source {
            Source::Modrinth => modrinth::version(&self.http, version).await?,
            Source::CurseForge => self.cf()?.file(project, version).await?,
            Source::Custom(id) => self.snapshot(id).await?.version(source, &self.custom_page(id), version)?,
            Source::Horizon => self.horizon_registry().await?.index.version(project, version)?,
        };
        if f.project_id != project { return Err(Error::Other("That version belongs to a different project.".into())); }
        Ok(f)
    }

    /// Install a project (and its required dependencies) into an instance.
    /// Returns files that must be downloaded by hand (author disallows
    /// third-party downloads) as (title, page url).
    pub async fn install(&self, paths: &Paths, inst: &Instance, source: &Source, project: &str, title: &str, kind: Kind) -> Result<Vec<(String, String)>> {
        self.install_version(paths, inst, source, project, title, kind, None, &[]).await
    }

    /// Install `version` of a project (its newest compatible one when None),
    /// plus required dependencies. `others` are the same project on other
    /// platforms: one of those already installed is replaced, so the project
    /// doesn't end up in the instance twice.
    #[allow(clippy::too_many_arguments)]
    pub async fn install_version(&self, paths: &Paths, inst: &Instance, source: &Source, project: &str, title: &str, kind: Kind,
                                 version: Option<&str>, others: &[ProjectRef]) -> Result<Vec<(String, String)>> {
        let others: Vec<ProjectRef> = others.iter().filter(|o| &o.source != source).cloned().collect();
        let root = (project.to_string(), title.to_string(), false, version.map(String::from));
        Ok(self.install_many(paths, inst, source, vec![root], kind, &others).await?.manual)
    }

    /// Install each root at its chosen (or newest) version, replacing what's
    /// there, plus any required dependencies not yet installed. Once the files
    /// are in, `replace` (the same projects from another platform) are removed.
    ///
    /// New files are downloaded into a staging folder first; only when every
    /// download worked are old versions removed and the new files moved into
    /// place, so a failed download changes nothing. A new version that must be
    /// downloaded by hand leaves the installed one (file and entry) as it is.
    pub(crate) async fn install_many(&self, paths: &Paths, inst: &Instance, source: &Source, roots: Vec<Root>, kind: Kind, replace: &[ProjectRef]) -> Result<ManyResult> {
        Box::pin(self.install_many_inner(paths, inst, source, roots, kind, replace)).await
    }

    async fn install_many_inner(&self, paths: &Paths, inst: &Instance, source: &Source, roots: Vec<Root>, kind: Kind, replace: &[ProjectRef]) -> Result<ManyResult> {
        let mut manifest = Manifest::load(paths, inst);
        // A modpack's own files: another version of one goes in beside it (see `Installed::over_pack`).
        let pack = modpack::pack_paths(paths, inst);
        let mut out = ManyResult::default();
        let forced: HashSet<String> = roots.iter().map(|r| r.0.clone()).collect();
        // A root's dependencies are mods when it's a mod; otherwise their own kind is looked up
        // (a shader or resource pack that needs a mod mustn't put the jar in shaderpacks/).
        let dep_kind = if kind == Kind::Mod { Some(Kind::Mod) } else { None };
        let mut queue: Vec<(Root, Option<Kind>)> = roots.into_iter().map(|r| (r, Some(kind))).collect();
        let mut seen = HashSet::new();
        let mut plans: Vec<Planned> = vec![];
        let mut jobs = vec![];
        // Required projects on another source (a custom source's mod needing Fabric API from Modrinth).
        let mut external: Vec<ProjectRef> = vec![];
        let game_dir = inst.game_dir(paths);
        let staging = paths.instance_dir(&inst.id).join(".perfectlauncher").join("staging")
            .join(chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default().to_string());
        while let Some(((pid, mut ptitle, is_dep, version), want)) = queue.pop() {
            if !seen.insert(pid.clone()) { continue; }
            let loose_dep = is_dep && !forced.contains(&pid);
            if loose_dep && manifest.has(source, &pid) { continue; }
            let mut want_kind = want.unwrap_or(Kind::Mod);
            // Dependencies: learn what they are when it matters, and skip one that's
            // already installed from another source (Fabric API from CurseForge, say).
            if loose_dep && (want.is_none() || manifest.items.iter().any(|i| &i.source != source))
                && let Ok(info) = self.project_info(source, &pid).await {
                    if want.is_none() {
                        want_kind = match info.kind {
                            Kind::Modpack => Kind::Mod,
                            Kind::Mod if kind == Kind::DataPack && inst.loader.kind == LoaderKind::Vanilla => Kind::DataPack,
                            k => k,
                        };
                    }
                    if manifest.same_elsewhere(source, &info.title, &info.slug) { continue; }
                    ptitle = info.title;
                }
            let old = manifest.find_installed(source, &pid, want_kind);
            // An installed project keeps its kind (updates don't know it).
            let kind_here = old.map(|o| manifest.items[o].kind).unwrap_or(want_kind);
            let f = match &version {
                Some(v) => self.version_file(source, &pid, v).await?,
                None => match self.versions(source, &pid, Some(inst), kind_here).await?.into_iter().next() {
                    Some(f) => f,
                    None if is_dep => continue,
                    None => return Err(Error::Other(format!("{ptitle} has no version for Minecraft {} with {:?}.", inst.minecraft, inst.loader.kind))),
                },
            };
            if loose_dep && manifest.items.iter().any(|i| &i.source != source && file_base(&i.path) == f.filename) { continue; }
            let old = old.map(|o| manifest.items[o].clone());
            // The modpack's file of this project (another version of it is the person's own).
            let pack_file = manifest.items.iter()
                .find(|i| pack.contains(&i.path) && &i.source == source && i.project_id == pid && i.kind == kind_here);
            if let Some(pf) = pack_file && file_base(&pf.path) == f.filename {
                return Err(Error::Other(if old.as_ref().is_some_and(|o| o.path == pf.path) {
                    format!("That's the version of {ptitle} the modpack already has.")
                } else {
                    format!("That's the version of {ptitle} that came with the modpack. Remove your copy and turn the modpack's back on instead.")
                }));
            }
            let (old, shadow) = match old {
                Some(o) if pack.contains(&o.path) => (None, Some(o)),
                o => (o, None),
            };
            // The new version keeps the old one's lock, icon and whether it was disabled.
            let disabled = old.as_ref().is_some_and(|o| is_disabled(&o.path));
            let rel = format!("{}/{}{}", kind_here.folder_for_file(inst, f.native), f.filename, if disabled { ".disabled" } else { "" });
            let staged = match &f.url {
                Some(url) if *source == Source::Horizon => {
                    // Horizon's registry: downloaded and checked now (content.md, "Before installing a
                    // file"), so a mod's own manifest can name its dependencies.
                    let s = staging.join(format!("{}-{}", plans.len(), f.filename));
                    let job = self.job(url, s.clone(), &f).await?;
                    let reg = self.horizon_registry().await?;
                    let checked = match download_all(&self.http, vec![job], 1, None).await {
                        Ok(()) => reg.index.check_file(&pid, &f.version_id, &s),
                        Err(e) => Err(e),
                    };
                    if let Err(e) = checked { let _ = std::fs::remove_dir_all(&staging); return Err(e); }
                    if kind_here == Kind::Mod && let Ok(m) = crate::horizon::hmod::read_manifest(&s) {
                        let support = self.horizon_support(Some(inst));
                        for r in m.requirements().into_iter().filter(|r| !r.optional) {
                            match reg.index.resolve(&r.id, &r.version, Some(&inst.minecraft), &support) {
                                Some(d) => queue.push(((r.id.clone(), r.id.clone(), true, Some(d.version_id)), Some(Kind::Mod))),
                                None if !manifest.has(source, &r.id) => {
                                    let _ = std::fs::remove_dir_all(&staging);
                                    return Err(Error::Other(format!("{ptitle} needs {} {}, which Horizon's registry doesn't have for this build.", r.id, r.version)));
                                }
                                None => {}
                            }
                        }
                    }
                    Some(s)
                }
                Some(url) => {
                    let s = staging.join(format!("{}-{}", plans.len(), f.filename));
                    jobs.push(self.job(url, s.clone(), &f).await?);
                    Some(s)
                }
                None => {
                    out.manual.push((if is_dep { pid.clone() } else { ptitle.clone() }, f.page.clone()));
                    out.not_installed.push(pid.clone());
                    None
                }
            };
            let item = Installed {
                source: source.clone(), project_id: pid.clone(), version_id: f.version_id.clone(), version_name: f.version_name.clone(),
                title: ptitle.clone(), kind: kind_here, path: rel, dependency: is_dep,
                locked: old.as_ref().is_some_and(|o| o.locked), icon: old.as_ref().or(shadow.as_ref()).and_then(|o| o.icon.clone()), requires: f.requires(),
                over_pack: shadow.is_some() || old.as_ref().is_some_and(|o| o.over_pack),
            };
            plans.push(Planned { item, old, staged, shadow: shadow.map(|s| s.path), filename: f.filename.clone() });
            for d in &f.required_deps { queue.push(((d.clone(), d.clone(), true, None), dep_kind)); }
            for d in &f.external_deps { if !external.contains(d) { external.push(d.clone()); } }
        }
        place(&self.http, &game_dir, &mut manifest, plans, jobs, &staging).await?;
        // (A pack file disabled above is still the pack's.)
        let in_pack = |p: &str| pack.contains(p) || pack.contains(p.trim_end_matches(".disabled"));
        for r in replace {
            while let Some(n) = manifest.items.iter().position(|i| i.source == r.source && i.project_id == r.id && !in_pack(&i.path)) {
                let old = manifest.items.remove(n);
                // Sources often serve the same file name: keep the new one.
                if !manifest.items.iter().any(|i| i.path == old.path) { let _ = std::fs::remove_file(game_dir.join(&old.path)); }
            }
            // A modpack's file from there stays, disabled.
            let theirs: Vec<String> = manifest.items.iter().filter(|i| i.source == r.source && i.project_id == r.id && in_pack(&i.path)).map(|i| i.path.clone()).collect();
            for p in theirs { disable_in_place(&game_dir, &mut manifest, &p)?; }
        }
        // Fill in titles for dependencies we only knew by id.
        for item in manifest.items.iter_mut().filter(|i| i.dependency && i.title == i.project_id) {
            if let Ok(t) = self.title(&item.source, &item.project_id).await { item.title = t; }
        }
        manifest.save(paths, inst)?;
        sync_horizon(paths, inst);
        // Dependencies on other sources, unless that project is installed already.
        let sources: std::collections::BTreeSet<Source> = external.iter().map(|r| r.source.clone()).collect();
        for src in sources {
            let manifest = Manifest::load(paths, inst);
            let roots: Vec<Root> = external.iter().filter(|r| r.source == src && !manifest.has(&src, &r.id))
                .map(|r| (r.id.clone(), r.id.clone(), true, None)).collect();
            if roots.is_empty() { continue; }
            match self.install_many(paths, inst, &src, roots, dep_kind.unwrap_or(Kind::Mod), &[]).await {
                Ok(r) => { out.manual.extend(r.manual); out.not_installed.extend(r.not_installed); }
                // The main install worked; a dependency that failed is reported with the manual ones.
                Err(e) => out.manual.push((format!("A dependency from {} couldn't be installed: {e}", self.name_of(&src)), String::new())),
            }
        }
        Ok(out)
    }

    /// Newer versions of everything installed that isn't locked (or a modpack's own file).
    pub async fn check_updates(&self, paths: &Paths, inst: &Instance) -> UpdateCheck {
        let mut manifest = Manifest::load(paths, inst);
        if identify_modrinth(&self.http, &mut manifest, &inst.game_dir(paths)).await { let _ = manifest.save(paths, inst); }
        // A modpack's own files update with the pack, never one by one (see `modpack::pack_paths`).
        let pack = modpack::pack_paths(paths, inst);
        let held = |i: &Installed| i.locked || pack.contains(&i.path);
        // Locked items aren't updated, but are looked at once to learn what they require.
        let items: Vec<(usize, &Installed)> = manifest.items.iter().enumerate()
            .filter(|(_, i)| !i.project_id.is_empty() && (!held(i) || i.requires.is_empty())).collect();
        // Eight at a time, so a big pack doesn't flood the sites.
        let mut results = vec![];
        for chunk in items.chunks(8) {
            let rs = futures::future::join_all(chunk.iter().map(|(_, i)| self.versions(&i.source, &i.project_id, Some(inst), i.kind))).await;
            results.extend(chunk.iter().copied().zip(rs));
        }
        let mut out = UpdateCheck::default();
        let mut requires = vec![];
        for ((n, i), r) in results {
            match r {
                Ok(files) => {
                    // Backfill what the installed version requires (manifests from before `requires`).
                    if let Some(cur) = files.iter().find(|f| f.version_id == i.version_id)
                        && cur.requires() != i.requires { requires.push((n, cur.requires())); }
                    if held(i) { continue; }
                    if let Some(f) = files.into_iter().next().filter(|f| f.version_id != i.version_id) {
                        out.updates.push(Update { source: i.source.clone(), project_id: i.project_id.clone(), title: i.title.clone(), current: i.version_name.clone(), latest: f.version_name, kind: i.kind });
                    }
                }
                Err(e) => {
                    let n = prefixed(&self.name_of(&i.source), e);
                    if !out.notices.contains(&n) { out.notices.push(n); }
                }
            }
        }
        if !requires.is_empty() {
            for (n, r) in requires { manifest.items[n].requires = r; }
            let _ = manifest.save(paths, inst);
        }
        out.updates.sort_by_key(|a| a.title.to_lowercase());
        out
    }

    /// Update one project, or everything that isn't locked when `only` is None.
    /// Returns what was updated, per-source problems, and files that must be
    /// downloaded by hand as (title, page url).
    pub async fn update(&self, paths: &Paths, inst: &Instance, only: Option<(&Source, &str)>) -> Result<(Vec<Update>, Vec<String>, Vec<(String, String)>)> {
        let mut check = self.check_updates(paths, inst).await;
        if let Some((src, pid)) = only {
            check.updates.retain(|u| &u.source == src && u.project_id == pid);
            if check.updates.is_empty() {
                if let Some(n) = check.notices.into_iter().next() { return Err(Error::Other(n)); }
                return Ok((vec![], vec![], vec![]));
            }
            check.notices.clear();
        }
        let manifest = Manifest::load(paths, inst);
        let pack = modpack::pack_paths(paths, inst);
        let mut manual = vec![];
        let sources: std::collections::BTreeSet<Source> = check.updates.iter().map(|u| u.source.clone()).collect();
        // Per kind, since a project can be installed both as a mod and as a data pack.
        for source in &sources {
            for kind in [Kind::Mod, Kind::ResourcePack, Kind::Shader, Kind::DataPack] {
                let roots: Vec<_> = check.updates.iter().filter(|u| &u.source == source && u.kind == kind).filter_map(|u| {
                    let item = manifest.items.iter().find(|i| &i.source == source && i.project_id == u.project_id && i.kind == kind && !pack.contains(&i.path))?;
                    Some((item.project_id.clone(), item.title.clone(), item.dependency, None))
                }).collect();
                if roots.is_empty() { continue; }
                manual.extend(self.install_many(paths, inst, source, roots, kind, &[]).await?.manual);
            }
        }
        Ok((check.updates, check.notices, manual))
    }

    /// A download of `url` for `f`: CurseForge's CDN wants the API key too, and
    /// a custom source's key goes to its own host (see [`Content::authorize`]).
    pub(crate) async fn job(&self, url: &str, dest: std::path::PathBuf, f: &FileRef) -> Result<Job> {
        let (url, headers) = self.authorize(url, Some(&f.source)).await?;
        let mut j = Job::new(url.clone(), dest).sha1(f.sha1.clone()).sha512(f.sha512.clone()).sha256(f.sha256.clone()).size(f.size);
        j.headers = headers;
        if f.source == Source::CurseForge && url.contains("forgecdn.net")
            && let Some(k) = &self.curseforge_key { j.headers.push(("x-api-key".into(), k.clone())); }
        Ok(j)
    }

    async fn title(&self, source: &Source, project: &str) -> Result<String> {
        match source {
            Source::Modrinth => modrinth::title(&self.http, project).await,
            Source::CurseForge => self.cf()?.title(project).await,
            Source::Custom(_) | Source::Horizon => Ok(self.project_info(source, project).await?.title),
        }
    }

    /// A project's title, slug and kind.
    pub async fn project_info(&self, source: &Source, project: &str) -> Result<ProjectInfo> {
        match source {
            Source::Modrinth => modrinth::info(&self.http, project).await,
            Source::CurseForge => self.cf()?.info(project).await,
            Source::Custom(id) => self.snapshot(id).await?.info(project),
            Source::Horizon => self.horizon_registry().await?.index.info(project),
        }
    }

    /// Remove a project: the person's own copy when the modpack has one too;
    /// the modpack's own files can't be removed (only disabled).
    pub fn remove(&self, paths: &Paths, inst: &Instance, source: &Source, project: &str) -> Result<()> {
        let mut m = Manifest::load(paths, inst);
        let pack = modpack::pack_paths(paths, inst);
        let same = |i: &Installed| &i.source == source && i.project_id == project;
        let own = m.items.iter().position(|i| same(i) && !pack.contains(&i.path));
        if own.is_none() && m.items.iter().any(|i| same(i) && pack.contains(&i.path)) { return Err(Error::Other(modpack::CANT_REMOVE.into())); }
        if let Some(i) = own {
            crate::recycle::remove(&inst.game_dir(paths).join(&m.items[i].path))?;
            m.items.remove(i);
        }
        m.save(paths, inst)
    }
}
/// Download `jobs` (into `staging`), then move each planned file into place,
/// replacing its old version, and record it in `manifest`. If any download
/// fails nothing is changed. Items needing a manual download keep their old
/// file and entry (new ones are listed so the file is recognised later).
async fn place(http: &Http, game_dir: &std::path::Path, manifest: &mut Manifest, plans: Vec<Planned>, jobs: Vec<Job>, staging: &std::path::Path) -> Result<()> {
    let cleanup = || {
        let _ = std::fs::remove_dir_all(staging);
        if let Some(parent) = staging.parent() { let _ = std::fs::remove_dir(parent); }
    };
    if let Err(err) = download_all(http, jobs, 8, None).await { cleanup(); return Err(err); }
    let r = (|| {
        for p in plans {
            let Some(staged) = p.staged else {
                if p.old.is_none() && p.shadow.is_none() { manifest.put(p.item); }
                continue;
            };
            if let Some(sp) = &p.shadow { disable_in_place(game_dir, manifest, sp)?; }
            if let Some(old) = &p.old {
                let _ = std::fs::remove_file(game_dir.join(&old.path));
                manifest.items.retain(|i| !(i.source == old.source && i.project_id == old.project_id && i.path == old.path));
            }
            let dest = game_dir.join(&p.item.path);
            crate::paths::ensure_parent(&dest).at(&dest)?;
            // Windows can't rename onto an existing file.
            if dest.is_file() { let _ = std::fs::remove_file(&dest); }
            std::fs::rename(&staged, &dest).at(&dest)?;
            // Worlds hold their own copies of data packs: update the ones that had the old file.
            if let (Kind::DataPack, Some(old)) = (p.item.kind, &p.old) {
                crate::worlds::replace_datapack_in_worlds(game_dir, file_base(&old.path), &dest, &p.filename);
            }
            manifest.put(p.item);
        }
        Ok(())
    })();
    cleanup();
    r
}

/// Disable the content file at `path` (a modpack's file the person replaced) and its entry.
fn disable_in_place(game_dir: &std::path::Path, manifest: &mut Manifest, path: &str) -> Result<()> {
    if is_disabled(path) { return Ok(()); }
    let off = format!("{path}.disabled");
    if game_dir.join(path).exists() {
        if game_dir.join(&off).exists() { let _ = std::fs::remove_file(game_dir.join(&off)); }
        std::fs::rename(game_dir.join(path), game_dir.join(&off)).at(game_dir.join(path))?;
    }
    for i in manifest.items.iter_mut().filter(|i| i.path == path) { i.path = off.clone(); }
    Ok(())
}

pub(crate) fn loader_slug(k: LoaderKind) -> Option<&'static str> {
    match k {
        LoaderKind::Vanilla => None,
        LoaderKind::Fabric => Some("fabric"),
        LoaderKind::Quilt => Some("quilt"),
        LoaderKind::Forge => Some("forge"),
        LoaderKind::NeoForge => Some("neoforge"),
        LoaderKind::Horizon => Some("horizon"),
    }
}

#[cfg(test)]
mod horizon_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instance::Loader;

    fn hit(source: Source, id: &str, slug: &str, title: &str, author: &str, downloads: u64) -> Hit {
        Hit { source, id: id.into(), slug: slug.into(), title: title.into(), summary: String::new(), author: author.into(),
              icon: None, downloads, url: format!("https://x/{slug}"), others: vec![], platform: crate::content::Platform::Java, native: false }
    }
    const MR: Source = Source::Modrinth;
    const CF: Source = Source::CurseForge;
    fn group_hits_mc(h: Vec<Hit>) -> Vec<Hit> { group_hits(h, &[MR, CF]) }

    #[test]
    fn groups_same_project_across_platforms() {
        let hits = vec![
            hit(MR, "AANobbMI", "sodium", "Sodium", "jellysquid3", 100),
            hit(CF, "394468", "sodium", "Sodium", "JellySquid", 50),
            hit(MR, "u6dRKJwZ", "jei", "Just Enough Items", "mezz", 10),
            hit(CF, "238222", "jei", "Just Enough Items (JEI)", "mezz", 400),
            hit(CF, "253449", "jade", "Jade 🔍", "Snownee", 7),
            hit(MR, "nvQzSEkH", "jade", "Jade", "Snownee", 3),
        ];
        let g = group_hits_mc(hits);
        assert_eq!(g.len(), 3);
        assert_eq!((g[0].source.clone(), g[0].id.as_str(), g[0].downloads), (MR, "AANobbMI", 150));
        assert_eq!((g[0].others[0].source.clone(), g[0].others[0].id.as_str(), g[0].others[0].downloads), (CF, "394468", 50));
        assert_eq!((g[1].title.as_str(), g[1].others[0].id.as_str(), g[1].downloads), ("Just Enough Items", "238222", 410));
        // CurseForge came first, but Modrinth becomes the main entry in that slot.
        assert_eq!((g[2].source.clone(), g[2].id.as_str(), g[2].title.as_str(), g[2].downloads), (MR, "nvQzSEkH", "Jade", 10));
        assert_eq!((g[2].others[0].source.clone(), g[2].others[0].id.as_str(), g[2].others[0].downloads), (CF, "253449", 7));
    }

    #[test]
    fn groups_across_any_number_of_sources_by_priority() {
        let fr = Source::Custom("friends".into());
        let hits = vec![
            hit(CF, "394468", "sodium", "Sodium", "JellySquid", 50),
            hit(fr.clone(), "sodium", "sodium", "Sodium", "jellysquid3", 1),
            hit(MR, "AANobbMI", "sodium", "Sodium", "jellysquid3", 100),
            hit(fr.clone(), "glow", "glow", "Glow", "friend", 3),
        ];
        // The custom source first, then Modrinth, then CurseForge.
        let g = group_hits(hits.clone(), &[fr.clone(), MR, CF]);
        assert_eq!(g.len(), 2);
        assert_eq!((g[0].source.clone(), g[0].id.as_str(), g[0].downloads), (fr.clone(), "sodium", 151));
        let others: Vec<Source> = g[0].others.iter().map(|o| o.source.clone()).collect();
        assert_eq!(others, [MR, CF]);
        assert_eq!(g[1].id, "glow");
        // Another order picks another main entry; the slot stays where the group's first hit was.
        let g = group_hits(hits, &[CF, MR, fr.clone()]);
        assert_eq!((g[0].source.clone(), g[0].others.iter().map(|o| o.source.clone()).collect::<Vec<_>>()), (CF, vec![MR, fr.clone()]));
        // Two hits from one source matching the same project: nothing groups.
        let g = group_hits(vec![hit(MR, "a", "x", "X", "me", 1), hit(fr.clone(), "b", "x", "X", "me", 1), hit(fr.clone(), "c", "x", "X", "me", 1)], &[MR, fr]);
        assert_eq!(g.len(), 3);
    }

    #[test]
    fn requires_across_sources() {
        let fr = Source::Custom("friends".into());
        let mut glow = dep_item("mods/glow.jar", "glow", false, &["glowlib", "modrinth:fabric-api"]);
        glow.source = fr.clone();
        let mut lib = dep_item("mods/glowlib.jar", "glowlib", true, &[]);
        lib.source = fr.clone();
        let api = dep_item("mods/fabric-api.jar", "fabric-api", true, &[]);
        let m = Manifest { items: vec![glow, lib, api] };
        assert_eq!(m.dependents("mods/fabric-api.jar").len(), 1);
        assert_eq!(m.dependents("mods/glowlib.jar").len(), 1);
        assert!(m.orphans().is_empty());
        let mut m2 = m.clone();
        m2.items.remove(0);
        let o: Vec<&str> = m2.orphans_of(&fr, &["glowlib".into(), "modrinth:fabric-api".into()]).iter().map(|i| i.title.as_str()).collect();
        assert_eq!(o, ["glowlib", "fabric-api"]);
    }

    #[test]
    fn same_title_alone_does_not_group() {
        // Different slug and author: probably a different project with the same name.
        let g = group_hits_mc(vec![hit(MR, "a", "backpacks", "Backpacks", "alice", 1), hit(CF, "b", "simple-backpacks", "Backpacks", "bob", 1)]);
        assert_eq!(g.len(), 2);
        assert!(g.iter().all(|h| h.others.is_empty()));
        // Same slug but a different title isn't enough either.
        let g = group_hits_mc(vec![hit(MR, "a", "create", "Create", "simibubi", 1), hit(CF, "b", "create", "Create Fabric", "other", 1)]);
        assert_eq!(g.len(), 2);
    }

    #[test]
    fn never_groups_within_one_platform_or_ambiguously() {
        let g = group_hits_mc(vec![hit(MR, "a", "x", "X", "me", 1), hit(MR, "b", "x", "X", "me", 1)]);
        assert_eq!(g.len(), 2);
        // Two Modrinth hits both match one CurseForge hit: leave all three alone.
        let g = group_hits_mc(vec![
            hit(MR, "a", "tweaks", "Tweaks", "me", 1), hit(CF, "c", "tweaks", "Tweaks", "me", 1), hit(MR, "b", "tweaks-2", "Tweaks", "me", 1),
        ]);
        assert_eq!(g.len(), 3);
        assert!(g.iter().all(|h| h.others.is_empty()));
    }

    #[test]
    fn empty_titles_never_match() {
        let g = group_hits_mc(vec![hit(MR, "a", "x", "🔍", "me", 1), hit(CF, "b", "x", "🔍", "me", 1)]);
        assert_eq!(g.len(), 2);
    }

    #[test]
    fn old_hits_and_files_deserialize() {
        let h: Hit = serde_json::from_str(r#"{"source":"modrinth","id":"a","slug":"a","title":"A","summary":"","author":"","icon":null,"downloads":1,"url":""}"#).unwrap();
        assert!(h.others.is_empty());
        let f: FileRef = serde_json::from_str(r#"{"source":"curseforge","project_id":"1","version_id":"2","version_name":"v","filename":"a.jar","url":null,"sha1":null,"size":null,"required_deps":[],"page":""}"#).unwrap();
        assert!(f.published.is_empty() && f.game_versions.is_empty() && f.loaders.is_empty());
    }

    #[test]
    fn versions_sort_newest_first_across_platforms() {
        let f = |src, id: &str, date: &str| FileRef { source: src, project_id: "p".into(), version_id: id.into(), version_name: id.into(),
            filename: String::new(), url: None, sha1: None, size: None, required_deps: vec![], page: String::new(),
            published: date.into(), game_versions: vec![], loaders: vec![], sha512: None, external_deps: vec![], sha256: None, native: false };
        let mut v = vec![
            f(MR, "old", "2024-01-02T10:00:00.123456Z"), f(CF, "none", ""),
            f(CF, "new", "2024-03-01T00:00:00Z"), f(MR, "mid", "2024-02-01T00:00:00+02:00"),
        ];
        sort_newest_first(&mut v);
        let ids: Vec<&str> = v.iter().map(|f| f.version_id.as_str()).collect();
        assert_eq!(ids, ["new", "mid", "old", "none"]);
    }

    #[test]
    fn compat_filters_loader_only_for_mods() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path());
        let inst = Instance::new(&paths, "T", "1.21.4", Loader { kind: LoaderKind::Fabric, version: None });
        assert_eq!(Compat::of(Some(&inst), Kind::Mod).unwrap().loader, Some(LoaderKind::Fabric));
        assert_eq!(Compat::of(Some(&inst), Kind::ResourcePack).unwrap().loader, None);
        assert_eq!(Compat::of(Some(&inst), Kind::Shader).unwrap().minecraft, Some("1.21.4"));
        assert!(Compat::of(Some(&inst), Kind::Modpack).is_none());
        assert!(Compat::of(None, Kind::Mod).is_none());
    }

    #[test]
    fn old_manifests_load_unlocked() {
        let m: Manifest = serde_json::from_str(r#"{"items":[{"source":"modrinth","project_id":"P","version_id":"V","version_name":"1.0","title":"T","kind":"mod","path":"mods/a.jar"}]}"#).unwrap();
        assert!(!m.items[0].locked && !m.items[0].dependency);
    }

    fn dep_item(path: &str, project: &str, dependency: bool, requires: &[&str]) -> Installed {
        Installed { source: MR, project_id: project.into(), version_id: "v".into(), version_name: "1".into(), title: project.into(),
            kind: Kind::of_path(path), path: path.into(), dependency, locked: false, icon: None, requires: requires.iter().map(|s| s.to_string()).collect(), over_pack: false }
    }

    #[test]
    fn dependents_and_orphans() {
        let m = Manifest { items: vec![
            dep_item("mods/sodium.jar", "sodium", false, &["fabric-api"]),
            dep_item("mods/iris.jar.disabled", "iris", false, &["fabric-api", "sodium"]),
            dep_item("mods/fabric-api.jar", "fabric-api", true, &[]),
            dep_item("mods/cloth.jar", "cloth", true, &["arch"]),
            dep_item("mods/arch.jar", "arch", true, &[]),
            dep_item("mods/modmenu.jar", "modmenu", false, &[]),
        ] };
        // Disabled Iris doesn't count as needing anything.
        let d: Vec<&str> = m.dependents("mods/fabric-api.jar").iter().map(|i| i.title.as_str()).collect();
        assert_eq!(d, ["sodium"]);
        assert!(m.dependents("mods/sodium.jar").is_empty());
        // Cloth is needed by nothing; Arch only by Cloth, so it goes too.
        let o: Vec<&str> = m.orphans().iter().map(|i| i.title.as_str()).collect();
        assert_eq!(o, ["cloth", "arch"]);
        // What removing something that needed Cloth left behind.
        let o: Vec<&str> = m.orphans_of(&MR, &["cloth".into()]).iter().map(|i| i.title.as_str()).collect();
        assert_eq!(o, ["cloth", "arch"]);
        assert!(m.orphans_of(&MR, &["fabric-api".into()]).is_empty());
        assert!(m.orphans_of(&CF, &["cloth".into()]).is_empty());

        // Without Sodium, Fabric API is unused too.
        let mut m2 = m.clone();
        m2.items.remove(0);
        let o: Vec<&str> = m2.orphans_of(&MR, &["fabric-api".into()]).iter().map(|i| i.title.as_str()).collect();
        assert_eq!(o, ["fabric-api"]);
        // A dependency the person later installed themselves isn't an orphan.
        m2.items[1].dependency = false;
        assert!(m2.orphans_of(&MR, &["fabric-api".into()]).is_empty());
    }

    #[test]
    fn data_packs_and_mods_of_one_project_stay_apart() {
        let m = Manifest { items: vec![dep_item("mods/terralith.jar", "terralith", false, &[]), dep_item("resourcepacks/x.zip", "x", false, &[])] };
        assert_eq!(m.find_installed(&MR, "terralith", Kind::Mod), Some(0));
        assert_eq!(m.find_installed(&MR, "terralith", Kind::DataPack), None);
        // Updates ask for a mod and find whatever kind is installed.
        assert_eq!(m.find_installed(&MR, "x", Kind::Mod), Some(1));
        let m = Manifest { items: vec![dep_item("datapacks/terralith.zip", "terralith", false, &[])] };
        assert_eq!(m.find_installed(&MR, "terralith", Kind::DataPack), Some(0));
        assert_eq!(m.find_installed(&MR, "terralith", Kind::Mod), None);
        assert_eq!(Kind::of_path("datapacks/a.zip"), Kind::DataPack);
        assert_eq!(serde_json::to_string(&Kind::DataPack).unwrap(), r#""datapack""#);
    }

    #[test]
    fn disable_enable_and_remove() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path());
        let inst = Instance::new(&paths, "T", "1.21.4", Loader { kind: LoaderKind::Fabric, version: None });
        let game = inst.game_dir(&paths);
        std::fs::create_dir_all(game.join("mods")).unwrap();
        std::fs::write(game.join("mods/a.jar"), b"x").unwrap();
        std::fs::write(game.join("mods/local.jar"), b"x").unwrap();
        Manifest { items: vec![Installed {
            source: Source::Modrinth, project_id: "P".into(), version_id: "V".into(), version_name: "1".into(),
            title: "A".into(), kind: Kind::Mod, path: "mods/a.jar".into(), dependency: true, locked: false, icon: None, requires: vec![], over_pack: false,
        }] }.save(&paths, &inst).unwrap();
        assert_eq!(Manifest::set_enabled(&paths, &inst, "mods/a.jar", false).unwrap(), "mods/a.jar.disabled");
        assert!(game.join("mods/a.jar.disabled").exists());
        assert_eq!(Manifest::load(&paths, &inst).items[0].path, "mods/a.jar.disabled");
        assert_eq!(Manifest::set_enabled(&paths, &inst, "mods/a.jar.disabled", true).unwrap(), "mods/a.jar");
        Manifest::set_enabled(&paths, &inst, "mods/local.jar", false).unwrap();
        assert!(game.join("mods/local.jar.disabled").exists());
        Manifest::remove_path(&paths, &inst, "mods/local.jar.disabled").unwrap();
        Manifest::remove_path(&paths, &inst, "mods/a.jar").unwrap();
        assert!(Manifest::load(&paths, &inst).items.is_empty());
        assert!(std::fs::read_dir(game.join("mods")).unwrap().next().is_none());
        for bad in ["../x", "mods/../../x", "saves/w", "mods/", "mods/a/b"] {
            assert!(Manifest::remove_path(&paths, &inst, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_pack_file_and_the_persons_own_version() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path());
        let inst = Instance::new(&paths, "T", "1.21.4", Loader { kind: LoaderKind::Fabric, version: None });
        let game = inst.game_dir(&paths);
        std::fs::create_dir_all(game.join("mods")).unwrap();
        for f in ["mods/x-1.jar.disabled", "mods/x-2.jar", "mods/user.jar"] { std::fs::write(game.join(f), b"x").unwrap(); }
        let mut m = Manifest { items: vec![
            dep_item("mods/x-1.jar.disabled", "x", false, &[]),
            Installed { over_pack: true, ..dep_item("mods/x-2.jar", "x", false, &[]) },
            dep_item("mods/user.jar", "user", false, &["x"]),
        ] };
        // Installs and updates go to the person's copy.
        assert_eq!(m.find_installed(&MR, "x", Kind::Mod), Some(1));
        assert_eq!(m.partner("mods/x-2.jar").map(|i| i.path.as_str()), Some("mods/x-1.jar.disabled"));
        assert_eq!(m.shadowed(), HashSet::from(["mods/x-1.jar.disabled".to_string()]));
        // Removing the disabled pack copy breaks nothing; their copy is what's needed.
        assert!(m.dependents("mods/x-1.jar.disabled").is_empty());
        assert_eq!(m.dependents("mods/x-2.jar").len(), 1);
        m.items[0].path = "mods/x-1.jar".into();
        // With both on, neither is needed on its own.
        assert!(m.dependents("mods/x-2.jar").is_empty());
        m.items[0].path = "mods/x-1.jar.disabled".into();
        m.save(&paths, &inst).unwrap();
        // "Lock updates" pins only their copy.
        Manifest::set_locked(&paths, &inst, &MR, "x", true).unwrap();
        let locked: Vec<bool> = Manifest::load(&paths, &inst).items.iter().map(|i| i.locked).collect();
        assert_eq!(locked, [false, true, false]);
        // Turning the pack's back on turns theirs off: never two versions at once.
        assert_eq!(Manifest::set_enabled(&paths, &inst, "mods/x-1.jar.disabled", true).unwrap(), "mods/x-1.jar");
        assert!(game.join("mods/x-1.jar").exists() && game.join("mods/x-2.jar.disabled").exists());
        let paths_now: Vec<String> = Manifest::load(&paths, &inst).items.into_iter().map(|i| i.path).collect();
        assert_eq!(paths_now, ["mods/x-1.jar", "mods/x-2.jar.disabled", "mods/user.jar"]);
    }

    /// A tiny HTTP server for tests: path -> body (unknown paths answer empty).
    pub(crate) fn serve(files: std::collections::HashMap<String, Vec<u8>>) -> String {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let Ok(mut s) = s else { continue };
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req.split_whitespace().nth(1).unwrap_or("/").trim_start_matches('/').to_string();
                let body = files.get(&path).cloned().unwrap_or_default();
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = s.write_all(&body);
            }
        });
        format!("http://127.0.0.1:{port}")
    }

    fn planned(path: &str, old: Option<&Installed>, staged: Option<std::path::PathBuf>) -> Planned {
        let mut item = dep_item(path, "P", false, &[]);
        item.version_id = "new".into();
        Planned { item, old: old.cloned(), staged, shadow: None, filename: path.rsplit('/').next().unwrap().into() }
    }

    #[tokio::test]
    async fn failed_download_keeps_the_old_version() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("game");
        let staging = dir.path().join("staging/1");
        std::fs::create_dir_all(game.join("mods")).unwrap();
        std::fs::write(game.join("mods/a-1.jar"), b"old").unwrap();
        let old = dep_item("mods/a-1.jar", "P", false, &[]);
        let base = serve([("a-2.jar".to_string(), b"new".to_vec())].into());
        let http = Http::new();

        // Wrong checksum: the download fails and nothing changes.
        let mut m = Manifest { items: vec![old.clone()] };
        let job = Job::new(format!("{base}/a-2.jar"), staging.join("0-a-2.jar")).sha1(Some("0".repeat(40)));
        let r = place(&http, &game, &mut m, vec![planned("mods/a-2.jar", Some(&old), Some(staging.join("0-a-2.jar")))], vec![job], &staging).await;
        assert!(r.is_err());
        assert_eq!(std::fs::read(game.join("mods/a-1.jar")).unwrap(), b"old");
        assert!(!game.join("mods/a-2.jar").exists() && !staging.exists());
        assert_eq!(m.items.len(), 1);
        assert_eq!(m.items[0].path, "mods/a-1.jar");

        // Needs a manual download: the old file and entry stay.
        let r = place(&http, &game, &mut m, vec![planned("mods/a-2.jar", Some(&old), None)], vec![], &staging).await;
        assert!(r.is_ok());
        assert!(game.join("mods/a-1.jar").exists());
        assert_eq!((m.items.len(), m.items[0].path.as_str()), (1, "mods/a-1.jar"));

        // Works: the new file replaces the old one, with one entry.
        let job = Job::new(format!("{base}/a-2.jar"), staging.join("0-a-2.jar"));
        place(&http, &game, &mut m, vec![planned("mods/a-2.jar", Some(&old), Some(staging.join("0-a-2.jar")))], vec![job], &staging).await.unwrap();
        assert!(!game.join("mods/a-1.jar").exists());
        assert_eq!(std::fs::read(game.join("mods/a-2.jar")).unwrap(), b"new");
        assert_eq!((m.items.len(), m.items[0].path.as_str(), m.items[0].version_id.as_str()), (1, "mods/a-2.jar", "new"));
    }

    #[tokio::test]
    async fn same_file_name_update_replaces_in_place() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path().join("game");
        let staging = dir.path().join("staging/1");
        std::fs::create_dir_all(game.join("mods")).unwrap();
        // Same size as the new file: the downloader would trust it if it went straight to the path.
        std::fs::write(game.join("mods/a.jar"), b"old").unwrap();
        let old = dep_item("mods/a.jar", "P", false, &[]);
        let base = serve([("a.jar".to_string(), b"new".to_vec())].into());
        let mut m = Manifest { items: vec![old.clone()] };
        let job = Job::new(format!("{base}/a.jar"), staging.join("0-a.jar")).size(Some(3));
        place(&Http::new(), &game, &mut m, vec![planned("mods/a.jar", Some(&old), Some(staging.join("0-a.jar")))], vec![job], &staging).await.unwrap();
        assert_eq!(std::fs::read(game.join("mods/a.jar")).unwrap(), b"new");
        assert_eq!(m.items.len(), 1);
    }

    #[test]
    fn recognises_a_project_installed_from_the_other_site() {
        let mut fabric = dep_item("mods/fabric-api-0.1.jar", "306612", true, &[]);
        fabric.source = CF;
        fabric.title = "Fabric API".into();
        let m = Manifest { items: vec![fabric] };
        assert!(m.same_elsewhere(&MR, "Fabric API", "fabric-api"));
        assert!(m.same_elsewhere(&MR, "Something", "fabricapi"));
        assert!(!m.same_elsewhere(&CF, "Fabric API", "fabric-api"));
        assert!(!m.same_elsewhere(&MR, "Cloth Config API", "cloth-config"));
        assert_eq!(file_base("mods/x.jar.disabled"), "x.jar");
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
            title: "Tracked".into(), kind: Kind::Mod, path: "mods/tracked.jar".into(), dependency: false, locked: true, icon: None, requires: vec![], over_pack: false,
        }] };
        let names: Vec<String> = m.local_files(&paths, &inst).into_iter().map(|f| f.path).collect();
        assert_eq!(names, ["resourcepacks/Folder Pack", "mods/mine.jar", "resourcepacks/pack.zip"]);
    }
}
