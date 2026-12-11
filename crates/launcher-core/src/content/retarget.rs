//! Move an instance to another Minecraft version and/or loader, taking its
//! content along: each project goes to a version made for the target, stays
//! when its current version already fits, or is disabled (or removed) when
//! nothing fits. Files the launcher can't identify are left alone.
//!
//! `plan` only looks; `apply` does it, optionally on a copy of the instance.
//! The loader profile itself is installed on the next launch
//! (`loaders::ensure_profile`), so applying only rewrites `instance.json`.

use super::{identify_modrinth, loader_slug, prefixed, Content, FileRef, Installed, Kind, LocalFile, Manifest, Root, Source};
use crate::instance::{Instance, Loader, LoaderKind};
use crate::paths::Paths;
use crate::{install, java, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Where the instance should go.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Target { pub minecraft: String, pub loader: Loader }

impl Target {
    /// `inst` as it will be after the change (used for compatibility lookups).
    fn instance(&self, inst: &Instance) -> Instance {
        let mut t = inst.clone();
        t.minecraft = self.minecraft.clone();
        t.loader = self.loader.clone();
        t
    }
    fn label(&self) -> String {
        match loader_name(self.loader.kind) {
            None => format!("Minecraft {}", self.minecraft),
            Some(l) => format!("{l} {}", self.minecraft),
        }
    }
}

fn loader_name(k: LoaderKind) -> Option<&'static str> {
    match k {
        LoaderKind::Vanilla => None,
        LoaderKind::Fabric => Some("Fabric"),
        LoaderKind::Quilt => Some("Quilt"),
        LoaderKind::Forge => Some("Forge"),
        LoaderKind::NeoForge => Some("NeoForge"),
        LoaderKind::Horizon => Some("Horizon"),
    }
}

