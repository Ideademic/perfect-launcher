//! The pre-launch mod check: read what every enabled mod jar declares
//! ([`super::modmeta`]) and find what the loader itself would refuse to start
//! with (a mod twice, a missing or too old dependency, the wrong Minecraft or
//! loader, a mod that breaks another, a Forge ordering cycle), plus softer
//! warnings (conflicts, recommended mods missing, jars for another loader).
//!
//! [`check`] is pure (tested on made-up jars); [`check_instance`] reads an
//! instance's `mods/` with two caches: per instance
//! `.perfectlauncher/modcheck.json` (file size + mtime → SHA-1, and the
//! problem sets the person chose not to be asked about again) and a global
//! `cache/modmeta.json` (SHA-1 → what the jar declares).
//!
//! Anything that can't be judged (a snapshot's Minecraft id against a range,
//! a version that isn't in the shape the range needs) is never a problem.

use super::custom::fileinfo::known_library;
use super::modmeta::{self, DeclaredMod, DepKind, Format, ModMeta};
use super::modversion::{describe_maven, fabric_cmp, fabric_satisfies, maven_cmp, maven_satisfies};
use super::{Manifest, Source};
use crate::instance::{Instance, LoaderKind};
use crate::paths::Paths;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Severity { Error, Warning }

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ProblemKind {
    /// The same mod id in two jars.
    Duplicate,
    /// A required mod isn't there.
    Missing,
    /// A required mod is there, in a version outside the range.
    Version,
    /// The mod is made for another Minecraft version.
    Minecraft,
    /// The mod needs another version of the loader.
    Loader,
    /// A mod that breaks this one (Fabric `breaks`, Forge `incompatible`) is there.
    Breaks,
    /// Forge: an optional mod is there but in a version outside the range.
    OptionalVersion,
    /// Forge: mods that must load before each other.
    Cycle,
    /// Fabric `conflicts`, NeoForge `discouraged` (a warning).
    Conflicts,
    /// A recommended mod isn't there (a warning).
    Recommends,
    /// A jar made for another loader (a warning: the loader ignores it).
    WrongLoader,
}

/// A project that would fix a missing or old dependency.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Suggest { pub source: Source, pub project_id: String, pub title: String }

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Problem {
    pub severity: Severity,
    pub kind: ProblemKind,
    /// The mod with the problem (for a duplicate: the id, with `file` the copy to turn off).
    pub mod_id: String,
    pub mod_name: String,
    /// Its jar ("mods/x.jar").
    pub file: String,
    /// The other mod involved (dependency, the mod it breaks, the next in a cycle).
    pub other_id: Option<String>,
    pub other_name: Option<String>,
    /// Jars of the other mod (for a duplicate: the other copies).
    pub other_files: Vec<String>,
    /// The versions wanted, as written ("any" when any version does).
    pub want: Option<String>,
    /// The version there is.
    pub have: Option<String>,
    pub suggest: Option<Suggest>,
    /// Stable id of this problem (what "Don't ask again" remembers, via the set).
    pub key: String,
}

impl Problem {
    /// One English sentence for the game log (the UI builds its own, translated, from the fields).
    pub fn sentence(&self) -> String {
        let other = self.other_name.clone().or_else(|| self.other_id.clone()).unwrap_or_default();
        let want = self.want.clone().unwrap_or_default();
        let have = self.have.clone().unwrap_or_default();
        let tag = if self.severity == Severity::Error { "Mod problem" } else { "Mod warning" };
        let text = match self.kind {
            ProblemKind::Duplicate => format!("{} is installed twice ({} and {}).", self.mod_name, self.file, self.other_files.join(", ")),
            ProblemKind::Missing => format!("{} needs {other} ({want}), which isn't installed.", self.mod_name),
            ProblemKind::Version => format!("{} needs {other} {want}, but {have} is installed.", self.mod_name),
            ProblemKind::Minecraft => format!("{} is made for Minecraft {want}, not {have}.", self.mod_name),
            ProblemKind::Loader => format!("{} needs {other} {want}, but this instance has {have}.", self.mod_name),
            ProblemKind::Breaks => format!("{} doesn't work with {other} ({}).", self.mod_name, self.other_files.join(", ")),
            ProblemKind::OptionalVersion => format!("{} only works with {other} {want}, but {have} is installed.", self.mod_name),
            ProblemKind::Cycle => format!("{} can't load: these mods each want to load first ({want}).", self.mod_name),
            ProblemKind::Conflicts => format!("{} may not work well with {other}.", self.mod_name),
            ProblemKind::Recommends => format!("{} works better with {other}, which isn't installed.", self.mod_name),
            ProblemKind::WrongLoader => format!("{} ({}) is a {have} mod, so {want} doesn't load it.", self.mod_name, self.file),
        };
        format!("{tag}: {text}")
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Report {
    /// Errors first, then warnings.
    pub problems: Vec<Problem>,
    /// Identifies this set of errors ("" when there are none).
    pub set_key: String,
    /// Jars looked at.
    pub checked: usize,
}

impl Report {
    pub fn errors(&self) -> impl Iterator<Item = &Problem> { self.problems.iter().filter(|p| p.severity == Severity::Error) }
    pub fn warnings(&self) -> impl Iterator<Item = &Problem> { self.problems.iter().filter(|p| p.severity == Severity::Warning) }
}

/// One enabled jar in `mods/`.
#[derive(Debug, Clone)]
pub struct Jar {
    /// "mods/x.jar".
    pub file: String,
    pub meta: ModMeta,
    /// Installed through the launcher (in the content manifest).
    pub tracked: bool,
}

/// The game the jars are for.
#[derive(Debug, Clone)]
pub struct Env { pub minecraft: String, pub loader: LoaderKind, pub loader_version: Option<String> }

/// Dependency ids that are never checked: Java, the language providers, libraries the loaders ship.
fn skipped(id: &str) -> bool {
    matches!(id, "java" | "javafml" | "lowcodefml" | "fml" | "mcp" | "mixinextras" | "mixin" | "kotlinforforge_language")
}

/// A Minecraft release id (1.21.4): ranges only mean something for those.
fn release_like(v: &str) -> bool { !v.is_empty() && v.split('.').all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())) }

