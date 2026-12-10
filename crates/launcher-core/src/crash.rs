//! Crash analysis: read the crash report, JVM fatal error log (`hs_err_pid*.log`)
//! or game log a session left behind, and name the mods most likely to blame.
//!
//! Everything here is plain file reading and text matching, so it can run
//! headless and be tested on fixtures. Evidence is scored per mod (explicit
//! statements like "Suspected Mods" or "from mod x failed" count most, stack
//! frames less the further down they are) and turned into a confidence.

use crate::content::Manifest;
use crate::instance::Instance;
use crate::paths::Paths;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Read, Seek};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::SystemTime;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum Confidence { Low, Medium, High }

/// What kind of failure: a Minecraft crash report ("game"), a JVM native
/// crash ("native"), the game failing to start ("launch"), or no idea.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum CrashKind { Game, Native, Launch, Unknown }

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Suspect {
    /// Content path relative to the game dir ("mods/x.jar"); empty when the
    /// mod was named but isn't an enabled jar in this instance.
    pub path: String,
    pub title: String,
    pub reason: String,
    pub confidence: Confidence,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CrashInfo {
    /// The file the analysis came from, relative to the game dir.
    pub file: Option<String>,
    pub kind: CrashKind,
    /// The exception line, e.g. "java.lang.NoSuchMethodError: ...".
    pub summary: String,
    pub suspects: Vec<Suspect>,
    /// Advice and extra facts, one sentence each.
    pub details: Vec<String>,
}

// ---------------------------------------------------------------- mod index

/// What we know about one enabled mod jar.
#[derive(Debug, Clone, Default)]
pub struct ModEntry {
    /// "mods/x.jar".
    pub path: String,
    /// Its own mod ids first, then ids of jars nested inside it.
    pub ids: Vec<String>,
    pub name: String,
    /// Java packages ("a.b.c") with classes directly in the jar.
    pub packages: HashSet<String>,
    /// Packages of jars nested inside it (jar-in-jar).
    pub nested_packages: HashSet<String>,
    /// Mixin config file names ("x.mixins.json").
    pub mixin_configs: HashSet<String>,
    /// Lowercased native library file names ("libfoo.dylib").
    pub natives: HashSet<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ModIndex { pub mods: Vec<ModEntry> }

/// Biggest nested jar we read into memory while indexing.
const MAX_NESTED: u64 = 32 << 20;

impl ModIndex {
    /// Index every enabled jar in `<game_dir>/mods`.
    pub fn scan(game_dir: &Path) -> Self {
        let mut mods = vec![];
        let Ok(rd) = std::fs::read_dir(game_dir.join("mods")) else { return Self::default() };
        let mut files: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
        files.sort();
        for f in files {
            let name = f.file_name().unwrap_or_default().to_string_lossy().to_string();
            if !name.ends_with(".jar") || name.starts_with('.') { continue; }
            let Ok(file) = std::fs::File::open(&f) else { continue };
            let mut e = ModEntry { path: format!("mods/{name}"), ..Default::default() };
            index_jar(file, &mut e, true);
            if e.name.is_empty() { e.name = name.trim_end_matches(".jar").to_string(); }
            mods.push(e);
        }
        ModIndex { mods }
    }

    fn by_id(&self, id: &str) -> Option<usize> {
        let id = id.to_lowercase();
        // Own ids win over ids of nested jars.
        self.mods.iter().position(|m| m.ids.first().is_some_and(|i| *i == id))
            .or_else(|| self.mods.iter().position(|m| m.ids.contains(&id)))
    }
    fn by_class(&self, class: &str) -> Option<usize> {
        let pkg = class.rsplit_once('.')?.0;
        if ignored_package(pkg) { return None; }
        self.mods.iter().position(|m| m.packages.contains(pkg))
            .or_else(|| self.mods.iter().position(|m| m.nested_packages.contains(pkg)))
    }
    fn by_mixin_config(&self, cfg: &str) -> Option<usize> {
        self.mods.iter().position(|m| m.mixin_configs.contains(cfg))
    }
    fn by_native(&self, lib: &str) -> Option<usize> {
        let lib = lib.to_lowercase();
        self.mods.iter().position(|m| m.natives.contains(&lib))
    }
    fn by_file(&self, file: &str) -> Option<usize> {
        self.mods.iter().position(|m| m.path.rsplit('/').next() == Some(file))
    }
    fn by_name(&self, name: &str) -> Option<usize> {
        let n = name.trim().to_lowercase();
        self.mods.iter().position(|m| m.name.to_lowercase() == n)
    }
}

fn index_jar<R: Read + Seek>(reader: R, e: &mut ModEntry, top: bool) {
    let Ok(mut zip) = zip::ZipArchive::new(reader) else { return };
    let mut nested = vec![];
    for i in 0..zip.len() {
        let Ok(f) = zip.by_index_raw(i) else { continue };
        let name = f.name().map(|n| n.to_string()).unwrap_or_default();
        let size = f.size();
        drop(f);
        if let Some(cls) = name.strip_suffix(".class") {
            // Multi-release jars keep variants under META-INF/versions/<n>/.
            let cls = match cls.strip_prefix("META-INF/versions/") { Some(r) => r.split_once('/').map(|x| x.1).unwrap_or(r), None => cls };
            if let Some((pkg, _)) = cls.rsplit_once('/') {
                let pkg = pkg.replace('/', ".");
                if top { e.packages.insert(pkg); } else { e.nested_packages.insert(pkg); }
            }
            continue;
        }
        let file = name.rsplit('/').next().unwrap_or(&name).to_lowercase();
        if file.ends_with(".json") && file.contains("mixin") && !name.starts_with("assets/") && !name.starts_with("data/") {
            e.mixin_configs.insert(name.rsplit('/').next().unwrap_or(&name).to_string());
        } else if [".dll", ".so", ".dylib", ".jnilib"].iter().any(|x| file.ends_with(x)) {
            e.natives.insert(file);
        } else if top && name.ends_with(".jar") && (name.starts_with("META-INF/jars/") || name.starts_with("META-INF/jarjar/")) && size <= MAX_NESTED {
            nested.push(name);
        }
    }
    let mut text = |n: &str| -> Option<String> {
        let mut s = String::new();
        zip.by_name(n).ok()?.read_to_string(&mut s).ok()?;
        Some(s)
    };
    let mut ids = vec![];
    let mut name = String::new();
    if let Some(j) = text("fabric.mod.json").and_then(|s| parse_json_lenient(&s)) {
        ids.extend(j["id"].as_str().map(String::from));
        if let Some(p) = j["provides"].as_array() { ids.extend(p.iter().filter_map(|v| v.as_str().map(String::from))); }
        name = j["name"].as_str().unwrap_or_default().to_string();
        if let Some(m) = j["mixins"].as_array() {
            e.mixin_configs.extend(m.iter().filter_map(|v| v.as_str().or_else(|| v["config"].as_str()).map(String::from)));
        }
    }
    if let Some(j) = text("quilt.mod.json").and_then(|s| parse_json_lenient(&s)) {
        ids.extend(j["quilt_loader"]["id"].as_str().map(String::from));
        if name.is_empty() { name = j["quilt_loader"]["metadata"]["name"].as_str().unwrap_or_default().to_string(); }
    }
    for f in ["META-INF/neoforge.mods.toml", "META-INF/mods.toml"] {
        let Some(t) = text(f) else { continue };
        for c in TOML_MODID.captures_iter(&t) { ids.push(c[1].to_string()); }
        if name.is_empty() && let Some(c) = TOML_NAME.captures(&t) { name = c[1].to_string(); }
    }
    let ids: Vec<String> = ids.into_iter().map(|i| i.to_lowercase()).filter(|i| !i.is_empty()).collect();
    if top {
        e.name = name;
        for i in ids { if !e.ids.contains(&i) { e.ids.push(i); } }
        for n in nested {
            let mut buf = vec![];
            if zip.by_name(&n).ok().and_then(|mut f| f.read_to_end(&mut buf).ok()).is_some() {
                index_jar(Cursor::new(buf), e, false);
            }
        }
    } else {
        for i in ids { if !e.ids.contains(&i) { e.ids.push(i); } }
    }
}

/// fabric.mod.json sometimes has raw newlines/tabs inside strings, which
/// Fabric tolerates; replace them so serde can read it.
fn parse_json_lenient(s: &str) -> Option<serde_json::Value> {
    serde_json::from_str(s).ok().or_else(|| serde_json::from_str(&s.replace(['\n', '\r', '\t'], " ")).ok())
}

static TOML_MODID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?m)^\s*modId\s*=\s*["']([^"']+)["']"#).unwrap());
static TOML_NAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(?m)^\s*displayName\s*=\s*["']([^"']+)["']"#).unwrap());

/// Packages of the game, loaders, the JDK and common libraries that mods bundle.
/// A frame in one of these says nothing about which mod is at fault.
fn ignored_package(pkg: &str) -> bool {
    const IGNORED: &[&str] = &[
        "java.", "javax.", "jdk.", "sun.", "com.sun.", "net.minecraft.", "com.mojang.", "net.fabricmc.loader.", "net.fabricmc.api",
        "net.fabricmc.fabric.api.event", "net.fabricmc.fabric.impl.base.event", "org.quiltmc.loader.", "org.spongepowered.",
        "cpw.mods.", "net.minecraftforge.fml.", "net.minecraftforge.eventbus.", "net.neoforged.fml.", "net.neoforged.neoforgespi.",
        "net.neoforged.bus.", "org.lwjgl.", "com.google.", "org.apache.", "io.netty.", "it.unimi.", "org.slf4j.", "org.objectweb.",
        "com.llamalad7.", "com.bawnorton.mixinsquared", "kotlin.", "kotlinx.", "org.joml.", "com.electronwill.", "oshi.", "com.ibm.icu.",
        "org.jetbrains.", "com.modrinth.", "com.github.benmanes.", "com.fasterxml.", "org.yaml.", "org.openjdk.", "net.jodah.",
        "org.antlr.", "org.checkerframework.", "javassist.", "org.intellij.", "io.github.llamalad7.",
    ];
    let p = format!("{pkg}.");
    IGNORED.iter().any(|i| p.starts_with(i))
}

/// Mod ids that are the game or a loader, never a culprit to disable.
fn ignored_id(id: &str) -> bool {
    matches!(id, "minecraft" | "java" | "fabricloader" | "fabric-loader" | "quilt_loader" | "forge" | "neoforge" | "fml" | "mcp"
        | "mixinextras" | "mixinsquared" | "javafml" | "lowcodefml")
}

// ------------------------------------------------------------------ evidence

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Target { Mod(usize), Id(String) }

#[derive(Default)]
struct Tally {
    order: Vec<Target>,
    /// Per target: reason -> score. A reason counts once however often it's seen.
    scores: HashMap<Target, Vec<(String, u32)>>,
}

impl Tally {
    fn add(&mut self, t: Target, score: u32, reason: impl Into<String>) {
        let reason = reason.into();
        let v = self.scores.entry(t.clone()).or_insert_with(|| { self.order.push(t.clone()); vec![] });
        match v.iter_mut().find(|(r, _)| *r == reason) {
            Some((_, s)) => *s = (*s).max(score),
            None => v.push((reason, score)),
        }
    }
    /// Add evidence about a mod named by id: the jar when we have it.
    fn add_id(&mut self, index: &ModIndex, id: &str, score: u32, reason: impl Into<String>) {
        let id = id.trim().to_lowercase();
        if id.is_empty() || ignored_id(&id) { return; }
        let t = index.by_id(&id).map(Target::Mod).unwrap_or(Target::Id(id));
        self.add(t, score, reason);
    }
}

static EXCEPTION: LazyLock<Regex> = LazyLock::new(|| Regex::new(
    r"^(?:Caused by: |Exception in thread .*? )?((?:[a-zA-Z_$][\w$]*\.)+[\w$]*(?:Exception|Error|Throwable|Failure)[\w$]*)(?::\s*(.*))?$").unwrap());
static FRAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*at\s+(\S+?)\((.*?)\)(.*)$").unwrap());
static HS_FRAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(
    r"^[jJ]\s+(?:(?:[\d%]+|c[12]|jvmci)\s+)*([A-Za-z_$][\w$]*(?:\.[A-Za-z_$][\w$<>+]*)+)\(").unwrap());