/// What happens to one content item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    /// Switches to `to_version`.
    Update,
    /// The current version already works with the target.
    Keep,
    /// No version fits the target: disabled (or removed, if chosen).
    Disable,
    /// A local or unidentified file, or the site couldn't be asked: left as is.
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanItem {
    pub title: String,
    /// None for local files.
    pub source: Option<Source>,
    #[serde(default)]
    pub project_id: String,
    pub kind: Kind,
    pub path: String,
    /// The installed version's name (or the file name when unknown).
    pub current: String,
    pub action: Action,
    pub to_version_id: Option<String>,
    pub to_version: Option<String>,
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub dependency: bool,
    #[serde(default)]
    pub disabled: bool,
    /// Why, when it isn't obvious (lock overridden, site error, local file).
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Plan {
    pub target: Target,
    pub items: Vec<PlanItem>,
    /// Things to know before applying (modpack link, Java override).
    pub warnings: Vec<String>,
}

/// How to apply a plan.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Options {
    /// Change a copy of the instance, leaving the original as it is.
    pub copy: bool,
    /// Delete content with no compatible version instead of disabling it.
    pub remove_incompatible: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Changed { pub title: String, pub from: String, pub to: String }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Failed { pub title: String, pub error: String }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Outcome {
    /// The changed instance (the copy when `Options::copy`).
    pub instance: Instance,
    pub updated: Vec<Changed>,
    pub kept: usize,
    pub disabled: Vec<String>,
    pub removed: Vec<String>,
    pub unknown: usize,
    pub failed: Vec<Failed>,
    /// Files the author only allows from CurseForge's site, as (title, page).
    pub manual: Vec<(String, String)>,
    pub notices: Vec<String>,
}

/// Progress: (stage, done, total). Stages: "copy", "check", "update", "disable", "save".
pub type Progress<'a> = &'a (dyn Fn(&str, usize, usize) + Send + Sync);

/// Versions found per project: the target-compatible ones, or the site's error.
pub type Found = HashMap<(Source, String), std::result::Result<Vec<FileRef>, String>>;

/// Whether a version file works with the target. Resource packs and shaders
/// only need the Minecraft version; mods also need the loader (Quilt runs
/// Fabric mods). Empty lists mean the site didn't say, which counts as a fit
/// since the site already filtered by them.
pub fn fits(f: &FileRef, kind: Kind, target: &Target) -> bool {
    if !f.game_versions.is_empty() && !f.game_versions.iter().any(|v| v == &target.minecraft) { return false; }
    if kind != Kind::Mod || f.loaders.is_empty() { return true; }
    let Some(want) = loader_slug(target.loader.kind) else { return false };
    let has = |l: &str| f.loaders.iter().any(|x| x.eq_ignore_ascii_case(l));
    has(want) || (target.loader.kind == LoaderKind::Quilt && has("fabric"))
}

/// Decide what happens to every item. Pure: `found` holds whatever the sites
/// returned for each tracked project.
pub fn classify(items: &[Installed], local: &[LocalFile], found: &Found, target: &Target) -> Vec<PlanItem> {
    let vanilla = target.loader.kind == LoaderKind::Vanilla;
    // A modpack's file the person replaced with their own version: theirs moves, the pack's stays off.
    let shadowed = Manifest { items: items.to_vec() }.shadowed();
    let mut out = vec![];
    for i in items {
        let mut p = PlanItem {
            title: i.title.clone(), source: Some(i.source.clone()), project_id: i.project_id.clone(), kind: i.kind, path: i.path.clone(),
            current: if i.version_name.is_empty() { file_name(&i.path) } else { i.version_name.clone() },
            action: Action::Unknown, to_version_id: None, to_version: None,
            locked: i.locked, dependency: i.dependency, disabled: super::is_disabled(&i.path), note: None,
        };
        if i.project_id.is_empty() {
            p.note = Some("Came with a modpack and couldn't be identified, so it's left as it is.".into());
        } else if shadowed.contains(&i.path) {
            p.action = Action::Disable;
            p.note = Some("The modpack's copy, which your own version replaced. It stays disabled.".into());
        } else if vanilla && i.kind == Kind::Mod {
            p.action = Action::Disable;
            p.note = Some("Vanilla Minecraft can't load mods.".into());
        } else {
            match found.get(&(i.source.clone(), i.project_id.clone())) {
                None => p.note = Some("Wasn't checked.".into()),
                Some(Err(e)) => p.note = Some(format!("Couldn't check: {e}")),
                Some(Ok(files)) => {
                    let fit: Vec<&FileRef> = files.iter().filter(|f| fits(f, i.kind, target)).collect();
                    if fit.iter().any(|f| f.version_id == i.version_id) {
                        p.action = Action::Keep;
                    } else if let Some(f) = fit.first() {
                        p.action = Action::Update;
                        p.to_version_id = Some(f.version_id.clone());
                        p.to_version = Some(f.version_name.clone());
                        if i.locked { p.note = Some("Locked, but its version has to change. It stays locked afterwards.".into()); }
                    } else {
                        p.action = Action::Disable;
                        p.note = Some(format!("No version for {}.", if i.kind == Kind::Mod { target.label() } else { format!("Minecraft {}", target.minecraft) }));
                    }
                }
            }
        }
        out.push(p);
    }
    for f in local {
        out.push(PlanItem {
            title: f.name.trim_end_matches(".disabled").to_string(), source: None, project_id: String::new(), kind: f.kind, path: f.path.clone(),
            current: file_name(&f.path), action: Action::Unknown, to_version_id: None, to_version: None,
            locked: false, dependency: false, disabled: super::is_disabled(&f.path),
            note: Some(if vanilla && f.kind == Kind::Mod { "Your own file. Vanilla Minecraft won't load it, but it's left in place." } else { "Your own file: the launcher can't tell if it works, so it's left as it is." }.into()),
        });
    }
    out
}

fn file_name(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).trim_end_matches(".disabled").to_string()
}