fn loader_name(l: LoaderKind) -> &'static str {
    match l { LoaderKind::Fabric => "Fabric", LoaderKind::Quilt => "Quilt", LoaderKind::Forge => "Forge", LoaderKind::NeoForge => "NeoForge", LoaderKind::Vanilla => "Minecraft", LoaderKind::Horizon => "Horizon" }
}
fn format_name(f: Format) -> &'static str {
    match f { Format::Fabric => "Fabric", Format::Quilt => "Quilt", Format::Forge => "Forge", Format::NeoForge => "NeoForge", Format::None => "" }
}

/// Something that provides an id: a mod (own id, a `provides`, or nested inside another jar) or the game/loader.
#[derive(Debug, Clone)]
struct Prov { version: String, file: String, name: String, builtin: bool }

/// The mods of a jar this loader loads.
fn accepted<'a>(meta: &'a ModMeta, env: &Env) -> Vec<&'a DeclaredMod> {
    let neo_new = env.loader == LoaderKind::NeoForge && (!release_like(&env.minecraft) || maven_cmp(&env.minecraft, "1.20.5").is_ge());
    let pick = |f: Format| meta.of(f).collect::<Vec<_>>();
    match env.loader {
        LoaderKind::Fabric => pick(Format::Fabric),
        LoaderKind::Quilt => if meta.has(Format::Quilt) { pick(Format::Quilt) } else { pick(Format::Fabric) },
        LoaderKind::Forge => pick(Format::Forge),
        LoaderKind::NeoForge => if meta.has(Format::NeoForge) { pick(Format::NeoForge) } else if !neo_new { pick(Format::Forge) } else { vec![] },
        LoaderKind::Vanilla | LoaderKind::Horizon => vec![],
    }
}

fn fabricish(f: Format) -> bool { matches!(f, Format::Fabric | Format::Quilt) }

/// Whether `version` is in a dependency's range (`None`: can't tell).
fn in_range(format: Format, range: &[String], version: &str) -> Option<bool> {
    if range.is_empty() { return Some(true); }
    if version.trim().is_empty() { return None; }
    if fabricish(format) { fabric_satisfies(range, version) } else { maven_satisfies(&range[0], version) }
}

/// A range as shown: Fabric's alternatives joined with " or ", Maven's simplified.
fn describe(format: Format, range: &[String]) -> String {
    if range.is_empty() || range.iter().all(|r| r.trim().is_empty() || r.trim() == "*") { return "any".into(); }
    if fabricish(format) { range.join(" or ") } else { describe_maven(&range[0]) }
}

fn short_hash(parts: &[&str]) -> String {
    use sha1::Digest as _;
    let mut h = sha1::Sha1::new();
    for p in parts { h.update(p.as_bytes()); h.update(b"\n"); }
    hex::encode(h.finalize())[..16].to_string()
}

/// Which copy of a duplicated mod to suggest turning off: an untracked one, else the oldest.
fn copy_to_turn_off(copies: &[(&Jar, &DeclaredMod)]) -> usize {
    if let Some(i) = copies.iter().position(|(j, _)| !j.tracked) && copies.iter().any(|(j, _)| j.tracked) { return i; }
    let older = |a: &DeclaredMod, b: &DeclaredMod| -> bool {
        let c = if fabricish(a.format) { fabric_cmp(&a.version, &b.version) } else { Some(maven_cmp(&a.version, &b.version)) };
        c.is_some_and(|c| c.is_lt())
    };
    let mut pick = copies.len() - 1;
    for i in 0..copies.len() { if older(copies[i].1, copies[pick].1) { pick = i; } }
    pick
}