/// Mixin-generated member names: handler$abc000$modid$method, wrapOperation$abc000$modid$method, ...
static MIXIN_MEMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\$[a-z]{3}\d{3}\$([a-z][a-z0-9_\-]{1,63})\$").unwrap());
static FROM_MOD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\bfrom mod ([A-Za-z0-9_\-.]+)").unwrap());
static MIXIN_CONFIG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"([A-Za-z0-9_\-.]*mixin[A-Za-z0-9_\-.]*\.json)").unwrap());
static FABRIC_DEP: LazyLock<Regex> = LazyLock::new(|| Regex::new(
    r"Mod '([^']+)' \(([^)]+)\) (\S+) (requires|is incompatible with|conflicts with|breaks) (.+?)(?:!|$)").unwrap());
static FORGE_DEP: LazyLock<Regex> = LazyLock::new(|| Regex::new(
    r"Mod ID: '([^']+)', Requested by: '([^']+)', Expected range: '([^']*)', Actual version: '([^']*)'").unwrap());
static NEO_DEP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*Mod (.+?) requires (\S+) (\S+)(?: or above)?\s*$").unwrap());
static NAME_ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"([^\t,]+?) \(([a-z][a-z0-9_\-]{1,63})\)").unwrap());
static JAR_IN_FRAME: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[([^\[\]/%]+?\.jar)").unwrap());
static CLASS_VERSION: LazyLock<Regex> = LazyLock::new(|| Regex::new(
    r"(\S+) has been compiled by a more recent version of the Java Runtime \(class file version (\d+)(?:\.\d+)?\), this version of the Java Runtime only recognizes class file versions up to (\d+)").unwrap());
static MAJOR_VERSION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"Unsupported class file major version (\d+)").unwrap());
static CALLBACK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"Callback method ([a-z][a-z0-9_]{1,63})\$").unwrap());
static QUOTED_MOD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"'([^']+)' \(([^)]+)\)").unwrap());
static BARE_MOD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?:mod|of) ([\w\-]+)").unwrap());
static MOD_LIST_LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\t\t([a-z][a-z0-9_\-]{1,63}): (.+?) \S+$").unwrap());

/// One exception and its frames.
#[derive(Debug, Default)]
struct Block { header: String, frames: Vec<String> }

/// Parse exception header + "at" lines into blocks (a trace and its "Caused by"s).
fn parse_blocks(lines: &[&str]) -> Vec<Block> {
    let mut out: Vec<Block> = vec![];
    for l in lines {
        let t = l.trim_end();
        if FRAME.is_match(t) {
            if let Some(b) = out.last_mut() { b.frames.push(t.trim().to_string()); }
        } else if EXCEPTION.is_match(t.trim_start()) && (t.starts_with("Caused by") || !t.starts_with([' ', '\t'])) {
            out.push(Block { header: t.trim().to_string(), frames: vec![] });
        }
    }
    out
}