/// A warning when the Java override that applies (the instance's own, else
/// the global one in Settings) is older than the target needs.
async fn java_warning(c: &Content, paths: &Paths, inst: &Instance, global_java: Option<&str>, minecraft: &str) -> Option<String> {
    let own = inst.java_path.as_deref().filter(|p| !p.trim().is_empty());
    let (java_path, from_instance) = match own {
        Some(p) => (p, true),
        None => (global_java.filter(|p| !p.trim().is_empty())?, false),
    };
    let major = java_major(std::path::Path::new(java_path))?;
    let (v, _) = install::resolve_chain(&c.http, paths, minecraft).await.ok()?;
    let required = v.java_version.map(|j| j.major_version).unwrap_or(8);
    (major < required).then(|| if from_instance {
        format!("This instance is set to use Java {major} ({java_path}), but Minecraft {minecraft} needs Java {required}. \
                 Pick Automatic or a newer Java in the instance's Settings → Java before playing.")
    } else {
        format!("Perfect Launcher is set to use Java {major} ({java_path}) for every instance, but Minecraft {minecraft} needs Java {required}. \
                 Pick Automatic or a newer Java in Settings → Java, or choose one for this instance in its Settings, before playing.")
    })
}

/// The major version of the Java at `java` (…/bin/java), from its `release` file.
fn java_major(java: &std::path::Path) -> Option<u32> {
    let home = java.parent()?.parent()?;
    let (major, ..) = java::parse_release(&std::fs::read_to_string(home.join("release")).ok()?)?;
    Some(major)
}

/// What changing `inst` to `target` would do, without changing anything.
/// `global_java` is the Java path set in Settings, if any.
pub async fn plan(c: &Content, paths: &Paths, inst: &Instance, target: &Target, global_java: Option<&str>) -> Plan {
    let mut manifest = Manifest::load(paths, inst);
    if identify_modrinth(&c.http, &mut manifest, &inst.game_dir(paths)).await { let _ = manifest.save(paths, inst); }
    let local = manifest.local_files(paths, inst);
    let tinst = target.instance(inst);
    let vanilla = target.loader.kind == LoaderKind::Vanilla;
    let wanted: Vec<&Installed> = manifest.items.iter()
        .filter(|i| !i.project_id.is_empty() && !(vanilla && i.kind == Kind::Mod)).collect();

    // Eight at a time, so a big pack doesn't flood the sites.
    let mut found = Found::new();
    for chunk in wanted.chunks(8) {
        let rs = futures::future::join_all(chunk.iter().map(|i| lookup(c, &tinst, i))).await;
        for (i, r) in chunk.iter().zip(rs) { found.insert((i.source.clone(), i.project_id.clone()), r); }
    }

    let mut warnings = vec![];
    if inst.source.is_some() {
        warnings.push("This instance came from a modpack. Changing its version detaches it from the pack, so it won't get the pack's updates.".into());
    }
    if let Some(w) = java_warning(c, paths, inst, global_java, &target.minecraft).await { warnings.push(w); }
    let mut errors: Vec<String> = found.values().filter_map(|r| r.as_ref().err().cloned()).collect();
    errors.sort();
    errors.dedup();
    warnings.extend(errors.into_iter().map(|e| format!("{e} Items from there are left as they are.")));
    Plan { target: target.clone(), items: classify(&manifest.items, &local, &found, target), warnings }
}

/// Target-compatible versions of one project. CurseForge tags Quilt files
/// separately, so a Quilt target also looks at Fabric files there.
async fn lookup(c: &Content, tinst: &Instance, i: &Installed) -> std::result::Result<Vec<FileRef>, String> {
    let err = |e: crate::Error| prefixed(&c.name_of(&i.source), e);
    let mut v = c.versions(&i.source, &i.project_id, Some(tinst), i.kind).await.map_err(err)?;
    if i.source == Source::CurseForge && i.kind == Kind::Mod && tinst.loader.kind == LoaderKind::Quilt {
        let mut fabric = tinst.clone();
        fabric.loader.kind = LoaderKind::Fabric;
        if let Ok(more) = c.versions(&i.source, &i.project_id, Some(&fabric), i.kind).await {
            v.extend(more.into_iter().filter(|f| !f.loaders.iter().any(|l| l == "quilt")));
        }
    }
    Ok(v)
}

