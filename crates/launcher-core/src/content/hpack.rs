//! Horizon's own modpack format, `.hpack` (horizon-rust/horizon
//! docs/modding/src/reference/registry-index.md, `horizon_mod_package::modpack`): a zip holding
//! `horizon-modpack.toml`, which names each mod by registry id, version and SHA-256 (the files
//! come from Horizon's registry, never the pack), and optionally `overrides/` with only
//! `options.txt`, `horizon-graphics.txt`, `horizon-extras.txt`, `resourcepacks/<name>.zip` and
//! `horizon-mods/.horizon-mod-data/<a listed mod>/...`, each at most 64 MiB and 256 MiB in all.
//! Unknown keys and any other file refuse the pack, here as in Horizon.
//!
//! Export writes one from a Horizon instance (what the format can't hold is reported back);
//! import makes a Horizon instance from one (each mod downloaded and checked like a registry
//! install), from a file or from Horizon's registry.

use super::export::{safe_rel, Exported, Skipped};
use super::modpack::Imported;
use super::{is_disabled, Content, Installed, Kind, Manifest, Source};
use crate::download::{download_all, Job};
use crate::error::IoCtx;
use crate::instance::{Instance, Loader, LoaderKind};
use crate::paths::{ensure_parent, Paths};
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub const MANIFEST: &str = "horizon-modpack.toml";
pub const FORMAT: u32 = 1;
const OVERRIDES: &str = "overrides/";
const MAX_OVERRIDE: u64 = 64 << 20;
const MAX_OVERRIDES: u64 = 256 << 20;
/// The settings files an override may replace.
pub const SETTINGS: [&str; 3] = ["options.txt", "horizon-graphics.txt", "horizon-extras.txt"];
/// A mod's own saved settings, under `horizon-mods/`.
pub const STORAGE_DIR: &str = ".horizon-mod-data";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct HpackManifest {
    pub format: u32,
    /// `[a-z0-9_]{1,64}`: Horizon's profile folder.
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub authors: Vec<String>,
    /// The Minecraft version it is for.
    pub game: String,
    #[serde(default)]
    pub mods: Vec<HpackMod>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct HpackMod {
    pub id: String,
    pub version: String,
    pub sha256: String,
    /// Turned on in the profile's `horizon-mods.txt`.
    #[serde(default = "yes")]
    pub on: bool,
}
fn yes() -> bool { true }

fn id_ok(id: &str) -> bool { (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_') }

/// Read and check `horizon-modpack.toml` as Horizon does.
pub fn parse_manifest(text: &str) -> std::result::Result<HpackManifest, String> {
    let m: HpackManifest = toml::from_str(text).map_err(|e| format!("{MANIFEST}: {e}"))?;
    if m.format != FORMAT { return Err(format!("{MANIFEST}: format {}; Perfect Launcher reads {FORMAT}", m.format)); }
    if !id_ok(&m.id) { return Err(format!("{MANIFEST}: id {:?} is not [a-z0-9_]{{1,64}}", m.id)); }
    for (i, pm) in m.mods.iter().enumerate() {
        let hex = pm.sha256.len() == 64 && pm.sha256.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        if !id_ok(&pm.id) || !hex || pm.version.is_empty() {
            return Err(format!("{MANIFEST}: mod {:?} needs an id, a version and a lowercase hex sha256", pm.id));
        }
        if m.mods[..i].iter().any(|o| o.id == pm.id) { return Err(format!("{MANIFEST}: mod {} is listed twice", pm.id)); }
    }
    Ok(m)
}

/// Whether `path` (under `overrides/`) may be in a pack with `manifest`.
pub fn check_override(path: &str, manifest: &HpackManifest) -> std::result::Result<(), String> {
    let parts: Vec<&str> = path.split('/').collect();
    let plain = |p: &&str| !p.is_empty() && !p.starts_with('.') && p.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-+ ".contains(&b));
    let ok = match parts.as_slice() {
        [file] => SETTINGS.contains(file),
        ["resourcepacks", name] => plain(name) && name.ends_with(".zip"),
        ["horizon-mods", dir, id, rest @ ..] => *dir == STORAGE_DIR && manifest.mods.iter().any(|m| m.id == *id) && !rest.is_empty() && rest.iter().all(plain),
        _ => false,
    };
    if ok { Ok(()) } else {
        Err(format!("overrides/{path}: only {}, resourcepacks/<name>.zip and horizon-mods/{STORAGE_DIR}/<a listed mod>/ may be overridden", SETTINGS.join(", ")))
    }
}

/// A `.hpack` as read: its manifest and its override paths (under `overrides/`).
#[derive(Debug)]
pub struct Hpack { pub manifest: HpackManifest, pub overrides: Vec<String> }

/// Read and check a `.hpack` without unpacking anything.
pub fn read(path: &Path) -> Result<Hpack> {
    let bad = |m: String| Error::Other(format!("That Horizon modpack can't be used: {m}"));
    let f = std::fs::File::open(path).at(path)?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| bad(e.to_string()))?;
    let mut text = String::new();
    z.by_name(MANIFEST).map_err(|_| bad(format!("{MANIFEST} is missing")))?.take(1 << 20).read_to_string(&mut text).map_err(|e| bad(e.to_string()))?;
    let manifest = parse_manifest(&text).map_err(bad)?;
    let (mut overrides, mut total) = (vec![], 0u64);
    for i in 0..z.len() {
        let e = z.by_index_raw(i).map_err(|e| bad(e.to_string()))?;
        let name = e.name().map_err(|e| bad(e.to_string()))?.to_string();
        if name == MANIFEST || e.is_dir() { continue; }
        let rest = name.strip_prefix(OVERRIDES).ok_or_else(|| bad(format!("{name}: a modpack holds only {MANIFEST} and overrides/")))?;
        check_override(rest, &manifest).map_err(bad)?;
        if e.size() > MAX_OVERRIDE { return Err(bad(format!("{name} is over {} MiB", MAX_OVERRIDE >> 20))); }
        total += e.size();
        overrides.push(rest.to_string());
    }
    if total > MAX_OVERRIDES { return Err(bad(format!("overrides are over {} MiB", MAX_OVERRIDES >> 20))); }
    overrides.sort();
    Ok(Hpack { manifest, overrides })
}

/// Whether a file is a `.hpack` (by name, or a zip with `horizon-modpack.toml`).
pub fn is_hpack(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("hpack")) || super::super::horizon::hmod::zip_has(path, MANIFEST)
}

/// `name` as a pack id: lowercase letters, digits and `_`.
pub fn pack_id(name: &str) -> String {
    let mut id: String = name.to_lowercase().chars().map(|c| if c.is_ascii_lowercase() || c.is_ascii_digit() { c } else { '_' }).collect();
    while id.contains("__") { id = id.replace("__", "_"); }
    let id = id.trim_matches('_').chars().take(64).collect::<String>();
    if id.is_empty() { "pack".into() } else { id }
}

/// What the export dialog asks.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct HpackOptions {
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
}