/// The class and method a frame line runs in, and a Forge "modid@version" module if present.
fn frame_parts(frame: &str) -> Option<(String, String, Option<String>, Option<String>)> {
    let c = FRAME.captures(frame)?;
    let q = &c[1];
    let (module, qualified) = match q.rsplit_once('/') { Some((m, r)) => (m, r), None => ("", q) };
    let (class, method) = qualified.rsplit_once('.')?;
    let forge_mod = module.split('/').find_map(|seg| seg.split_once('@').map(|(id, _)| id.to_string()))
        .filter(|id| !id.contains('.') && !ignored_id(id));
    let jar = JAR_IN_FRAME.captures(&c[3]).map(|j| j[1].to_string());
    Some((class.to_string(), method.to_string(), forge_mod, jar))
}

/// Who owns a frame: a mixin handler's mod, a Forge module, or the jar with that package.
fn frame_owner(index: &ModIndex, class: &str, method: &str, forge_mod: Option<&str>, jar: Option<&str>) -> Option<Target> {
    if let Some(c) = MIXIN_MEMBER.captures(method) {
        let id = c[1].to_string();
        if !ignored_id(&id) { return Some(index.by_id(&id).map(Target::Mod).unwrap_or(Target::Id(id))); }
    }
    if let Some(id) = forge_mod && let Some(i) = index.by_id(id) { return Some(Target::Mod(i)); }
    if let Some(i) = jar.and_then(|j| index.by_file(j)) { return Some(Target::Mod(i)); }
    if let Some(i) = index.by_class(class) { return Some(Target::Mod(i)); }
    forge_mod.map(|id| Target::Id(id.to_string()))
}

fn is_jdk(class: &str) -> bool { ["java.", "javax.", "jdk.", "sun.", "com.sun."].iter().any(|p| class.starts_with(p)) }

/// Score the owners of a trace: first mod in the stack most, decaying after.
fn score_trace(index: &ModIndex, tally: &mut Tally, blocks: &[Block]) {
    let mut seen: Vec<Target> = vec![];
    let mut first_real = true;
    for (bi, b) in blocks.iter().enumerate() {
        // The exception class itself may be the mod's own.
        if let Some(c) = EXCEPTION.captures(&b.header)
            && let Some(i) = index.by_class(&c[1]) { tally.add(Target::Mod(i), 30, "The error is one of its own exception types"); }
        for f in &b.frames {
            let Some((class, method, forge, jar)) = frame_parts(f) else { continue };
            let owner = frame_owner(index, &class, &method, forge.as_deref(), jar.as_deref());
            let thrower = bi == 0 && first_real && !is_jdk(&class);
            if !is_jdk(&class) { first_real = false; }
            let Some(o) = owner else { continue };
            if seen.contains(&o) { continue; }
            let (score, reason) = match seen.len() {
                0 if thrower => (80, "The error was thrown from its code"),
                0 => (55, "Its code is at the top of the crash's stack trace"),
                1 => (30, "Its code is in the crash's stack trace"),
                2 => (20, "Its code is in the crash's stack trace"),
                _ => (10, "Its code is in the crash's stack trace"),
            };
            tally.add(o.clone(), score, reason);
            seen.push(o);
        }
    }
    // The innermost cause's first mod frame.
    if blocks.len() > 1
        && let Some(b) = blocks.last() {
            for f in &b.frames {
                let Some((class, method, forge, jar)) = frame_parts(f) else { continue };
                if let Some(o) = frame_owner(index, &class, &method, forge.as_deref(), jar.as_deref()) {
                    tally.add(o, 25, "The root cause is in its code");
                    break;
                }
            }
        }
}

/// Explicit statements anywhere in the text: suspected mods, mixin failures,
/// missing dependencies. Returns advice for the details list.
fn scan_statements(index: &ModIndex, tally: &mut Tally, text: &str, names: &mut HashMap<String, String>, details: &mut Vec<String>) {
    let lines: Vec<&str> = text.lines().collect();
    let mut launch_problem = false;
    for (n, l) in lines.iter().enumerate() {
        // Forge/NeoForge: "Suspected Mod(s): Name (id), Version: x" with more on following indented lines.
        if let Some(pos) = l.find("Suspected Mod") {
            let rest = &l[pos..];
            if rest.contains("NONE") { continue; }
            let mut chunk = vec![rest.split_once(':').map(|x| x.1).unwrap_or("").to_string()];
            for m in lines.iter().skip(n + 1).take(12) {
                if !m.starts_with('\t') && !m.starts_with(' ') { break; }
                if m.trim_start().starts_with("at ") || m.contains("Issue tracker") { continue; }
                chunk.push(m.to_string());
            }
            for c in chunk.iter().flat_map(|c| NAME_ID.captures_iter(c).collect::<Vec<_>>()) {
                names.entry(c[2].to_string()).or_insert_with(|| c[1].trim().to_string());
                tally.add_id(index, &c[2], 100, "The crash report names it as the suspected mod");
            }
        }
        // Forge "-- MOD x --" sections and "Mod File: .../x.jar".
        if let Some(f) = l.trim().strip_prefix("Mod File: ")
            && let Some(i) = index.by_file(f.trim().rsplit(['/', '\\']).next().unwrap_or("")) {
                tally.add(Target::Mod(i), 80, "The crash report names its file");
            }
        let critical = l.contains("Critical injection failure") || l.contains("failed injection check") || l.contains("InjectionError")
            || l.contains("InvalidMixinException") || l.contains("MixinApplyError") || l.contains("Mixin prepare") || l.contains("Mixin apply")
            || l.contains("MixinTransformerError") || (l.contains("Mixin [") && l.contains("failed"));
        if critical {
            for c in FROM_MOD.captures_iter(l) {
                tally.add_id(index, c[1].trim_end_matches(['.', ',', ':']), 100, "One of its mixins failed to apply");
            }
            for c in MIXIN_CONFIG.captures_iter(l) {
                if let Some(i) = index.by_mixin_config(&c[1]) { tally.add(Target::Mod(i), 90, format!("Its mixin config {} failed", &c[1])); }
            }
            if let Some(c) = CALLBACK.captures(l)
                && let Some(i) = index.by_id(&c[1]) { tally.add(Target::Mod(i), 60, "One of its mixins failed to apply"); }
        }
        // Fabric: "Mod 'Name' (id) 1.0 requires version x of 'Other' (other), which is missing!"
        if let Some(c) = FABRIC_DEP.captures(l) {
            launch_problem = true;
            let (name, id, what, rest) = (&c[1], &c[2], &c[4], &c[5]);
            names.entry(id.to_string()).or_insert_with(|| name.to_string());
            let dep = QUOTED_MOD.captures(rest)
                .map(|d| d[1].to_string()).or_else(|| BARE_MOD.captures(rest).map(|d| d[1].to_string()))
                .unwrap_or_else(|| rest.to_string());
            let reason = if what == "requires" && rest.contains("missing") { format!("Needs {dep}, which isn't installed") }
                else if what == "requires" && (rest.contains("'Minecraft'") || rest.contains("(minecraft)")) { "It's made for a different Minecraft version".to_string() }
                else if what == "requires" { format!("Needs a different version of {dep}") }
                else { format!("It doesn't work together with {dep}") };
            tally.add_id(index, id, 100, reason);
        }
        // Forge: "Mod ID: 'dep', Requested by: 'mod', Expected range: '[1,)', Actual version: '[MISSING]'"
        if let Some(c) = FORGE_DEP.captures(l) {
            launch_problem = true;
            let reason = if c[4].contains("MISSING") { format!("Needs {}, which isn't installed", &c[1]) } else { format!("Needs {} {}, but {} is installed", &c[1], &c[3], &c[4]) };
            tally.add_id(index, &c[2], 100, reason);
        }
        // NeoForge: "Mod Create requires flywheel 1.0.0 or above" + "Currently, flywheel is not installed"
        if let Some(c) = NEO_DEP.captures(l)
            && (l.contains(" or above") || lines.get(n + 1).is_some_and(|m| m.contains("Currently,"))) {
                launch_problem = true;
                let missing = lines.get(n + 1).is_some_and(|m| m.contains("not installed"));
                let reason = if missing { format!("Needs {}, which isn't installed", &c[2]) } else { format!("Needs {} {} or newer", &c[2], &c[3]) };
                match index.by_name(&c[1]) { Some(i) => tally.add(Target::Mod(i), 100, reason), None => tally.add_id(index, &c[1], 100, reason) }
            }
        if l.contains("Missing or unsupported mandatory dependencies") || l.contains("Incompatible mods found") || l.contains("Incompatible mod set")
            || l.contains("Mod resolution encountered an incompatible mod set") {
            launch_problem = true;
        }
        if let Some(c) = CLASS_VERSION.captures(l) {
            let class = c[1].replace('/', ".");
            let (need, have) = (c[2].parse::<u32>().unwrap_or(0).saturating_sub(44), c[3].parse::<u32>().unwrap_or(0).saturating_sub(44));
            if let Some(i) = index.by_class(&class) { tally.add(Target::Mod(i), 90, format!("It needs Java {need}, but the game runs on Java {have}")); }
            push_once(details, format!("Something needs Java {need}, but the game ran on Java {have}. Choose a newer Java (or clear the Java override) in settings."));
        }
    }
    if launch_problem {
        push_once(details, "The mod loader refused to start because of missing or incompatible mods. Install the missing ones or update or remove the ones listed.".into());
    }
    advice(text, details);
}