/// Check enabled jars for what the loader of `env` would refuse (errors) or should be told about (warnings).
pub fn check(jars: &[Jar], env: &Env) -> Report {
    if matches!(env.loader, LoaderKind::Vanilla | LoaderKind::Horizon) { return Report::default(); }
    let mut jars: Vec<&Jar> = jars.iter().filter(|j| j.file.starts_with("mods/") && j.file.ends_with(".jar")).collect();
    jars.sort_by(|a, b| a.file.cmp(&b.file));
    let mut problems: Vec<Problem> = vec![];
    let connector = jars.iter().any(|j| j.meta.mods.iter().any(|m| m.id == "connector" && matches!(m.format, Format::Forge | Format::NeoForge)));

    // What loads, and what's for another loader.
    let mut loaded: Vec<(&Jar, &DeclaredMod)> = vec![];
    for j in &jars {
        let mods = accepted(&j.meta, env);
        if mods.is_empty() {
            let fabric_on_forge = connector && (j.meta.has(Format::Fabric) || j.meta.has(Format::Quilt));
            if j.meta.format != Format::None && !fabric_on_forge {
                let m = &j.meta.mods[0];
                problems.push(Problem {
                    severity: Severity::Warning, kind: ProblemKind::WrongLoader, mod_id: m.id.clone(), mod_name: m.name.clone(), file: j.file.clone(),
                    other_id: None, other_name: None, other_files: vec![], want: Some(loader_name(env.loader).into()), have: Some(format_name(j.meta.format).into()),
                    suggest: None, key: format!("wrong_loader:{}", j.file),
                });
            }
            continue;
        }
        loaded.extend(mods.into_iter().filter(|m| m.environment != "server").map(|m| (*j, m)));
    }

    // Everything that answers to an id.
    let mut provided: HashMap<String, Vec<Prov>> = HashMap::new();
    let mut add = |id: &str, p: Prov| { if !id.is_empty() { provided.entry(id.to_string()).or_default().push(p); } };
    fn nested_into(m: &DeclaredMod, file: &str, add: &mut dyn FnMut(&str, Prov)) {
        for n in &m.nested {
            let p = Prov { version: n.version.clone(), file: file.to_string(), name: n.name.clone(), builtin: false };
            add(&n.id, p.clone());
            for x in &n.provides { add(x, p.clone()); }
            nested_into(n, file, add);
        }
    }
    for (j, m) in &loaded {
        let p = Prov { version: m.version.clone(), file: j.file.clone(), name: m.name.clone(), builtin: false };
        add(&m.id, p.clone());
        for x in &m.provides { add(x, p.clone()); }
        nested_into(m, &j.file, &mut add);
    }
    let lv = env.loader_version.clone().unwrap_or_default();
    let builtin = |name: &str, version: &str| Prov { version: version.to_string(), file: String::new(), name: name.to_string(), builtin: true };
    add("minecraft", builtin("Minecraft", &env.minecraft));
    match env.loader {
        LoaderKind::Fabric => add("fabricloader", builtin("Fabric Loader", &lv)),
        LoaderKind::Quilt => { add("quilt_loader", builtin("Quilt Loader", &lv)); add("fabricloader", builtin("Quilt Loader", &lv)); }
        LoaderKind::Forge => add("forge", builtin("Forge", &lv)),
        LoaderKind::NeoForge => {
            add("neoforge", builtin("NeoForge", &lv));
            // NeoForge for 1.20.1 still answers to Forge's id.
            if env.minecraft == "1.20.1" { add("forge", builtin("NeoForge", &lv)); }
        }
        LoaderKind::Vanilla | LoaderKind::Horizon => {}
    }

    // The same mod twice (nested copies are fine: the loader picks one).
    let mut by_id: HashMap<&str, Vec<(&Jar, &DeclaredMod)>> = HashMap::new();
    for (j, m) in &loaded { by_id.entry(m.id.as_str()).or_default().push((*j, *m)); }
    let mut dup_ids: Vec<&&str> = by_id.keys().filter(|id| { let v = &by_id[**id]; v.iter().map(|(j, _)| &j.file).collect::<HashSet<_>>().len() > 1 }).collect();
    dup_ids.sort();
    for id in dup_ids {
        let copies = &by_id[*id];
        let off = copy_to_turn_off(copies);
        let keep: Vec<&(&Jar, &DeclaredMod)> = copies.iter().enumerate().filter(|(i, _)| *i != off).map(|(_, c)| c).collect();
        let mut files: Vec<&str> = copies.iter().map(|(j, _)| j.file.as_str()).collect();
        files.sort();
        problems.push(Problem {
            severity: Severity::Error, kind: ProblemKind::Duplicate, mod_id: id.to_string(), mod_name: copies[off].1.name.clone(), file: copies[off].0.file.clone(),
            other_id: None, other_name: None, other_files: keep.iter().map(|(j, _)| j.file.clone()).collect(),
            want: keep.first().map(|(_, m)| m.version.clone()), have: Some(copies[off].1.version.clone()), suggest: None,
            key: format!("duplicate:{id}:{}", files.join("|")),
        });
    }

    // Dependencies.
    let loader_ids = ["fabricloader", "quilt_loader", "forge", "neoforge"];
    for (j, m) in &loaded {
        if connector && fabricish(m.format) && matches!(env.loader, LoaderKind::Forge | LoaderKind::NeoForge) { continue; }
        // Several missing modules of one library (Fabric API's fabric-*-v1) become one problem.
        let mut missing_libs: HashSet<&'static str> = HashSet::new();
        for d in &m.deps {
            let id = d.id.as_str();
            if id.is_empty() || id == m.id || skipped(id) { continue; }
            if env.loader == LoaderKind::Quilt && id == "fabricloader" { continue; }
            if d.side.as_deref() == Some("SERVER") { continue; }
            if d.unless.as_deref().is_some_and(|u| provided.contains_key(u)) { continue; }
            let provs: Vec<&Prov> = provided.get(id).map(|v| v.iter().collect()).unwrap_or_default();
            let judge = |p: &Prov| -> Option<bool> {
                if id == "minecraft" && !release_like(&p.version) { return None; }
                in_range(m.format, &d.range, &p.version)
            };
            let results: Vec<Option<bool>> = provs.iter().map(|p| judge(p)).collect();
            let fits = if results.contains(&Some(true)) { Some(true) } else if !results.is_empty() && results.iter().all(|r| *r == Some(false)) { Some(false) } else { None };
            let want = describe(m.format, &d.range);
            let have = { let mut v: Vec<String> = provs.iter().map(|p| p.version.clone()).filter(|v| !v.is_empty()).collect(); v.dedup(); (!v.is_empty()).then(|| v.join(", ")) };
            let other_files = { let mut f: Vec<String> = provs.iter().filter(|p| !p.file.is_empty() && p.file != j.file).map(|p| p.file.clone()).collect(); f.sort(); f.dedup(); f };
            let other_name = provs.first().map(|p| p.name.clone());
            let suggest = known_library(id).map(|(pid, title)| Suggest { source: Source::Modrinth, project_id: pid.into(), title: title.into() });
            let mk = |severity, kind, key: String, other_name: Option<String>, suggest: Option<Suggest>| Problem {
                severity, kind, mod_id: m.id.clone(), mod_name: m.name.clone(), file: j.file.clone(), other_id: Some(id.to_string()),
                other_name, other_files: other_files.clone(), want: Some(want.clone()), have: have.clone(), suggest, key,
            };
            match d.kind {
                DepKind::Required if provs.is_empty() => {
                    match known_library(id) {
                        Some((pid, title)) => {
                            if !missing_libs.insert(pid) { continue; }
                            let mut p = mk(Severity::Error, ProblemKind::Missing, format!("missing:{}:{pid}", m.id), Some(title.into()), suggest.clone());
                            p.other_id = Some(if pid == "P7dR8mSH" { "fabric-api".into() } else { id.to_string() });
                            problems.push(p);
                        }
                        None => problems.push(mk(Severity::Error, ProblemKind::Missing, format!("missing:{}:{id}", m.id), None, None)),
                    }
                }
                DepKind::Required if fits == Some(false) => {
                    let kind = if id == "minecraft" { ProblemKind::Minecraft }
                        else if loader_ids.contains(&id) && provs.iter().all(|p| p.builtin) { ProblemKind::Loader }
                        else { ProblemKind::Version };
                    let key = format!("{}:{}:{id}:{}", serde_json::to_value(kind).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default(), m.id, have.clone().unwrap_or_default());
                    let suggest = if kind == ProblemKind::Version { suggest } else { None };
                    problems.push(mk(Severity::Error, kind, key, other_name.clone(), suggest));
                }
                DepKind::Recommends if provs.is_empty() => {
                    problems.push(mk(Severity::Warning, ProblemKind::Recommends, format!("recommends:{}:{id}", m.id), known_library(id).map(|(_, t)| t.to_string()), suggest));
                }
                DepKind::Optional if !fabricish(m.format) && !provs.is_empty() && fits == Some(false) => {
                    problems.push(mk(Severity::Error, ProblemKind::OptionalVersion, format!("optional_version:{}:{id}:{}", m.id, have.clone().unwrap_or_default()), other_name.clone(), suggest));
                }
                DepKind::Breaks | DepKind::Incompatible | DepKind::Conflicts | DepKind::Discouraged => {
                    // Only other jars count (a jar doesn't break what it carries itself).
                    let others: Vec<&&Prov> = provs.iter().filter(|p| p.file != j.file && !p.builtin).collect();
                    if others.is_empty() { continue; }
                    let hit = others.iter().map(|p| judge(p)).collect::<Vec<_>>();
                    if !hit.contains(&Some(true)) { continue; }
                    let hard = matches!(d.kind, DepKind::Breaks | DepKind::Incompatible);
                    let (severity, kind) = if hard { (Severity::Error, ProblemKind::Breaks) } else { (Severity::Warning, ProblemKind::Conflicts) };
                    let tag = if hard { "breaks" } else { "conflicts" };
                    let mut p = mk(severity, kind, format!("{tag}:{}:{id}", m.id), other_name.clone(), None);
                    p.other_files = { let mut f: Vec<String> = others.iter().map(|p| p.file.clone()).collect(); f.sort(); f.dedup(); f };
                    problems.push(p);
                }
                _ => {}
            }
        }
    }

    // Forge: "load after"/"load before" that go round in a circle.
    if matches!(env.loader, LoaderKind::Forge | LoaderKind::NeoForge) {
        let top: HashMap<&str, (&Jar, &DeclaredMod)> = loaded.iter().map(|(j, m)| (m.id.as_str(), (*j, *m))).collect();
        let mut edges: HashMap<&str, BTreeSet<&str>> = HashMap::new();
        for (_, m) in &loaded {
            for d in &m.deps {
                if d.side.as_deref() == Some("SERVER") || !top.contains_key(d.id.as_str()) || d.id == m.id { continue; }
                match d.ordering.as_deref() {
                    Some("AFTER") => { edges.entry(d.id.as_str()).or_default().insert(m.id.as_str()); }
                    Some("BEFORE") => { edges.entry(m.id.as_str()).or_default().insert(d.id.as_str()); }
                    _ => {}
                }
            }
        }
        for cycle in cycles(&edges) {
            let (j, m) = top[cycle[0]];
            let next = cycle.get(1).copied().unwrap_or(cycle[0]);
            let mut sorted = cycle.clone();
            sorted.sort();
            let mut files: Vec<String> = cycle.iter().skip(1).map(|id| top[id].0.file.clone()).filter(|f| *f != j.file).collect();
            files.dedup();
            let mut chain: Vec<&str> = cycle.clone();
            chain.push(cycle[0]);
            problems.push(Problem {
                severity: Severity::Error, kind: ProblemKind::Cycle, mod_id: m.id.clone(), mod_name: m.name.clone(), file: j.file.clone(),
                other_id: Some(next.to_string()), other_name: Some(top[next].1.name.clone()), other_files: files,
                want: Some(chain.join(" → ")), have: None, suggest: None, key: format!("cycle:{}", sorted.join("|")),
            });
        }
    }

    problems.sort_by_key(|a| a.severity);
    let mut keys: Vec<&str> = problems.iter().filter(|p| p.severity == Severity::Error).map(|p| p.key.as_str()).collect();
    keys.sort();
    keys.dedup();
    let set_key = if keys.is_empty() { String::new() } else { short_hash(&keys) };
    Report { problems, set_key, checked: jars.len() }
}