/// What would go in a `.hpack` of `inst`: the manifest, override files (pack path, game path)
/// and what can't go in. Needs Horizon's registry (`registry`) to name the mods.
pub fn plan(paths: &Paths, inst: &Instance, opts: &HpackOptions, registry: &crate::horizon::registry::Index) -> (HpackManifest, Vec<(String, PathBuf)>, Vec<Skipped>) {
    let game = inst.game_dir(paths);
    let manifest = Manifest::load(paths, inst);
    let name = if opts.name.trim().is_empty() { inst.name.clone() } else { opts.name.trim().to_string() };
    let mut m = HpackManifest {
        format: FORMAT, id: pack_id(&name), name, version: if opts.version.trim().is_empty() { "1.0.0".into() } else { opts.version.trim().to_string() },
        description: opts.description.trim().to_string(), authors: vec![], game: inst.minecraft.clone(), mods: vec![],
    };
    let mut files: Vec<(String, PathBuf)> = vec![];
    let mut skipped = vec![];
    let skip = |skipped: &mut Vec<Skipped>, title: &str, reason: &str| skipped.push(Skipped { title: title.to_string(), reason: reason.to_string(), url: None });
    let tracked: Vec<&Installed> = manifest.items.iter().filter(|i| safe_rel(&i.path) && game.join(&i.path).is_file()).collect();
    for i in &tracked {
        let file = game.join(&i.path);
        match i.kind {
            Kind::Mod => {
                let sha = crate::horizon::dist::sha256_file(&file).ok();
                let listed = (i.source == Source::Horizon).then(|| registry.project(&i.project_id)).flatten()
                    .and_then(|p| p.versions.iter().find(|v| Some(v.file.sha256.to_ascii_lowercase()) == sha).map(|v| (p, v)));
                match listed {
                    Some((p, v)) if m.mods.iter().all(|x| x.id != p.id) =>
                        m.mods.push(HpackMod { id: p.id.clone(), version: v.version.clone(), sha256: v.file.sha256.to_ascii_lowercase(), on: !is_disabled(&i.path) }),
                    Some(_) => {}
                    None => skip(&mut skipped, &i.title, "Horizon modpacks only list mods from Horizon's registry, and it doesn't list this file"),
                }
            }
            Kind::ResourcePack => {
                let name = i.path.trim_end_matches(".disabled").rsplit('/').next().unwrap_or_default().to_string();
                let rel = format!("resourcepacks/{name}");
                if is_disabled(&i.path) { continue; }
                match check_override(&rel, &m) {
                    Ok(()) => files.push((rel, file)),
                    Err(_) => skip(&mut skipped, &i.title, "Horizon modpacks hold resource packs only as .zip files with plain names"),
                }
            }
            Kind::Shader => skip(&mut skipped, &i.title, "Horizon modpacks can't hold shader packs"),
            Kind::DataPack | Kind::Modpack => skip(&mut skipped, &i.title, "Horizon modpacks can't hold data packs"),
        }
    }
    // The person's own files: resource pack zips go in; mods can't (they must come from the registry).
    for l in manifest.local_files(paths, inst) {
        if is_disabled(&l.path) { continue; }
        match l.kind {
            Kind::ResourcePack if check_override(&l.path, &m).is_ok() && game.join(&l.path).is_file() => files.push((l.path.clone(), game.join(&l.path))),
            Kind::Mod => skip(&mut skipped, &l.name, "Horizon modpacks only list mods from Horizon's registry"),
            _ => skip(&mut skipped, &l.name, "Horizon modpacks can't hold this kind of file"),
        }
    }
    for s in SETTINGS { if game.join(s).is_file() { files.push((s.to_string(), game.join(s))); } }
    // The listed mods' own saved settings.
    let data = game.join(crate::horizon::hmod::MODS_DIR).join(STORAGE_DIR);
    for pm in &m.mods {
        let mut found = vec![];
        walk(&data.join(&pm.id), &mut found);
        for f in found {
            let Ok(rel) = f.strip_prefix(&game) else { continue };
            let rel = rel.to_string_lossy().replace('\\', "/");
            if check_override(&rel, &m).is_ok() { files.push((rel, f)); }
        }
    }
    // Size limits: what doesn't fit is left out, named.
    let mut total = 0u64;
    files.retain(|(rel, f)| {
        let size = std::fs::metadata(f).map(|m| m.len()).unwrap_or(u64::MAX);
        let fits = size <= MAX_OVERRIDE && total + size <= MAX_OVERRIDES;
        if fits { total += size; } else { skipped.push(Skipped { title: rel.clone(), reason: "Too big for a Horizon modpack (64 MiB a file, 256 MiB in all)".into(), url: None }); }
        fits
    });
    (m, files, skipped)
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() { walk(&p, out); } else if p.is_file() { out.push(p); }
    }
}