fn push_once(v: &mut Vec<String>, s: String) { if !v.contains(&s) { v.push(s); } }

/// Common causes that aren't a mod.
fn advice(text: &str, details: &mut Vec<String>) {
    if text.contains("java.lang.OutOfMemoryError") || text.contains("Out of memory") && text.contains("Java heap") {
        push_once(details, "The game ran out of memory. Give the instance more memory in its settings.".into());
    }
    if let Some(c) = MAJOR_VERSION.captures(text) {
        let v = c[1].parse::<u32>().unwrap_or(0).saturating_sub(44);
        push_once(details, format!("Something was built for Java {v}, which is newer than the Java the game ran on. Choose a newer Java (or clear the Java override) in settings."));
    }
    if ["GLFW error 65542", "GLFW error 65543", "Pixel format not accelerated", "WGL: The driver does not appear to support OpenGL",
        "No available video device", "Failed to create the GLFW window", "Could not create context"].iter().any(|s| text.contains(s)) {
        push_once(details, "The game couldn't open its window with your graphics driver. Update your graphics driver (on macOS, update macOS), and make sure the game isn't running over Remote Desktop or a virtual display.".into());
    }
    if text.contains("Could not reserve enough space for object heap") || text.contains("Invalid maximum heap size") || text.contains("Initial heap size set to a larger value") {
        push_once(details, "Java couldn't get the memory the instance asks for. Lower the instance's memory in its settings.".into());
    }
    if text.contains("There is insufficient memory for the Java Runtime Environment") || text.contains("Native memory allocation (mmap) failed")
        || text.contains("Native memory allocation (malloc) failed") {
        push_once(details, "The computer ran out of memory. Close other apps, or lower the instance's memory so the system keeps enough for itself.".into());
    }
    if text.contains("Could not find or load main class") || text.contains("Error occurred during initialization of VM") || text.contains("Unrecognized VM option") {
        push_once(details, "Java couldn't start the game. Check the instance's extra Java arguments and the chosen Java.".into());
    }
    if text.contains("java.lang.NoSuchMethodError") || text.contains("java.lang.NoSuchFieldError") || text.contains("java.lang.NoClassDefFoundError")
        || text.contains("java.lang.ClassNotFoundException") || text.contains("java.lang.AbstractMethodError") || text.contains("java.lang.IncompatibleClassChangeError") {
        push_once(details, "This kind of error usually means a mod was made for a different version of Minecraft, the mod loader or another mod. Updating or removing the suspect usually fixes it.".into());
    }
    let watchdog = text.contains("java.lang.Error: Watchdog") || text.contains("ServerWatchdog");
    if watchdog && text.contains("Client shutdown") {
        push_once(details, "The game froze while closing and was stopped by its watchdog. Your world was most likely saved before that.".into());
    } else if watchdog || text.contains("A single server tick took") {
        push_once(details, "The game froze and was stopped by its watchdog.".into());
    }
}

/// Mod names from a crash report's "Fabric Mods:" list (id -> name), for mods we can't find a jar for.
fn mod_list_names(text: &str, names: &mut HashMap<String, String>) {
    let mut inside = false;
    for l in text.lines() {
        if l.trim_start().starts_with("Fabric Mods:") || l.trim_start().starts_with("Quilt Mods:") { inside = true; continue; }
        if inside {
            if !l.starts_with("\t\t") { inside = false; continue; }
            if let Some(c) = MOD_LIST_LINE.captures(l) { names.entry(c[1].to_string()).or_insert_with(|| c[2].to_string()); }
        }
    }
}

/// Frames at the top of RUNNABLE threads in a crash report's thread dump.
fn score_thread_dump(index: &ModIndex, tally: &mut Tally, text: &str, watchdog: bool) {
    let Some(start) = text.find("-- Thread Dump --") else { return };
    let dump = &text[start..];
    let dump = dump[1..].find("\n-- ").map(|e| &dump[..e + 1]).unwrap_or(dump);
    let (score, reason) = if watchdog { (45, "It was busy when the game froze") } else { (15, "It was running in another thread") };
    let mut runnable = false;
    let mut depth = 0;
    for l in dump.lines() {
        if l.starts_with('"') { runnable = l.contains("RUNNABLE"); depth = 0; continue; }
        if !runnable || depth >= 4 { continue; }
        let Some((class, method, forge, jar)) = frame_parts(l) else { continue };
        depth += 1;
        if let Some(o) = frame_owner(index, &class, &method, forge.as_deref(), jar.as_deref()) {
            tally.add(o, score, reason);
            runnable = false; // one owner per thread
        }
    }
}

/// Shorten a JVM message for display: method descriptors are noise.
fn tidy(s: &str) -> String {
    let s = Regex::new(r"\((?:\[*L[\w/$]+;|\[*[ZBCSIJFDV])*\)\[*(?:L[\w/$]+;|[ZBCSIJFDV])?").unwrap().replace_all(s, "(…)");
    let s = s.trim();
    if s.chars().count() > 300 { format!("{}…", s.chars().take(300).collect::<String>()) } else { s.to_string() }
}

// ------------------------------------------------------------------ analysis

/// The result of reading one text, before it's turned into a CrashInfo.
struct Findings { summary: Option<String>, tally: Tally, details: Vec<String>, names: HashMap<String, String> }