/// Change `inst` (or a copy of it) to `target`: update, keep, disable or
/// remove each content item as `plan` decides, then save the new version and
/// loader. Item failures are reported in the outcome, not as an error.
pub async fn apply(c: &Content, paths: &Paths, inst: &Instance, target: &Target, options: Options, global_java: Option<&str>, progress: Progress<'_>) -> Result<Outcome> {
    let mut work = if options.copy {
        progress("copy", 0, 0);
        inst.duplicate(paths, &format!("{} ({})", inst.name, target.label()))?
    } else { inst.clone() };

    progress("check", 0, 0);
    let plan = plan(c, paths, &work, target, global_java).await;
    let mut tinst = target.instance(&work);
    // Leaving the pack: its files are updated in place like any other.
    tinst.source = None;
    let mut out = Outcome {
        instance: work.clone(), updated: vec![], kept: 0, disabled: vec![], removed: vec![], unknown: 0,
        failed: vec![], manual: vec![], notices: vec![],
    };

    // Updates, a few per install so one bad file doesn't stop the rest.
    let updates: Vec<&PlanItem> = plan.items.iter().filter(|p| p.action == Action::Update).collect();
    let total = updates.len();
    let mut done = 0;
    // Grouped by kind too: install_many tells a data pack and a mod of the same project apart by kind.
    let sources: std::collections::BTreeSet<Source> = updates.iter().filter_map(|p| p.source.clone()).collect();
    let groups = sources.into_iter()
        .flat_map(|s| [Kind::Mod, Kind::ResourcePack, Kind::Shader, Kind::DataPack].into_iter().map(move |k| (s.clone(), k)));
    for (source, kind) in groups {
        let mine: Vec<&PlanItem> = updates.iter().copied().filter(|p| p.source.as_ref() == Some(&source) && p.kind == kind).collect();
        for chunk in mine.chunks(8) {
            progress("update", done, total);
            let root = |p: &PlanItem| -> Root { (p.project_id.clone(), p.title.clone(), p.dependency, p.to_version_id.clone()) };
            // A failed batch changes nothing, so each item can be tried again on its own.
            // Items whose new version must be downloaded by hand keep their old file: they're
            // listed under `manual`, not as updated.
            match c.install_many(paths, &tinst, &source, chunk.iter().map(|p| root(p)).collect(), kind, &[]).await {
                Ok(r) => {
                    out.updated.extend(chunk.iter().filter(|p| !r.not_installed.contains(&p.project_id)).map(|p| changed(p)));
                    out.manual.extend(r.manual);
                }
                Err(_) => for p in chunk {
                    match c.install_many(paths, &tinst, &source, vec![root(p)], kind, &[]).await {
                        Ok(r) => {
                            if !r.not_installed.contains(&p.project_id) { out.updated.push(changed(p)); }
                            out.manual.extend(r.manual);
                        }
                        Err(e) => out.failed.push(Failed { title: p.title.clone(), error: e.to_string() }),
                    }
                },
            }
            done += chunk.len();
        }
    }
    progress("update", total, total);

    // Nothing fits: disable or remove.
    let gone: Vec<&PlanItem> = plan.items.iter().filter(|p| p.action == Action::Disable).collect();
    for (n, p) in gone.iter().enumerate() {
        progress("disable", n, gone.len());
        // An update above may have renamed it (a dependency pulled in at a new version).
        let m = Manifest::load(paths, &work);
        let path = m.items.iter().find(|i| i.path == p.path)
            .or_else(|| m.items.iter().find(|i| Some(&i.source) == p.source.as_ref() && i.project_id == p.project_id && i.kind == p.kind && !i.over_pack))
            .map(|i| i.path.clone())
            .unwrap_or_else(|| p.path.clone());
        let r = if options.remove_incompatible {
            Manifest::remove_path(paths, &work, &path).map(|_| &mut out.removed)
        } else if super::is_disabled(&path) {
            Ok(&mut out.disabled)
        } else {
            Manifest::set_enabled(paths, &work, &path, false).map(|_| &mut out.disabled)
        };
        match r {
            Ok(list) => list.push(p.title.clone()),
            Err(e) => out.failed.push(Failed { title: p.title.clone(), error: e.to_string() }),
        }
    }

    progress("save", 0, 0);
    out.kept = plan.items.iter().filter(|p| p.action == Action::Keep).count();
    out.unknown = plan.items.iter().filter(|p| p.action == Action::Unknown).count();
    work.minecraft = target.minecraft.clone();
    work.loader = target.loader.clone();
    if work.loader.kind == LoaderKind::Vanilla { work.loader.version = None; }
    // Its content no longer matches the pack it came from.
    work.source = None;
    work.save(paths)?;
    out.instance = work;
    // Pass on the Java and site warnings; the modpack one is done with.
    out.notices = plan.warnings.into_iter().filter(|w| !w.starts_with("This instance came from a modpack")).collect();
    Ok(out)
}