/// Write a `.hpack` of Horizon instance `inst` at `dest`.
pub async fn export(c: &Content, paths: &Paths, inst: &Instance, opts: &HpackOptions, dest: &Path) -> Result<Exported> {
    if inst.loader.kind != LoaderKind::Horizon { return Err(Error::Other("Only Horizon instances can be exported as Horizon modpacks (.hpack).".into())); }
    let reg = c.horizon_registry().await.map_err(|e| Error::Other(format!("Horizon's registry couldn't be read, and a Horizon modpack names its mods there: {e}")))?;
    let (manifest, files, skipped) = plan(paths, inst, opts, &reg.index);
    let size = write(dest, &manifest, &files)?;
    // What Horizon would refuse is never handed out.
    read(dest).inspect_err(|_| { let _ = std::fs::remove_file(dest); })?;
    Ok(Exported { path: dest.display().to_string(), size, skipped })
}

/// Write the zip: the manifest, then each override.
pub fn write(dest: &Path, manifest: &HpackManifest, files: &[(String, PathBuf)]) -> Result<u64> {
    use zip::write::SimpleFileOptions;
    ensure_parent(dest).at(dest)?;
    let tmp = dest.with_extension("hpack.part");
    let zerr = |e: zip::result::ZipError| Error::Archive { path: dest.into(), msg: e.to_string() };
    {
        let mut z = zip::ZipWriter::new(std::io::BufWriter::new(std::fs::File::create(&tmp).at(&tmp)?));
        let deflate = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        z.start_file(MANIFEST, deflate).map_err(zerr)?;
        z.write_all(toml::to_string(manifest).map_err(|e| Error::Other(e.to_string()))?.as_bytes()).at(&tmp)?;
        for (rel, src) in files {
            let opts = if rel.ends_with(".zip") { SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored) } else { deflate };
            z.start_file(format!("{OVERRIDES}{rel}"), opts).map_err(zerr)?;
            let mut f = std::fs::File::open(src).at(src)?;
            std::io::copy(&mut f, &mut z).at(src)?;
        }
        z.finish().map_err(zerr)?.flush().at(&tmp)?;
    }
    std::fs::rename(&tmp, dest).at(dest)?;
    Ok(std::fs::metadata(dest).map(|m| m.len()).unwrap_or(0))
}