/// Analyse a Minecraft crash report (or a game log, `is_log`).
fn read_report(text: &str, index: &ModIndex, is_log: bool) -> Findings {
    let mut tally = Tally::default();
    let mut details = vec![];
    let mut names = HashMap::new();
    mod_list_names(text, &mut names);
    let lines: Vec<&str> = text.lines().map(|l| l.strip_prefix("[stderr] ").unwrap_or(l)).collect();
    // A crash report's own trace ends where the detailed walkthrough begins.
    let main_end = lines.iter().position(|l| l.starts_with("A detailed walkthrough of the error")).unwrap_or(lines.len());
    let mut blocks = parse_blocks(&lines[..main_end]);
    if is_log {
        // In a log, the last trace with frames is the one that ended the game.
        let start = blocks.iter().rposition(|b| !b.header.starts_with("Caused by") && !b.frames.is_empty());
        blocks = match start { Some(s) => blocks.split_off(s), None => vec![] };
    } else if let Some(end) = blocks.iter().skip(1).position(|b| !b.header.starts_with("Caused by")) {
        blocks.truncate(end + 1);
    }
    let summary = blocks.first().map(|b| tidy(b.header.trim_start_matches("Caused by: ")));
    score_trace(index, &mut tally, &blocks);
    if blocks.len() > 1 {
        let root = tidy(&blocks.last().unwrap().header);
        push_once(&mut details, format!("Root cause: {}", root.trim_start_matches("Caused by: ")));
    }
    let watchdog = summary.as_deref().is_some_and(|s| s.contains("Watchdog"));
    if !is_log { score_thread_dump(index, &mut tally, text, watchdog); }
    let joined = lines.join("\n");
    scan_statements(index, &mut tally, &joined, &mut names, &mut details);
    Findings { summary, tally, details, names }
}

/// Graphics driver libraries, by platform.
fn is_graphics_lib(lib: &str) -> bool {
    let l = lib.to_lowercase();
    ["libgl", "glengine", "opengl", "metal", "nvoglv", "nvogl", "nvwgf", "libnvidia", "atio6axx", "atig6", "amdxc", "amdvlk", "aticfx",
     "ig9icd", "ig7icd", "ig75icd", "igxelpicd", "iglhx", "d3d", "vulkan", "libdrm", "radeonsi", "iris_dri", "i965", "nouveau", "mesa", "dri.so", "agx", "applegpu"]
        .iter().any(|p| l.contains(p))
}

fn read_hs_err(text: &str, index: &ModIndex) -> Findings {
    let mut tally = Tally::default();
    let mut details = vec![];
    let names = HashMap::new();
    let signal = Regex::new(r"(?m)^#\s+(SIG\w+|EXCEPTION_\w+|Internal Error)").unwrap().captures(text).map(|c| c[1].to_string());
    let lines: Vec<&str> = text.lines().collect();
    let frame_line = lines.iter().position(|l| l.starts_with("# Problematic frame:")).and_then(|n| lines.get(n + 1)).copied();
    let pf = frame_line.and_then(|l| Regex::new(r"^#\s+(\S+)\s+\[([^\]+]+)(?:\+[^\]]*)?\]\s*(.*)$").unwrap().captures(l));
    let (ftype, lib, sym) = pf.map(|c| (c[1].to_string(), c[2].to_string(), c[3].trim().to_string())).unwrap_or_default();
    let java_frame = frame_line.and_then(|l| HS_FRAME.captures(l.trim_start_matches('#').trim()).map(|c| c[1].to_string()));

    let what = signal.clone().unwrap_or_else(|| "a fatal error".into());
    let summary = if !lib.is_empty() && (ftype.eq_ignore_ascii_case("C") || ftype == "V") {
        let s = if sym.is_empty() { String::new() } else { format!(" ({})", sym.split('+').next().unwrap_or(&sym)) };
        format!("Java crashed with {what} in native code: {lib}{s}")
    } else if let Some(j) = &java_frame {
        format!("Java crashed with {what} in {j}")
    } else if text.contains("There is insufficient memory") {
        "Java ran out of memory and stopped".to_string()
    } else {
        format!("Java crashed with {what}")
    };

    if !lib.is_empty() {
        if let Some(i) = index.by_native(&lib) {
            tally.add(Target::Mod(i), 100, format!("The crash was in {lib}, a native library that comes with this mod"));
        } else if lib.to_lowercase().contains("lwjgl") || lib.to_lowercase().contains("glfw") {
            push_once(&mut details, format!("The crash was in LWJGL ({lib}), the library Minecraft uses for graphics, sound and input. This usually comes from the graphics driver."));
        } else if lib.to_lowercase().contains("jvm") {
            push_once(&mut details, "The crash was inside Java itself. Try a different Java version for this instance.".into());
        } else if is_graphics_lib(&lib) {
            push_once(&mut details, format!("The crash was in the graphics driver ({lib}). Update your graphics driver (on macOS, update macOS). If you use shaders, try another shader pack or turn them off."));
        }
    }

    // Java frames: the stack of the crashing thread, top first.
    let frames: Vec<String> = {
        let sec = |name: &str| lines.iter().position(|l| l.starts_with(name)).map(|s| {
            lines[s + 1..].iter().take_while(|l| !l.trim().is_empty()).filter_map(|l| HS_FRAME.captures(l).map(|c| c[1].to_string())).collect::<Vec<_>>()
        });
        sec("Native frames:").filter(|f| !f.is_empty()).or_else(|| sec("Java frames:")).unwrap_or_default()
    };
    let mut seen: Vec<Target> = vec![];
    for q in &frames {
        let Some((class, method)) = q.rsplit_once('.') else { continue };
        let Some(o) = frame_owner(index, class, method, None, None) else { continue };
        if seen.contains(&o) { continue; }
        let (score, reason) = match seen.len() {
            0 => (55, format!("Its code was running when {} crashed", if lib.is_empty() { "Java" } else { lib.as_str() })),
            1 => (20, "Its code was in the crashing thread's stack".to_string()),
            _ => (10, "Its code was in the crashing thread's stack".to_string()),
        };
        tally.add(o.clone(), score, reason);
        seen.push(o);
    }
    if let Some(v) = Regex::new(r"(?m)^# JRE version: (.+)$").unwrap().captures(text) { details.push(format!("Java: {}", v[1].trim())); }
    advice(text, &mut details);
    Findings { summary: Some(summary), tally, details, names }
}

/// Turn findings into a CrashInfo: rank, set confidence, fill in titles.
fn finish(f: Findings, index: &ModIndex, titles: &HashMap<String, String>, file: Option<String>, kind: CrashKind) -> CrashInfo {
    let mut ranked: Vec<(Target, u32, String)> = f.tally.order.iter().map(|t| {
        let mut rs = f.tally.scores[t].clone();
        rs.sort_by_key(|r| std::cmp::Reverse(r.1));
        let total: u32 = rs.iter().map(|r| r.1).sum();
        (t.clone(), total, rs[0].0.clone())
    }).collect();
    ranked.sort_by_key(|r| std::cmp::Reverse(r.1)); // stable: earlier evidence wins ties
    let suspects = ranked.into_iter().filter(|r| r.1 >= 10).take(6).map(|(t, score, reason)| {
        let confidence = if score >= 80 { Confidence::High } else if score >= 40 { Confidence::Medium } else { Confidence::Low };
        match t {
            Target::Mod(i) => {
                let m = &index.mods[i];
                let title = titles.get(&m.path).cloned().filter(|t| !t.is_empty()).unwrap_or_else(|| m.name.clone());
                Suspect { path: m.path.clone(), title, reason, confidence }
            }
            Target::Id(id) => {
                let title = f.names.get(&id).cloned().unwrap_or_else(|| id.clone());
                Suspect { path: String::new(), title, reason: format!("{reason}. It isn't an enabled mod in this instance"), confidence }
            }
        }
    }).collect();
    CrashInfo { file, kind, summary: f.summary.unwrap_or_default(), suspects, details: f.details }
}