fn changed(p: &PlanItem) -> Changed {
    Changed { title: p.title.clone(), from: p.current.clone(), to: p.to_version.clone().unwrap_or_default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MR: Source = Source::Modrinth;
    const CF: Source = Source::CurseForge;

    fn target(mc: &str, kind: LoaderKind) -> Target { Target { minecraft: mc.into(), loader: Loader { kind, version: None } } }
    fn item(source: Source, id: &str, version: &str, kind: Kind, locked: bool) -> Installed {
        Installed {
            source, project_id: id.into(), version_id: version.into(), version_name: format!("{id} {version}"), title: id.to_uppercase(),
            kind, path: format!("{}/{id}.jar", kind.folder()), dependency: false, locked, icon: None, requires: vec![], over_pack: false,
        }
    }
    fn file(source: Source, id: &str, version: &str, mc: &[&str], loaders: &[&str]) -> FileRef {
        FileRef {
            source, project_id: id.into(), version_id: version.into(), version_name: format!("{id} {version}"), filename: format!("{id}-{version}.jar"),
            url: Some("https://x".into()), sha1: None, size: None, required_deps: vec![], page: String::new(), published: String::new(),
            game_versions: mc.iter().map(|s| s.to_string()).collect(), loaders: loaders.iter().map(|s| s.to_string()).collect(), sha512: None, external_deps: vec![], sha256: None, native: false,
        }
    }
    fn by_id<'a>(plan: &'a [PlanItem], id: &str) -> &'a PlanItem { plan.iter().find(|p| p.project_id == id || p.path.ends_with(id)).unwrap() }

    #[test]
    fn classifies_update_keep_disable_and_unknown() {
        let t = target("1.21.5", LoaderKind::Fabric);
        let items = vec![
            item(MR, "sodium", "old", Kind::Mod, false),
            item(MR, "lithium", "both", Kind::Mod, false),
            item(CF, "jei", "old", Kind::Mod, false),
            item(MR, "iris", "old", Kind::Mod, true),
            item(CF, "faithful", "old", Kind::ResourcePack, false),
            item(MR, "", "", Kind::Mod, false),
            item(CF, "nokey", "old", Kind::Mod, false),
        ];
        let local = vec![LocalFile { name: "mine.jar".into(), kind: Kind::Mod, path: "mods/mine.jar".into() }];
        let mut found = Found::new();
        found.insert((MR, "sodium".into()), Ok(vec![file(MR, "sodium", "new", &["1.21.5"], &["fabric"]), file(MR, "sodium", "older", &["1.21.5"], &["fabric"])]));
        found.insert((MR, "lithium".into()), Ok(vec![file(MR, "lithium", "newer", &["1.21.5"], &["fabric"]), file(MR, "lithium", "both", &["1.21.4", "1.21.5"], &["fabric"])]));
        found.insert((CF, "jei".into()), Ok(vec![]));
        found.insert((MR, "iris".into()), Ok(vec![file(MR, "iris", "new", &["1.21.5"], &["fabric", "quilt"])]));
        // A resource pack's "loader" is irrelevant.
        found.insert((CF, "faithful".into()), Ok(vec![file(CF, "faithful", "new", &["1.21.5"], &[])]));
        found.insert((CF, "nokey".into()), Err("CurseForge needs an API key.".into()));
        let plan = classify(&items, &local, &found, &t);

        let p = by_id(&plan, "sodium");
        assert_eq!((p.action, p.to_version_id.as_deref(), p.to_version.as_deref()), (Action::Update, Some("new"), Some("sodium new")));
        // The current version already fits: it stays even though a newer one exists.
        assert_eq!(by_id(&plan, "lithium").action, Action::Keep);
        assert_eq!(by_id(&plan, "jei").action, Action::Disable);
        let iris = by_id(&plan, "iris");
        assert_eq!(iris.action, Action::Update);
        assert!(iris.locked && iris.note.as_deref().unwrap().contains("Locked"));
        assert_eq!(by_id(&plan, "faithful").action, Action::Update);
        let unidentified = plan.iter().find(|p| p.source == Some(MR) && p.project_id.is_empty()).unwrap();
        assert_eq!(unidentified.action, Action::Unknown);
        let nokey = by_id(&plan, "nokey");
        assert_eq!(nokey.action, Action::Unknown);
        assert!(nokey.note.as_deref().unwrap().contains("API key"));
        let mine = by_id(&plan, "mine.jar");
        assert_eq!((mine.action, mine.source.clone(), mine.title.as_str()), (Action::Unknown, None, "mine.jar"));
        assert_eq!(plan.len(), 8);
    }

    #[test]
    fn checks_loader_only_for_mods_and_quilt_takes_fabric() {
        let quilt = target("1.21.4", LoaderKind::Quilt);
        let fabric_mod = file(CF, "a", "1", &["1.21.4"], &["fabric"]);
        let forge_mod = file(CF, "a", "2", &["1.21.4"], &["forge"]);
        assert!(fits(&fabric_mod, Kind::Mod, &quilt));
        assert!(!fits(&forge_mod, Kind::Mod, &quilt));
        assert!(!fits(&fabric_mod, Kind::Mod, &target("1.21.4", LoaderKind::NeoForge)));
        assert!(!fits(&file(MR, "a", "1", &["1.21.4"], &["quilt"]), Kind::Mod, &target("1.21.4", LoaderKind::Fabric)));
        // Shaders and packs only care about the Minecraft version.
        let shader = file(MR, "s", "1", &["1.21.4"], &["iris", "optifine"]);
        assert!(fits(&shader, Kind::Shader, &target("1.21.4", LoaderKind::Forge)));
        assert!(!fits(&shader, Kind::Shader, &target("1.21.5", LoaderKind::Forge)));
        // A file the site returned without tags is trusted (the site filtered already).
        assert!(fits(&file(CF, "a", "3", &[], &[]), Kind::Mod, &quilt));
    }

    #[test]
    fn vanilla_disables_mods_but_keeps_packs() {
        let t = target("1.21.4", LoaderKind::Vanilla);
        let items = vec![item(MR, "sodium", "v", Kind::Mod, false), item(MR, "pack", "v", Kind::ResourcePack, false)];
        let mut found = Found::new();
        found.insert((MR, "pack".into()), Ok(vec![file(MR, "pack", "v", &["1.21.4"], &["minecraft"])]));
        let plan = classify(&items, &[], &found, &t);
        assert_eq!(by_id(&plan, "sodium").action, Action::Disable);
        assert_eq!(by_id(&plan, "pack").action, Action::Keep);
    }

    #[test]
    fn the_pack_copy_beside_the_persons_own_stays_off() {
        let t = target("1.21.5", LoaderKind::Fabric);
        let pack = Installed { path: "mods/x.jar.disabled".into(), ..item(MR, "x", "old", Kind::Mod, false) };
        let own = Installed { path: "mods/x-2.jar".into(), over_pack: true, ..item(MR, "x", "mine", Kind::Mod, false) };
        let mut found = Found::new();
        found.insert((MR, "x".into()), Ok(vec![file(MR, "x", "new", &["1.21.5"], &["fabric"])]));
        let plan = classify(&[pack, own], &[], &found, &t);
        let action = |path: &str| plan.iter().find(|p| p.path == path).unwrap().action;
        assert_eq!(action("mods/x.jar.disabled"), Action::Disable);
        assert_eq!(action("mods/x-2.jar"), Action::Update);
    }

    #[test]
    fn plan_round_trips_through_json() {
        let t = target("1.21.4", LoaderKind::Fabric);
        let plan = Plan { target: t.clone(), items: classify(&[item(MR, "a", "v", Kind::Mod, false)], &[], &Found::new(), &t), warnings: vec![] };
        let json = serde_json::to_string(&plan).unwrap();
        assert!(json.contains(r#""action":"unknown""#));
        let back: Plan = serde_json::from_str(&json).unwrap();
        assert_eq!(back.items[0].project_id, "a");
    }
}