/// Make a Horizon instance from the `.hpack` at `file`: every mod from Horizon's registry
/// (checked like a registry install), the overrides into its game folder, on the newest
/// Horizon build this computer can have. All or nothing.
pub async fn import(c: &Content, paths: &Paths, file: &Path) -> Result<Imported> { import_on(c, paths, file, None).await }

/// [`import`] on a given (build, Minecraft version) instead of the newest offered.
pub(crate) async fn import_on(c: &Content, paths: &Paths, file: &Path, build: Option<(String, String)>) -> Result<Imported> {
    let pack = read(file)?;
    let m = &pack.manifest;
    let reg = c.horizon_registry().await.map_err(|e| Error::Other(format!("Horizon's registry couldn't be read, and this modpack's mods come from there: {e}")))?;
    // Every mod must be in the registry as exactly that file, before anything is made.
    let mut wanted = vec![];
    for pm in &m.mods {
        let p = reg.index.project(&pm.id).ok_or_else(|| Error::Other(format!("This modpack needs {}, which Horizon's registry doesn't have.", pm.id)))?;
        let v = p.versions.iter().find(|v| v.version == pm.version && v.file.sha256.eq_ignore_ascii_case(&pm.sha256))
            .ok_or_else(|| Error::Other(format!("This modpack needs {} {}, which Horizon's registry doesn't list as that file.", pm.id, pm.version)))?;
        if !matches!(p.kind.as_str(), "mod" | "native-mod") { return Err(Error::Other(format!("{} isn't a mod in Horizon's registry.", pm.id))); }
        let f = reg.index.version(&pm.id, &pm.version)?;
        let folder = if p.kind == "native-mod" { crate::horizon::hmod::NATIVE_DIR } else { crate::horizon::hmod::MODS_DIR };
        let path = format!("{folder}/{}.hmod{}", pm.id, if pm.on { "" } else { ".disabled" });
        let title = if p.name.is_empty() { p.id.clone() } else { p.name.clone() };
        wanted.push((pm.clone(), f, v.file.size, path, title));
    }
    // The build: the newest this computer can have (a pack names only its Minecraft version).
    let (build, minecraft) = match build {
        Some(b) => b,
        None => {
            let list = crate::horizon::builds::list(&c.http, paths).await;
            let b = crate::horizon::builds::newest(&list).map(|b| b.id.clone())
                .ok_or_else(|| Error::Other(format!("Horizon has no build for {} right now, so this modpack can't be played here.", crate::horizon::builds::platform_name())))?;
            (b, if list.minecraft.is_empty() { m.game.clone() } else { list.minecraft.clone() })
        }
    };
    let mut notes = vec![];
    if minecraft != m.game { notes.push(format!("This modpack was made for Minecraft {}; Horizon plays {minecraft} now.", m.game)); }
    let inst = Instance::new(paths, &m.name, &minecraft, Loader { kind: LoaderKind::Horizon, version: Some(build) });
    inst.save(paths)?;
    let r = async {
        let game = inst.game_dir(paths);
        let mut jobs = vec![];
        for (_, f, size, path, _) in &wanted {
            let url = mirror(f.url.clone().ok_or_else(|| Error::Other("A mod of this modpack has no download.".into()))?);
            jobs.push(Job::new(url, game.join(path)).sha256(f.sha256.clone()).size(Some(*size)));
        }
        download_all(&c.http, jobs, 8, None).await?;
        for (pm, _, _, path, _) in &wanted { reg.index.check_file(&pm.id, &pm.version, &game.join(path))?; }
        // Overrides: checked again while they're written (sizes are the zip's own claim).
        let f = std::fs::File::open(file).at(file)?;
        let mut z = zip::ZipArchive::new(f).map_err(|e| Error::Archive { path: file.into(), msg: e.to_string() })?;
        let mut total = 0u64;
        for rel in &pack.overrides {
            if !safe_rel(rel) { continue; }
            let mut e = z.by_name(&format!("{OVERRIDES}{rel}")).map_err(|e| Error::Archive { path: file.into(), msg: e.to_string() })?;
            let out = game.join(rel);
            ensure_parent(&out).at(&out)?;
            let mut w = std::fs::File::create(&out).at(&out)?;
            let n = std::io::copy(&mut (&mut e).take(MAX_OVERRIDE + 1), &mut w).at(&out)?;
            total += n;
            if n > MAX_OVERRIDE || total > MAX_OVERRIDES { return Err(Error::Other("That Horizon modpack's files are bigger than it says.".into())); }
        }
        let items = wanted.iter().map(|(pm, _, _, path, title)| Installed {
            source: Source::Horizon, project_id: pm.id.clone(), version_id: pm.version.clone(), version_name: pm.version.clone(), title: title.clone(),
            kind: Kind::Mod, path: path.clone(), dependency: false, locked: false, icon: None, requires: vec![], over_pack: false,
        }).collect();
        Manifest { items }.save(paths, &inst)?;
        super::sync_horizon(paths, &inst);
        Ok(())
    }.await;
    match r {
        Ok(()) => Ok(Imported { instance: inst, manual: vec![], pending: vec![], missing_sources: vec![], notes }),
        Err(err) => { let _ = std::fs::remove_dir_all(paths.instance_dir(&inst.id)); Err(err) }
    }
}