/// Analyse a crash report's text. `titles` maps content paths to display names.
pub fn analyze_report(text: &str, index: &ModIndex, titles: &HashMap<String, String>, file: Option<String>) -> CrashInfo {
    finish(read_report(text, index, false), index, titles, file, CrashKind::Game)
}

/// Analyse a JVM fatal error log (hs_err_pid*.log).
pub fn analyze_hs_err(text: &str, index: &ModIndex, titles: &HashMap<String, String>, file: Option<String>) -> CrashInfo {
    finish(read_hs_err(text, index), index, titles, file, CrashKind::Native)
}

/// Analyse a game log. None when it shows no sign of what went wrong.
pub fn analyze_log(text: &str, index: &ModIndex, titles: &HashMap<String, String>, file: Option<String>) -> Option<CrashInfo> {
    let f = read_report(text, index, true);
    if f.summary.is_none() && f.tally.order.is_empty() && f.details.is_empty() { return None; }
    let launch = ["Incompatible mods found", "Incompatible mod set", "incompatible mod set", "Missing or unsupported mandatory dependencies",
        "has been compiled by a more recent version", "Unsupported class file major version", "Could not find or load main class",
        "Error occurred during initialization of VM", "Unrecognized VM option", "Could not reserve enough space", "ModResolutionException",
        "Mod loading has failed", "FormattedException"].iter().any(|s| text.contains(s));
    let kind = if launch { CrashKind::Launch } else if f.summary.is_some() { CrashKind::Game } else { CrashKind::Unknown };
    let mut info = finish(f, index, titles, file, kind);
    if info.summary.is_empty() {
        info.summary = text.lines().rev().find(|l| l.contains("ERROR") || l.contains("FATAL") || l.starts_with("[stderr] Error"))
            .map(|l| tidy(l.trim_start_matches("[stderr] "))).unwrap_or_default();
    }
    Some(info)
}

/// Hide secrets in text the person might copy or share: the value after
/// `--accessToken` (JVM fatal error logs print the whole java command line),
/// anything shaped like a JWT, and each of `known` (e.g. the current session token).
pub fn redact_secrets(text: &str, known: &[&str]) -> String {
    static ACCESS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(--accessToken[ =]+)\S+").unwrap());
    static JWT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"eyJ[A-Za-z0-9_-]{4,}\.[A-Za-z0-9_-]{4,}\.[A-Za-z0-9_-]+").unwrap());
    let mut out = text.to_string();
    for k in known.iter().filter(|k| k.len() >= 8) { out = out.replace(k, "<access token>"); }
    let out = ACCESS.replace_all(&out, "${1}<access token>");
    JWT.replace_all(&out, "<access token>").into_owned()
}

impl CrashInfo {
    /// [`redact_secrets`] over everything shown or copied.
    pub fn redacted(mut self, known: &[&str]) -> Self {
        self.summary = redact_secrets(&self.summary, known);
        for d in &mut self.details { *d = redact_secrets(d, known); }
        for s in &mut self.suspects { s.reason = redact_secrets(&s.reason, known); }
        self
    }
}

fn modified(p: &Path) -> Option<SystemTime> { std::fs::metadata(p).ok()?.modified().ok() }

/// The newest file in `dir` matching `pred`, written at or after `since`.
fn newest(dir: &Path, since: Option<SystemTime>, pred: impl Fn(&str) -> bool) -> Option<(PathBuf, SystemTime)> {
    std::fs::read_dir(dir).ok()?.flatten()
        .filter(|e| pred(&e.file_name().to_string_lossy()))
        .filter_map(|e| { let p = e.path(); let t = modified(&p)?; Some((p, t)) })
        .filter(|(_, t)| since.is_none_or(|s| *t >= s))
        .max_by_key(|(_, t)| *t)
}

/// The newest crash report and hs_err log written at or after `since`.
/// A crash file and when it was written.
pub type Dated = (PathBuf, SystemTime);

/// The newest crash report and hs_err log (after `since`, when given).
pub fn crash_files(game_dir: &Path, since: Option<SystemTime>) -> (Option<Dated>, Option<Dated>) {
    let report = newest(&game_dir.join("crash-reports"), since, |n| n.starts_with("crash-") && n.ends_with(".txt"));
    let hs = newest(game_dir, since, |n| n.starts_with("hs_err_pid") && n.ends_with(".log"));
    (report, hs)
}