/// Each cycle in a directed graph once, as its nodes (starting at the smallest).
fn cycles<'a>(edges: &HashMap<&'a str, BTreeSet<&'a str>>) -> Vec<Vec<&'a str>> {
    let mut nodes: Vec<&str> = edges.keys().copied().collect();
    nodes.sort();
    let mut found: Vec<Vec<&str>> = vec![];
    let mut seen_sets: HashSet<Vec<&str>> = HashSet::new();
    let mut done: HashSet<&str> = HashSet::new();
    fn dfs<'a>(n: &'a str, edges: &HashMap<&'a str, BTreeSet<&'a str>>, path: &mut Vec<&'a str>, on: &mut HashSet<&'a str>, done: &mut HashSet<&'a str>,
               found: &mut Vec<Vec<&'a str>>, seen: &mut HashSet<Vec<&'a str>>) {
        path.push(n);
        on.insert(n);
        for &next in edges.get(n).into_iter().flatten() {
            if on.contains(next) {
                let start = path.iter().position(|p| *p == next).unwrap_or(0);
                let mut c: Vec<&str> = path[start..].to_vec();
                let mut set = c.clone();
                set.sort();
                if seen.insert(set) {
                    let min = c.iter().enumerate().min_by_key(|(_, s)| **s).map(|(i, _)| i).unwrap_or(0);
                    c.rotate_left(min);
                    found.push(c);
                }
            } else if !done.contains(next) {
                dfs(next, edges, path, on, done, found, seen);
            }
        }
        path.pop();
        on.remove(n);
        done.insert(n);
    }
    for n in nodes {
        if !done.contains(n) { dfs(n, edges, &mut vec![], &mut HashSet::new(), &mut done, &mut found, &mut seen_sets); }
    }
    found
}