/// Tests serve the registry's GitHub files from localhost.
#[cfg(test)]
pub(crate) static TEST_MIRROR: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
fn mirror(url: String) -> String {
    #[cfg(test)]
    if let Some(m) = TEST_MIRROR.lock().unwrap().clone() { return url.replacen("https://github.com", &m, 1); }
    url
}

/// Install a modpack from Horizon's registry (a `.hpack`, checked like any registry file).
pub async fn install_from_registry(c: &Content, paths: &Paths, project: &str, version: Option<&str>) -> Result<Imported> {
    let reg = c.horizon_registry().await?;
    let f = match version {
        Some(v) => reg.index.version(project, v)?,
        None => reg.index.versions(project, None, &c.horizon_support(None))?.into_iter().next()
            .ok_or_else(|| Error::Other("This modpack has no versions Perfect Launcher can install.".into()))?,
    };
    let url = f.url.clone().ok_or_else(|| Error::Other("This modpack has no download.".into()))?;
    let dest = paths.cache().join("modpacks").join(format!("{project}-{}.hpack", f.version_id));
    let _ = std::fs::remove_file(&dest);
    download_all(&c.http, vec![Job::new(url, dest.clone()).sha256(f.sha256.clone()).size(f.size)], 1, None).await?;
    let r = async {
        reg.index.check_file(project, &f.version_id, &dest)?;
        let mut imported = import(c, paths, &dest).await?;
        imported.instance.source = Some(format!("horizon:{project}:{}", f.version_id));
        imported.instance.save(paths)?;
        Ok(imported)
    }.await;
    let _ = std::fs::remove_file(&dest);
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    const PACK: &str = "format = 1\nid = \"cozy\"\nname = \"Cozy\"\nversion = \"1.0.0\"\ngame = \"26.3\"\n\n[[mods]]\nid = \"coords_hud\"\nversion = \"0.1.0\"\nsha256 = \"f891bde88f4b841fd35c4f3305bc8904b671ebe9d5ad28d5aecc57e8b23fc3ce\"\n";

    #[test]
    fn reads_the_documented_manifest() {
        let m = parse_manifest(PACK).unwrap();
        assert_eq!((m.id.as_str(), m.game.as_str(), m.mods.len(), m.mods[0].on), ("cozy", "26.3", 1, true));
        assert!(parse_manifest(&PACK.replace("format = 1", "format = 2")).is_err());
        assert!(parse_manifest(&format!("{PACK}extra = 1\n")).unwrap_err().contains("unknown field"));
        assert!(parse_manifest(&PACK.replace("id = \"cozy\"", "id = \"Cozy!\"")).is_err());
        assert!(parse_manifest(&PACK.replace("f891bde8", "F891BDE8")).is_err());
        let twice = format!("{PACK}\n[[mods]]\nid = \"coords_hud\"\nversion = \"0.2.0\"\nsha256 = \"{}\"\n", "a".repeat(64));
        assert!(parse_manifest(&twice).unwrap_err().contains("twice"));
        // What we write reads back.
        assert_eq!(parse_manifest(&toml::to_string(&m).unwrap()).unwrap(), m);
    }

    #[test]
    fn overrides_follow_horizons_rules() {
        let m = parse_manifest(PACK).unwrap();
        for ok in ["options.txt", "horizon-graphics.txt", "horizon-extras.txt", "resourcepacks/Faithful 32x.zip", "horizon-mods/.horizon-mod-data/coords_hud/settings.json"] {
            assert!(check_override(ok, &m).is_ok(), "{ok}");
        }
        for bad in ["config/x.toml", "resourcepacks/pack", "resourcepacks/../x.zip", "resourcepacks/.hidden.zip", "horizon-mods/x.hmod",
                    "horizon-mods/.horizon-mod-data/other/settings.json", "horizon-mods/.horizon-mod-data/coords_hud", "saves/World/level.dat"] {
            assert!(check_override(bad, &m).is_err(), "{bad}");
        }
        assert_eq!(pack_id("My Cozy Pack!"), "my_cozy_pack");
        assert_eq!(pack_id("!!!"), "pack");
    }

    #[test]
    fn written_packs_read_back_and_bad_ones_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let m = parse_manifest(PACK).unwrap();
        std::fs::write(dir.path().join("options.txt"), "fov:90").unwrap();
        let p = dir.path().join("cozy.hpack");
        write(&p, &m, &[("options.txt".into(), dir.path().join("options.txt"))]).unwrap();
        let h = read(&p).unwrap();
        assert_eq!((h.manifest, h.overrides), (m.clone(), vec!["options.txt".to_string()]));
        assert!(is_hpack(&p));
        // A file outside overrides/ refuses the pack.
        let bad = dir.path().join("bad.hpack");
        {
            let mut z = zip::ZipWriter::new(std::fs::File::create(&bad).unwrap());
            z.start_file(MANIFEST, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(PACK.as_bytes()).unwrap();
            z.start_file("mods/x.jar", zip::write::SimpleFileOptions::default()).unwrap();
            z.finish().unwrap();
        }
        assert!(read(&bad).unwrap_err().to_string().contains("only"));
    }
}