/// Read a file as text, keeping only the last `max` bytes of big ones.
fn read_text(p: &Path, max: u64) -> Option<String> {
    let mut f = std::fs::File::open(p).ok()?;
    let len = f.metadata().ok()?.len();
    if len > max { f.seek(std::io::SeekFrom::Start(len - max)).ok()?; }
    let mut buf = vec![];
    f.read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

fn rel(game_dir: &Path, p: &Path) -> String {
    p.strip_prefix(game_dir).unwrap_or(p).to_string_lossy().replace('\\', "/")
}

/// Analyse what a session left behind. `since` is when the game started
/// (None: look at the newest files whenever they were written); `log_tail`
/// is the end of the game's output. Sources in order: a crash report, a JVM
/// fatal error log, `logs/latest.log`, the output. None when nothing is found.
pub fn analyze(game_dir: &Path, since: Option<SystemTime>, log_tail: &[String], titles: &HashMap<String, String>) -> Option<CrashInfo> {
    let index = ModIndex::scan(game_dir);
    let (report, hs) = crash_files(game_dir, since);
    // Without a session time, take whichever of the two is newer.
    let report_first = match (&report, &hs) { (Some(r), Some(h)) => since.is_some() || r.1 >= h.1, _ => true };
    let tail = log_tail.join("\n");
    let mut info = match (report, hs) {
        (Some((r, _)), _) if report_first => read_text(&r, 4 << 20).map(|t| analyze_report(&t, &index, titles, Some(rel(game_dir, &r)))),
        (_, Some((h, _))) => read_text(&h, 4 << 20).map(|t| analyze_hs_err(&t, &index, titles, Some(rel(game_dir, &h)))),
        (Some((r, _)), None) => read_text(&r, 4 << 20).map(|t| analyze_report(&t, &index, titles, Some(rel(game_dir, &r)))),
        (None, None) => None,
    };
    if info.is_none() {
        let latest = game_dir.join("logs/latest.log");
        let fresh = modified(&latest).is_some_and(|t| since.is_none_or(|s| t >= s));
        // The captured output also has stderr and JVM errors that latest.log lacks.
        info = analyze_log(&tail, &index, titles, None).filter(|i| !i.summary.is_empty() || !i.suspects.is_empty());
        if info.is_none() && fresh {
            info = read_text(&latest, 8 << 20).and_then(|t| analyze_log(&t, &index, titles, Some("logs/latest.log".into())));
        }
    } else if let Some(i) = info.as_mut() {
        // Advice the output may add (e.g. out of memory printed to stderr).
        let mut extra = vec![];
        advice(&tail, &mut extra);
        for d in extra { push_once(&mut i.details, d); }
    }
    info
}

/// `analyze` for an instance, with titles from its content manifest.
pub fn analyze_instance(paths: &Paths, inst: &Instance, since: Option<SystemTime>, log_tail: &[String]) -> Option<CrashInfo> {
    let titles: HashMap<String, String> = Manifest::load(paths, inst).items.into_iter().map(|i| (i.path, i.title)).collect();
    analyze(&inst.game_dir(paths), since, log_tail, &titles)
}

/// A file a CrashInfo may point at, checked to stay inside the game dir.
pub fn crash_file_path(game_dir: &Path, file: &str) -> Option<PathBuf> {
    let ok = !file.contains("..") && !file.contains('\\') && !file.starts_with('/') && (
        (file.starts_with("crash-reports/") && file.matches('/').count() == 1 && file.ends_with(".txt"))
        || (file.starts_with("hs_err_pid") && !file.contains('/') && file.ends_with(".log"))
        || file == "logs/latest.log");
    ok.then(|| game_dir.join(file))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn entry(path: &str, ids: &[&str], name: &str, pkgs: &[&str]) -> ModEntry {
        ModEntry {
            path: path.into(), ids: ids.iter().map(|s| s.to_string()).collect(), name: name.into(),
            packages: pkgs.iter().map(|s| s.to_string()).collect(), ..Default::default()
        }
    }

    fn planet_index() -> ModIndex {
        let mut voxy = entry("mods/voxy-metal.jar", &["voxy"], "Voxy Metal", &["me.cortex.voxy.client", "me.cortex.voxy.client.mixin.sodium"]);
        voxy.mixin_configs.insert("client.voxy.mixins.json".into());
        ModIndex { mods: vec![
            entry("mods/sodium.jar", &["sodium"], "Sodium", &["net.caffeinemc.mods.sodium.client.render", "net.caffeinemc.mods.sodium.client.render.chunk"]),
            voxy,
            entry("mods/cubism.jar", &["cubism"], "Cubism", &["dev.cubism.cube", "dev.cubism.worldgen", "dev.cubism.universe"]),
            entry("mods/webgui.jar", &["webgui"], "WebGUI", &["land.webgui", "org.cef"]),
            entry("mods/fabric-api.jar", &["fabric-api", "fabric-rendering-v1"], "Fabric API", &["net.fabricmc.fabric.impl.client.rendering"]),
        ] }
    }

    fn titles() -> HashMap<String, String> { HashMap::from([("mods/sodium.jar".to_string(), "Sodium (from Modrinth)".to_string())]) }

    #[test]
    fn mixin_failure_names_the_mod_not_its_target() {
        let info = analyze_report(include_str!("../tests/fixtures/crash-mixin.txt"), &planet_index(), &titles(), Some("crash-reports/a.txt".into()));
        assert_eq!(info.kind, CrashKind::Game);
        assert!(info.summary.starts_with("me.cortex.voxy.client.LoadException: Force crashing"), "{}", info.summary);
        assert_eq!(info.suspects[0].path, "mods/voxy-metal.jar");
        assert_eq!(info.suspects[0].confidence, Confidence::High);
        // Sodium is where the mixin was aimed: possible, but much less likely.
        let sodium = info.suspects.iter().find(|s| s.path == "mods/sodium.jar").unwrap();
        assert_eq!(sodium.title, "Sodium (from Modrinth)");
        assert_eq!(sodium.confidence, Confidence::Low);
        assert!(info.details.iter().any(|d| d.starts_with("Root cause:") && d.contains("(…)")), "{:?}", info.details);
    }

    #[test]
    fn thrown_from_mod_code() {
        let info = analyze_report(include_str!("../tests/fixtures/crash-server.txt"), &planet_index(), &HashMap::new(), None);
        assert_eq!(info.summary, "java.lang.IllegalArgumentException: 4.0 > -4.0");
        assert_eq!(info.suspects.len(), 1);
        assert_eq!(info.suspects[0].title, "Cubism");
        assert_eq!(info.suspects[0].reason, "The error was thrown from its code");
        assert_eq!(info.suspects[0].confidence, Confidence::High);
    }

    #[test]
    fn graphics_failure_has_advice_and_no_suspects() {
        let info = analyze_report(include_str!("../tests/fixtures/crash-sdl.txt"), &planet_index(), &HashMap::new(), None);
        assert!(info.suspects.is_empty());
        assert!(info.summary.contains("No available video device"));
        assert!(info.details.iter().any(|d| d.contains("graphics driver")));
    }

    #[test]
    fn watchdog_uses_thread_dump() {
        let info = analyze_report(include_str!("../tests/fixtures/crash-watchdog.txt"), &planet_index(), &HashMap::new(), None);
        assert!(info.summary.contains("Watchdog"));
        assert_eq!(info.suspects[0].path, "mods/webgui.jar");
        assert_eq!(info.suspects[0].confidence, Confidence::Medium);
        assert!(info.details.iter().any(|d| d.contains("froze while closing")));
    }

    #[test]
    fn hs_err_in_graphics_driver() {
        let info = analyze_hs_err(include_str!("../tests/fixtures/hs_err.log"), &planet_index(), &HashMap::new(), Some("hs_err_pid1.log".into()));
        assert_eq!(info.kind, CrashKind::Native);
        assert!(info.summary.contains("SIGSEGV") && info.summary.contains("libGLProgrammability.dylib"), "{}", info.summary);
        assert!(info.details.iter().any(|d| d.contains("graphics driver")));
        // Iris (via its mixin handler) was running, but isn't installed here.
        assert_eq!(info.suspects[0].title, "iris");
        assert_eq!(info.suspects[0].path, "");
        assert_eq!(info.suspects[0].confidence, Confidence::Medium);
    }

    #[test]
    fn hs_err_in_mod_native() {
        let mut index = planet_index();
        index.mods[3].natives.insert("libjcef.dylib".into());
        let text = "#\n#  SIGSEGV (0xb) at pc=0x1, pid=1, tid=2\n#\n# Problematic frame:\n# C  [libjcef.dylib+0x1234]  cef_shutdown+0x10\n#\n";
        let info = analyze_hs_err(text, &index, &HashMap::new(), None);
        assert_eq!(info.suspects[0].path, "mods/webgui.jar");
        assert_eq!(info.suspects[0].confidence, Confidence::High);
    }

    #[test]
    fn fabric_missing_dependency() {
        let log = "[main/ERROR]: Incompatible mods found!\nnet.fabricmc.loader.impl.FormattedException: Some of your mods are incompatible with the game or each other!\n\
            A potential solution has been determined, this may resolve your problem:\n\t - Install fabric-api, any version.\nMore details:\n\
            \t - Mod 'Cubism' (cubism) 0.3.0 requires any version of fabric-api, which is missing!\n\
            \t - Mod 'Sodium' (sodium) 0.9.3 requires version 1.21.4 of 'Minecraft' (minecraft), but only the wrong version is present: 26.3!\n\
            \tat net.fabricmc.loader.impl.FormattedException.ofLocalized(FormattedException.java:51)\n";
        let info = analyze_log(log, &planet_index(), &HashMap::new(), None).unwrap();
        assert_eq!(info.kind, CrashKind::Launch);
        let cubism = info.suspects.iter().find(|s| s.title == "Cubism").unwrap();
        assert_eq!(cubism.reason, "Needs fabric-api, which isn't installed");
        assert_eq!(cubism.confidence, Confidence::High);
        let sodium = info.suspects.iter().find(|s| s.title == "Sodium").unwrap();
        assert_eq!(sodium.reason, "It's made for a different Minecraft version");
    }

    #[test]
    fn forge_suspected_mods_and_frames() {
        let report = "---- Minecraft Crash Report ----\nDescription: Ticking entity\n\n\
            java.lang.NoSuchMethodError: 'void com.example.lib.Api.call()'\n\
            \tat TRANSFORMER/create@0.5.1.f/com.simibubi.create.Foo.tick(Foo.java:12) ~[create-1.20.1-0.5.1.f.jar%23263!/:0.5.1.f] {re:classloading}\n\
            \tat TRANSFORMER/minecraft@1.20.1/net.minecraft.world.level.Level.tick(Level.java:1) ~[client-1.20.1-srg.jar%23300!/:?] {}\n\n\n\
            A detailed walkthrough of the error, its code path and all known details is as follows:\n\
            -- Head --\nThread: Server thread\nSuspected Mods: \n\tCreate (create), Version: 0.5.1.f\n\t\tIssue tracker URL: https://example.invalid\n";
        let index = ModIndex { mods: vec![entry("mods/create-1.20.1-0.5.1.f.jar", &["create"], "Create", &[])] };
        let info = analyze_report(report, &index, &HashMap::new(), None);
        assert_eq!(info.suspects.len(), 1);
        assert_eq!(info.suspects[0].path, "mods/create-1.20.1-0.5.1.f.jar");
        assert_eq!(info.suspects[0].reason, "The crash report names it as the suspected mod");
        assert!(info.details.iter().any(|d| d.contains("different version")));
    }

    #[test]
    fn forge_missing_dependency() {
        let log = "Missing or unsupported mandatory dependencies:\n\tMod ID: 'flywheel', Requested by: 'create', Expected range: '[0.6.10,0.6.11)', Actual version: '[MISSING]'\n";
        let index = ModIndex { mods: vec![entry("mods/create.jar", &["create"], "Create", &[])] };
        let info = analyze_log(log, &index, &HashMap::new(), None).unwrap();
        assert_eq!(info.kind, CrashKind::Launch);
        assert_eq!(info.suspects[0].reason, "Needs flywheel, which isn't installed");
    }

    #[test]
    fn wrong_java_and_memory() {
        let log = "[stderr] Exception in thread \"main\" java.lang.UnsupportedClassVersionError: dev/cubism/cube/Main has been compiled by a more recent version of the Java Runtime (class file version 65.0), this version of the Java Runtime only recognizes class file versions up to 61.0\n\
            [stderr] \tat java.base/java.lang.ClassLoader.defineClass1(Native Method)\n";
        let info = analyze_log(log, &planet_index(), &HashMap::new(), None).unwrap();
        assert_eq!(info.kind, CrashKind::Launch);
        assert_eq!(info.suspects[0].title, "Cubism");
        assert!(info.details.iter().any(|d| d.contains("needs Java 21") && d.contains("Java 17")), "{:?}", info.details);

        let oom = "java.lang.OutOfMemoryError: Java heap space\n\tat net.minecraft.Foo.bar(Foo.java:1)\n";
        let info = analyze_log(oom, &planet_index(), &HashMap::new(), None).unwrap();
        assert!(info.details.iter().any(|d| d.contains("more memory")));
    }

    #[test]
    fn indexes_jars_and_finds_files() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path();
        std::fs::create_dir_all(game.join("mods")).unwrap();
        std::fs::create_dir_all(game.join("crash-reports")).unwrap();
        let o = zip::write::SimpleFileOptions::default();
        // A nested jar (jar-in-jar) with its own id and package.
        let mut inner = Cursor::new(vec![]);
        { let mut z = zip::ZipWriter::new(&mut inner);
          z.start_file("fabric.mod.json", o).unwrap(); z.write_all(br#"{"id":"cool-lib"}"#).unwrap();
          z.start_file("com/cool/lib/Lib.class", o).unwrap(); z.finish().unwrap(); }
        let mut z = zip::ZipWriter::new(std::fs::File::create(game.join("mods/cool.jar")).unwrap());
        z.start_file("fabric.mod.json", o).unwrap();
        z.write_all(b"{\"id\":\"cool\",\"name\":\"Cool\n Mod\",\"mixins\":[\"cool.mixins.json\"]}").unwrap();
        z.start_file("com/cool/Main.class", o).unwrap();
        z.start_file("META-INF/versions/21/com/cool/v21/X.class", o).unwrap();
        z.start_file("natives/libcool.dylib", o).unwrap();
        z.start_file("META-INF/jars/lib.jar", o).unwrap(); z.write_all(&inner.into_inner()).unwrap();
        z.finish().unwrap();
        std::fs::write(game.join("mods/off.jar.disabled"), b"").unwrap();

        let index = ModIndex::scan(game);
        assert_eq!(index.mods.len(), 1);
        let m = &index.mods[0];
        assert_eq!(m.ids, ["cool", "cool-lib"]);
        assert_eq!(m.name, "Cool  Mod");
        assert!(m.packages.contains("com.cool") && m.packages.contains("com.cool.v21"));
        assert!(m.nested_packages.contains("com.cool.lib"));
        assert!(m.mixin_configs.contains("cool.mixins.json"));
        assert!(m.natives.contains("libcool.dylib"));
        assert_eq!(index.by_class("com.cool.lib.Lib"), Some(0));
        assert_eq!(index.by_id("cool-lib"), Some(0));

        // Only files written since the session started count.
        std::fs::write(game.join("crash-reports/crash-1-client.txt"), "---- Minecraft Crash Report ----\n\njava.lang.IllegalStateException: boom\n\tat com.cool.Main.run(Main.java:1)\n").unwrap();
        let later = SystemTime::now() + std::time::Duration::from_secs(60);
        assert!(analyze(game, Some(later), &[], &HashMap::new()).is_none());
        let info = analyze(game, None, &[], &HashMap::new()).unwrap();
        assert_eq!(info.file.as_deref(), Some("crash-reports/crash-1-client.txt"));
        assert_eq!(info.suspects[0].path, "mods/cool.jar");
        assert_eq!(info.suspects[0].title, "Cool  Mod");

        assert!(crash_file_path(game, "crash-reports/crash-1-client.txt").is_some());
        assert!(crash_file_path(game, "hs_err_pid12.log").is_some());
        assert!(crash_file_path(game, "../x/crash-reports/a.txt").is_none());
        assert!(crash_file_path(game, "mods/cool.jar").is_none());
    }

    #[test]
    fn hides_tokens() {
        let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dozjgNryP4J3jVmNHl0w5N_XgL0n3I9PlFUP0THsR8U";
        let hs = format!("Command Line: -Xmx4G net.minecraft.client.main.Main --username Steve --accessToken {jwt} --version 1.21.4\n\
                          java_command: net.minecraft.client.main.Main --accessToken abc.def --userType msa");
        let r = redact_secrets(&hs, &[]);
        assert!(!r.contains(jwt) && !r.contains("abc.def"), "{r}");
        assert!(r.contains("--accessToken <access token> --version 1.21.4") && r.contains("--userType msa"));
        // A JWT anywhere, and a known token.
        assert_eq!(redact_secrets(&format!("token={jwt};"), &[]), "token=<access token>;");
        assert_eq!(redact_secrets("x SECRET123456 y", &["SECRET123456"]), "x <access token> y");
        let info = CrashInfo { file: None, kind: CrashKind::Native, summary: format!("crash {jwt}"), suspects: vec![], details: vec![hs] };
        let info = info.redacted(&[]);
        assert!(!info.summary.contains(jwt) && !info.details[0].contains(jwt));
    }
}