// ------------------------------------------------------------ the instance

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
struct Stamp { size: u64, mtime: i64, sha1: String }

/// `instances/<id>/.perfectlauncher/modcheck.json`.
#[derive(Debug, Default, Serialize, Deserialize)]
struct InstCache {
    #[serde(default)]
    files: HashMap<String, Stamp>,
    /// Error sets the person chose to play with anyway ("Don't ask again").
    #[serde(default)]
    dismissed: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct MetaEntry { meta: ModMeta, used: i64 }

/// `cache/modmeta.json`: what each jar (by SHA-1) declares.
#[derive(Debug, Default, Serialize, Deserialize)]
struct MetaCache { version: u32, entries: HashMap<String, MetaEntry> }

/// Jars remembered in the global cache.
const CACHE_CAP: usize = 4000;
/// "Don't ask again" sets remembered per instance.
const DISMISSED_CAP: usize = 50;

/// One writer at a time for both cache files.
static LOCK: Mutex<()> = Mutex::new(());

fn inst_file(paths: &Paths, inst: &Instance) -> PathBuf { paths.instance_dir(&inst.id).join(".perfectlauncher").join("modcheck.json") }
fn meta_file(paths: &Paths) -> PathBuf { paths.cache().join("modmeta.json") }

fn read_json<T: for<'de> Deserialize<'de> + Default>(p: &Path) -> T {
    std::fs::read(p).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default()
}
fn write_json<T: Serialize>(p: &Path, v: &T) -> std::io::Result<()> {
    crate::paths::ensure_parent(p)?;
    let tmp = p.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(v).map_err(std::io::Error::other)?)?;
    std::fs::rename(&tmp, p)
}

fn stamp(p: &Path) -> Option<(u64, i64)> {
    let m = std::fs::metadata(p).ok()?;
    let t = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as i64;
    Some((m.len(), t))
}

/// The enabled jars in `mods/` ("mods/x.jar").
fn enabled_jars(game: &Path) -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(game.join("mods")) else { return vec![] };
    let mut v: Vec<String> = rd.flatten().filter(|e| e.path().is_file())
        .filter_map(|e| e.file_name().to_str().map(String::from))
        .filter(|n| n.to_ascii_lowercase().ends_with(".jar") && !n.starts_with('.'))
        .map(|n| format!("mods/{n}")).collect();
    v.sort();
    v
}

/// Parse jars in parallel: (rel path, sha1, meta).
fn parse_all(game: &Path, todo: Vec<(String, String)>) -> Vec<(String, String, ModMeta)> {
    if todo.is_empty() { return vec![]; }
    let workers = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 8).min(todo.len());
    let chunks: Vec<Vec<(String, String)>> = {
        let mut c: Vec<Vec<(String, String)>> = vec![vec![]; workers];
        for (i, t) in todo.into_iter().enumerate() { c[i % workers].push(t); }
        c
    };
    std::thread::scope(|s| {
        let handles: Vec<_> = chunks.into_iter().map(|chunk| s.spawn(move || {
            chunk.into_iter().map(|(rel, sha)| { let meta = modmeta::read_file(&game.join(&rel)).unwrap_or_default(); (rel, sha, meta) }).collect::<Vec<_>>()
        })).collect();
        handles.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
    })
}

/// Read and check an instance's enabled mods. Vanilla and Horizon instances have nothing to check.
pub fn check_instance(paths: &Paths, inst: &Instance) -> Report {
    if matches!(inst.loader.kind, LoaderKind::Vanilla | LoaderKind::Horizon) { return Report::default(); }
    let game = inst.game_dir(paths);
    let files = enabled_jars(&game);
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut ic: InstCache = read_json(&inst_file(paths, inst));
    let mut mc: MetaCache = read_json(&meta_file(paths));
    if mc.version != modmeta::PARSER_VERSION { mc = MetaCache { version: modmeta::PARSER_VERSION, entries: HashMap::new() }; }
    let now = chrono::Utc::now().timestamp();

    // SHA-1 per file, from the stamp cache when size and time match.
    let mut shas: Vec<(String, String)> = vec![];
    let mut stamps: HashMap<String, Stamp> = HashMap::new();
    for rel in &files {
        let full = game.join(rel);
        let Some((size, mtime)) = stamp(&full) else { continue };
        let sha = match ic.files.get(rel) {
            Some(s) if s.size == size && s.mtime == mtime => s.sha1.clone(),
            _ => match std::fs::read(&full) { Ok(b) => crate::skins::sha1_hex(&b), Err(_) => continue },
        };
        stamps.insert(rel.clone(), Stamp { size, mtime, sha1: sha.clone() });
        shas.push((rel.clone(), sha));
    }
    let todo: Vec<(String, String)> = shas.iter().filter(|(_, s)| !mc.entries.contains_key(s)).cloned().collect();
    for (_, sha, meta) in parse_all(&game, todo) { mc.entries.insert(sha, MetaEntry { meta, used: now }); }

    let tracked: HashSet<String> = Manifest::load(paths, inst).items.into_iter().map(|i| i.path).collect();
    let jars: Vec<Jar> = shas.iter().filter_map(|(rel, sha)| {
        let e = mc.entries.get_mut(sha)?;
        e.used = now;
        Some(Jar { file: rel.clone(), meta: e.meta.clone(), tracked: tracked.contains(rel) })
    }).collect();

    // Keep the caches small: forget the least recently used jars.
    if mc.entries.len() > CACHE_CAP {
        let mut by_age: Vec<(String, i64)> = mc.entries.iter().map(|(k, v)| (k.clone(), v.used)).collect();
        by_age.sort_by_key(|(_, t)| *t);
        for (k, _) in by_age.into_iter().take(mc.entries.len() - CACHE_CAP) { mc.entries.remove(&k); }
    }
    ic.files = stamps;
    let _ = write_json(&meta_file(paths), &mc);
    let _ = write_json(&inst_file(paths, inst), &ic);
    drop(_g);

    check(&jars, &Env { minecraft: inst.minecraft.clone(), loader: inst.loader.kind, loader_version: inst.loader.version.clone() })
}

/// Check the enabled jars of any game folder, without caches (the `modcheck` example).
pub fn check_dir(game: &Path, env: &Env) -> Report {
    let todo = enabled_jars(game).into_iter().map(|f| (f, String::new())).collect();
    let mut jars: Vec<Jar> = parse_all(game, todo).into_iter().map(|(file, _, meta)| Jar { file, meta, tracked: false }).collect();
    jars.sort_by(|a, b| a.file.cmp(&b.file));
    check(&jars, env)
}

/// Whether "Don't ask again" was chosen for this set of errors.
pub fn is_dismissed(paths: &Paths, inst: &Instance, set_key: &str) -> bool {
    !set_key.is_empty() && read_json::<InstCache>(&inst_file(paths, inst)).dismissed.iter().any(|k| k == set_key)
}

/// "Don't ask again for these problems".
pub fn dismiss(paths: &Paths, inst: &Instance, set_key: &str) -> crate::Result<()> {
    use crate::error::IoCtx;
    if set_key.is_empty() { return Ok(()); }
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let f = inst_file(paths, inst);
    let mut ic: InstCache = read_json(&f);
    if !ic.dismissed.iter().any(|k| k == set_key) { ic.dismissed.push(set_key.to_string()); }
    if ic.dismissed.len() > DISMISSED_CAP { let n = ic.dismissed.len() - DISMISSED_CAP; ic.dismissed.drain(..n); }
    write_json(&f, &ic).at(&f)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::modmeta::{Dep, DeclaredMod};

    fn m(format: Format, id: &str, version: &str, deps: Vec<Dep>) -> DeclaredMod {
        DeclaredMod { format, id: id.into(), name: id.to_uppercase(), version: version.into(), provides: vec![], environment: "*".into(), deps, nested: vec![] }
    }
    fn dep(id: &str, kind: DepKind, range: &[&str]) -> Dep {
        Dep { id: id.into(), kind, range: range.iter().map(|s| s.to_string()).collect(), ordering: None, side: None, unless: None }
    }
    fn jar(file: &str, mods: Vec<DeclaredMod>) -> Jar {
        let format = mods.first().map(|m| m.format).unwrap_or_default();
        Jar { file: file.into(), meta: ModMeta { format, mods }, tracked: true }
    }
    fn fabric(mc: &str) -> Env { Env { minecraft: mc.into(), loader: LoaderKind::Fabric, loader_version: Some("0.16.14".into()) } }
    fn forge() -> Env { Env { minecraft: "1.20.1".into(), loader: LoaderKind::Forge, loader_version: Some("47.3.0".into()) } }
    fn kinds(r: &Report) -> Vec<(Severity, ProblemKind)> { r.problems.iter().map(|p| (p.severity, p.kind)).collect() }
    const F: Format = Format::Fabric;

    #[test]
    fn a_clean_fabric_set_has_no_problems() {
        let api = DeclaredMod { nested: vec![m(F, "fabric-api-base", "0.4", vec![]), m(F, "fabric-rendering-v1", "3.0", vec![])], ..m(F, "fabric-api", "0.92.2+1.20.1", vec![]) };
        let r = check(&[
            jar("mods/fabric-api.jar", vec![api]),
            jar("mods/sodium.jar", vec![m(F, "sodium", "0.5.3", vec![dep("minecraft", DepKind::Required, &["1.20.1"]), dep("fabricloader", DepKind::Required, &[">=0.12"]),
                dep("fabric-rendering-v1", DepKind::Required, &[">=2.0"])])]),
        ], &fabric("1.20.1"));
        assert_eq!(r.problems, vec![]);
        assert_eq!(r.set_key, "");
        assert_eq!(r.checked, 2);
    }

    #[test]
    fn missing_fabric_api_modules_are_one_problem_with_a_suggestion() {
        let r = check(&[jar("mods/a.jar", vec![m(F, "a", "1", vec![dep("fabric-api-base", DepKind::Required, &["*"]), dep("fabric-rendering-v1", DepKind::Required, &[]),
            dep("cloth-config", DepKind::Required, &[">=11"]), dep("weird", DepKind::Required, &[])])])], &fabric("1.20.1"));
        assert_eq!(kinds(&r), vec![(Severity::Error, ProblemKind::Missing); 3]);
        let api = &r.problems[0];
        assert_eq!((api.other_id.as_deref(), api.other_name.as_deref()), (Some("fabric-api"), Some("Fabric API")));
        assert_eq!(api.suggest.as_ref().unwrap().project_id, "P7dR8mSH");
        assert_eq!(r.problems[1].suggest.as_ref().unwrap().title, "Cloth Config API");
        assert_eq!(r.problems[1].want.as_deref(), Some(">=11"));
        assert!(r.problems[2].suggest.is_none());
        assert_ne!(r.set_key, "");
    }

    #[test]
    fn too_old_dependency_wrong_minecraft_and_loader() {
        let r = check(&[
            jar("mods/lib.jar", vec![m(F, "lib", "1.2.0", vec![])]),
            jar("mods/a.jar", vec![m(F, "a", "1", vec![dep("lib", DepKind::Required, &[">=1.5"]), dep("minecraft", DepKind::Required, &["~1.21"]),
                dep("fabricloader", DepKind::Required, &[">=0.17"])])]),
        ], &fabric("1.20.1"));
        let ks: Vec<ProblemKind> = r.problems.iter().map(|p| p.kind).collect();
        assert_eq!(ks, vec![ProblemKind::Version, ProblemKind::Minecraft, ProblemKind::Loader]);
        assert_eq!(r.problems[0].have.as_deref(), Some("1.2.0"));
        assert_eq!(r.problems[0].other_files, vec!["mods/lib.jar"]);
    }

    #[test]
    fn snapshots_and_unreadable_versions_are_never_problems() {
        let r = check(&[jar("mods/a.jar", vec![m(F, "a", "1", vec![dep("minecraft", DepKind::Required, &[">=1.21"]), dep("b", DepKind::Required, &[">=2.0"])])]),
                        jar("mods/b.jar", vec![m(F, "b", "mc1.21-weird", vec![])])], &fabric("25w02a"));
        assert_eq!(r.problems, vec![]);
    }

    #[test]
    fn duplicates_suggest_the_untracked_or_older_copy_and_nested_copies_are_fine() {
        let mut untracked = jar("mods/sodium-old.jar", vec![m(F, "sodium", "0.6.0", vec![])]);
        untracked.tracked = false;
        let r = check(&[jar("mods/sodium.jar", vec![m(F, "sodium", "0.5.0", vec![])]), untracked], &fabric("1.21.1"));
        assert_eq!(kinds(&r), vec![(Severity::Error, ProblemKind::Duplicate)]);
        assert_eq!(r.problems[0].file, "mods/sodium-old.jar");
        let r = check(&[jar("mods/x-2.jar", vec![m(F, "x", "2.0", vec![])]), jar("mods/x-1.jar", vec![m(F, "x", "1.0", vec![])])], &fabric("1.21.1"));
        assert_eq!(r.problems[0].file, "mods/x-1.jar");
        assert_eq!(r.problems[0].other_files, vec!["mods/x-2.jar"]);
        // The same library nested in two mods is fine.
        let lib = m(F, "lib", "1", vec![]);
        let a = DeclaredMod { nested: vec![lib.clone()], ..m(F, "a", "1", vec![]) };
        let b = DeclaredMod { nested: vec![lib], ..m(F, "b", "1", vec![]) };
        assert_eq!(check(&[jar("mods/a.jar", vec![a]), jar("mods/b.jar", vec![b])], &fabric("1.21.1")).problems, vec![]);
    }

    #[test]
    fn breaks_conflicts_recommends() {
        let r = check(&[
            jar("mods/a.jar", vec![m(F, "a", "1", vec![dep("optifabric", DepKind::Breaks, &["<1.13"]), dep("b", DepKind::Conflicts, &["*"]), dep("modmenu", DepKind::Recommends, &[])])]),
            jar("mods/optifabric.jar", vec![m(F, "optifabric", "1.11.0", vec![])]),
            jar("mods/b.jar", vec![m(F, "b", "1", vec![])]),
        ], &fabric("1.20.1"));
        assert_eq!(kinds(&r), vec![(Severity::Error, ProblemKind::Breaks), (Severity::Warning, ProblemKind::Conflicts), (Severity::Warning, ProblemKind::Recommends)]);
        // Out of the broken range: fine.
        let r = check(&[jar("mods/a.jar", vec![m(F, "a", "1", vec![dep("optifabric", DepKind::Breaks, &["<1.13"])])]),
                        jar("mods/optifabric.jar", vec![m(F, "optifabric", "1.14.0", vec![])])], &fabric("1.20.1"));
        assert_eq!(r.problems, vec![]);
    }

    #[test]
    fn quilt_loads_fabric_jars_and_respects_unless() {
        let env = Env { minecraft: "1.20.1".into(), loader: LoaderKind::Quilt, loader_version: Some("0.26.4".into()) };
        let mut q = m(Format::Quilt, "q", "1", vec![dep("qsl", DepKind::Required, &[])]);
        q.deps[0].unless = Some("fabric-api".into());
        let r = check(&[
            jar("mods/q.jar", vec![q]),
            jar("mods/f.jar", vec![m(F, "fabric-api", "0.92", vec![dep("fabricloader", DepKind::Required, &[">=0.99"])])]),
        ], &env);
        assert_eq!(r.problems, vec![]);
    }

    #[test]
    fn wrong_loader_jars_warn_unless_connector_is_there() {
        let r = check(&[jar("mods/f.jar", vec![m(F, "f", "1", vec![])]), jar("mods/lib.jar", vec![])], &forge());
        assert_eq!(kinds(&r), vec![(Severity::Warning, ProblemKind::WrongLoader)]);
        let neo = Env { minecraft: "1.21.1".into(), loader: LoaderKind::NeoForge, loader_version: Some("21.1.77".into()) };
        let r = check(&[jar("mods/f.jar", vec![m(F, "f", "1", vec![dep("missing", DepKind::Required, &[])])]),
                        jar("mods/connector.jar", vec![m(Format::NeoForge, "connector", "2.0", vec![])])], &neo);
        assert_eq!(r.problems, vec![]);
    }

    #[test]
    fn server_only_mods_are_skipped() {
        let mut s = m(F, "srv", "1", vec![dep("absent", DepKind::Required, &[])]);
        s.environment = "server".into();
        assert_eq!(check(&[jar("mods/s.jar", vec![s])], &fabric("1.20.1")).problems, vec![]);
    }

    #[test]
    fn forge_ranges_optional_incompatible_and_cycles() {
        const FG: Format = Format::Forge;
        let mut a = m(FG, "a", "1.0", vec![dep("forge", DepKind::Required, &["[47,)"]), dep("jei", DepKind::Optional, &["[15,)"]), dep("b", DepKind::Required, &[]),
            dep("serveronly", DepKind::Required, &[])]);
        a.deps[2].ordering = Some("AFTER".into());
        a.deps[3].side = Some("SERVER".into());
        let mut b = m(FG, "b", "1.0", vec![dep("a", DepKind::Optional, &[]), dep("c", DepKind::Incompatible, &["[1,2)"])]);
        b.deps[0].ordering = Some("AFTER".into());
        let r = check(&[jar("mods/a.jar", vec![a]), jar("mods/b.jar", vec![b]), jar("mods/jei.jar", vec![m(FG, "jei", "14.0", vec![])]),
                        jar("mods/c.jar", vec![m(FG, "c", "1.5", vec![])])], &forge());
        let ks: Vec<ProblemKind> = r.problems.iter().map(|p| p.kind).collect();
        assert_eq!(ks, vec![ProblemKind::OptionalVersion, ProblemKind::Breaks, ProblemKind::Cycle]);
        assert_eq!(r.problems[2].want.as_deref(), Some("a → b → a"));
        // Forge older than the range.
        let r = check(&[jar("mods/a.jar", vec![m(FG, "a", "1.0", vec![dep("forge", DepKind::Required, &["[47.4,)"])])])], &forge());
        assert_eq!(r.problems[0].kind, ProblemKind::Loader);
        assert_eq!(r.problems[0].want.as_deref(), Some(">=47.4"));
    }

    #[test]
    fn set_key_ignores_order_and_warnings() {
        let a = jar("mods/a.jar", vec![m(F, "a", "1", vec![dep("x", DepKind::Required, &[]), dep("modmenu", DepKind::Recommends, &[])])]);
        let b = jar("mods/b.jar", vec![m(F, "b", "1", vec![dep("y", DepKind::Required, &[])])]);
        let r1 = check(&[a.clone(), b.clone()], &fabric("1.20.1"));
        let r2 = check(&[b, a.clone()], &fabric("1.20.1"));
        assert_eq!(r1.set_key, r2.set_key);
        let a_only = jar("mods/a.jar", vec![m(F, "a", "1", vec![dep("x", DepKind::Required, &[])])]);
        let b2 = jar("mods/b.jar", vec![m(F, "b", "1", vec![dep("y", DepKind::Required, &[])])]);
        assert_eq!(check(&[a_only, b2], &fabric("1.20.1")).set_key, r1.set_key);
    }

    // ---- check_instance ----

    fn instance(dir: &Path) -> (Paths, Instance) {
        let paths = Paths::new(dir);
        let inst = Instance::new(&paths, "Test", "1.20.1", crate::instance::Loader { kind: LoaderKind::Fabric, version: Some("0.16.14".into()) });
        inst.save(&paths).unwrap();
        std::fs::create_dir_all(inst.game_dir(&paths).join("mods")).unwrap();
        (paths, inst)
    }
    fn fabric_jar(id: &str, deps: &str) -> Vec<u8> {
        crate::content::modmeta::tests::jar(&[("fabric.mod.json", &format!(r#"{{"id":"{id}","version":"1.0.0","depends":{{{deps}}}}}"#))], &[])
    }

    #[test]
    fn instance_check_reads_enabled_jars_and_caches() {
        let dir = tempfile::tempdir().unwrap();
        let (paths, inst) = instance(dir.path());
        let mods = inst.game_dir(&paths).join("mods");
        std::fs::write(mods.join("a.jar"), fabric_jar("a", r#""b": ">=1.0""#)).unwrap();
        // Disabled: neither checked nor counted as providing anything.
        std::fs::write(mods.join("b.jar.disabled"), fabric_jar("b", "")).unwrap();
        let r = check_instance(&paths, &inst);
        assert_eq!(r.checked, 1);
        assert_eq!(r.problems.len(), 1);
        assert_eq!(r.problems[0].kind, ProblemKind::Missing);
        assert!(paths.cache().join("modmeta.json").is_file());

        // Same size and time: the cached reading is used, the file isn't read again.
        let a = mods.join("a.jar");
        let t = std::fs::metadata(&a).unwrap().modified().unwrap();
        let len = std::fs::metadata(&a).unwrap().len() as usize;
        std::fs::write(&a, vec![b'x'; len]).unwrap();
        std::fs::File::options().write(true).open(&a).unwrap().set_modified(t).unwrap();
        let again = check_instance(&paths, &inst);
        assert_eq!(again.problems, r.problems);

        // Enabling b fixes it.
        std::fs::rename(mods.join("b.jar.disabled"), mods.join("b.jar")).unwrap();
        std::fs::write(&a, fabric_jar("a", r#""b": ">=1.0""#)).unwrap();
        assert_eq!(check_instance(&paths, &inst).problems, vec![]);
    }

    #[test]
    fn dismissed_sets_are_remembered() {
        let dir = tempfile::tempdir().unwrap();
        let (paths, inst) = instance(dir.path());
        std::fs::write(inst.game_dir(&paths).join("mods/a.jar"), fabric_jar("a", r#""zzz": "*""#)).unwrap();
        let r = check_instance(&paths, &inst);
        assert!(!is_dismissed(&paths, &inst, &r.set_key));
        dismiss(&paths, &inst, &r.set_key).unwrap();
        assert!(is_dismissed(&paths, &inst, &r.set_key));
        // Checking again keeps the choice.
        let r2 = check_instance(&paths, &inst);
        assert!(is_dismissed(&paths, &inst, &r2.set_key));
        assert!(!is_dismissed(&paths, &inst, ""));
    }

    #[test]
    fn vanilla_has_nothing_to_check() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::new(dir.path());
        let inst = Instance::new(&paths, "V", "1.21.4", crate::instance::Loader { kind: LoaderKind::Vanilla, version: None });
        assert_eq!(check_instance(&paths, &inst), Report::default());
    }
}
