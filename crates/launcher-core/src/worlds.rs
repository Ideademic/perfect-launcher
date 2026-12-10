//! Singleplayer worlds (`saves/`), their backups and data packs, the server
//! list (`servers.dat`) and screenshots of an instance's game directory.
//!
//! Every name that comes from the UI (world folder, backup file, data pack,
//! screenshot) must be a single path component; see [`check_name`].

use crate::error::IoCtx;
use crate::nbt::{Compound, NbtFile, Tag};
use crate::{Error, Result};
use serde::Serialize;
use std::io::Write;
use std::path::{Component, Path, PathBuf};

/// Reject anything that isn't one plain file or folder name.
pub fn check_name(name: &str) -> Result<()> {
    let bad = name.is_empty() || name == "." || name == ".."
        || name.contains(['/', '\\', ':', '\0'])
        || {
            let mut c = Path::new(name).components();
            !matches!((c.next(), c.next()), (Some(Component::Normal(_)), None))
        };
    if bad { Err(Error::Other(format!("\"{name}\" isn't a valid name."))) } else { Ok(()) }
}

fn other(msg: impl Into<String>) -> Error { Error::Other(msg.into()) }
fn mtime_ms(p: &Path) -> Option<i64> {
    let t = std::fs::metadata(p).ok()?.modified().ok()?;
    Some(t.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as i64)
}

/// Bytes used by a file or folder (symlinks are not followed).
pub fn size_on_disk(p: &Path) -> u64 {
    let Ok(m) = std::fs::symlink_metadata(p) else { return 0 };
    if m.is_dir() {
        std::fs::read_dir(p).map(|rd| rd.flatten().map(|e| size_on_disk(&e.path())).sum()).unwrap_or(0)
    } else if m.is_file() { m.len() } else { 0 }
}

/// Copy a file or folder, skipping symlinks and `session.lock`.
fn copy_all(src: &Path, dest: &Path) -> Result<()> {
    let m = std::fs::symlink_metadata(src).at(src)?;
    if m.is_dir() {
        std::fs::create_dir_all(dest).at(dest)?;
        for e in std::fs::read_dir(src).at(src)?.flatten() {
            if e.file_name() == "session.lock" { continue; }
            copy_all(&e.path(), &dest.join(e.file_name()))?;
        }
    } else if m.is_file() {
        std::fs::copy(src, dest).at(dest)?;
    }
    Ok(())
}

fn remove_all(p: &Path) -> Result<()> {
    match std::fs::symlink_metadata(p) {
        Ok(m) if m.is_dir() => std::fs::remove_dir_all(p).at(p),
        Ok(_) => std::fs::remove_file(p).at(p),
        Err(_) => Ok(()),
    }
}

// ---------- worlds ----------

#[derive(Debug, Clone, Serialize)]
pub struct World {
    /// Folder name under `saves/`; what every other call takes.
    pub folder: String,
    /// `LevelName` from level.dat (the folder name if it has none).
    pub name: String,
    /// "survival", "creative", "adventure", "spectator" or "hardcore".
    pub game_mode: String,
    /// Unix milliseconds.
    pub last_played: Option<i64>,
    pub size: u64,
    /// Absolute path of `icon.png`, if the world has one.
    pub icon: Option<String>,
    /// Minecraft version that last saved the world, e.g. "1.21.4".
    pub version: Option<String>,
    pub cheats: bool,
}

pub fn saves_dir(game_dir: &Path) -> PathBuf { game_dir.join("saves") }

fn world_dir(game_dir: &Path, folder: &str) -> Result<PathBuf> {
    check_name(folder)?;
    let dir = saves_dir(game_dir).join(folder);
    if !dir.join("level.dat").is_file() { return Err(other(format!("The world \"{folder}\" doesn't exist any more."))); }
    Ok(dir)
}

fn level_data(f: &NbtFile) -> Option<&Compound> { f.root.as_compound()?.compound("Data") }

fn read_world(dir: &Path) -> Option<World> {
    let folder = dir.file_name()?.to_string_lossy().into_owned();
    let level = dir.join("level.dat");
    if !level.is_file() { return None; }
    let file = NbtFile::read(&level).ok();
    let data = file.as_ref().and_then(level_data);
    let name = data.and_then(|d| d.str("LevelName")).filter(|s| !s.trim().is_empty()).unwrap_or(&folder).to_string();
    let hardcore = data.and_then(|d| d.int("hardcore")).unwrap_or(0) != 0;
    let game_mode = if hardcore { "hardcore" } else {
        match data.and_then(|d| d.int("GameType")).unwrap_or(0) { 1 => "creative", 2 => "adventure", 3 => "spectator", _ => "survival" }
    }.to_string();
    let icon = dir.join("icon.png");
    Some(World {
        name, game_mode,
        last_played: data.and_then(|d| d.int("LastPlayed")).filter(|&t| t > 0).or_else(|| mtime_ms(&level)),
        size: size_on_disk(dir),
        icon: icon.is_file().then(|| icon.display().to_string()),
        version: data.and_then(|d| d.compound("Version")).and_then(|v| v.str("Name")).map(String::from),
        cheats: data.and_then(|d| d.int("allowCommands")).unwrap_or(0) != 0,
        folder,
    })
}

/// Every world in `saves/`, most recently played first.
pub fn list_worlds(game_dir: &Path) -> Vec<World> {
    let Ok(rd) = std::fs::read_dir(saves_dir(game_dir)) else { return vec![] };
    let mut v: Vec<World> = rd.flatten().filter_map(|e| read_world(&e.path())).collect();
    v.sort_by(|a, b| b.last_played.cmp(&a.last_played).then_with(|| a.name.cmp(&b.name)));
    v
}

/// Moves the world to the Trash.
pub fn delete_world(game_dir: &Path, folder: &str) -> Result<()> {
    let dir = world_dir(game_dir, folder)?;
    crate::recycle::remove(&dir)
}

/// Change the name shown in-game (`LevelName`); the folder stays the same.
pub fn rename_world(game_dir: &Path, folder: &str, name: &str) -> Result<()> {
    let name = name.trim();
    if name.is_empty() { return Err(other("Give the world a name.")); }
    let level = world_dir(game_dir, folder)?.join("level.dat");
    let mut f = NbtFile::read(&level)?;
    let data = f.root.as_compound_mut().and_then(|c| c.compound_mut("Data"))
        .ok_or_else(|| other(format!("{} is damaged (no Data tag).", level.display())))?;
    data.insert("LevelName", Tag::String(name.into()));
    f.write(&level)
}

fn unique_folder(saves: &Path, base: &str) -> String {
    let mut n = 1;
    loop {
        let candidate = if n == 1 { base.to_string() } else { format!("{base} {n}") };
        if !saves.join(&candidate).exists() { return candidate; }
        n += 1;
    }
}

/// Copy a world to a new folder; returns the new folder name.
pub fn duplicate_world(game_dir: &Path, folder: &str) -> Result<String> {
    let src = world_dir(game_dir, folder)?;
    let saves = saves_dir(game_dir);
    let new = unique_folder(&saves, &format!("{folder} (copy)"));
    let dest = saves.join(&new);
    if let Err(err) = copy_all(&src, &dest) { let _ = std::fs::remove_dir_all(&dest); return Err(err); }
    let name = read_world(&src).map(|w| w.name).unwrap_or_else(|| folder.to_string());
    rename_world(game_dir, &new, &format!("{name} (copy)"))?;
    Ok(new)
}

// ---------- backups ----------

#[derive(Debug, Clone, Serialize)]
pub struct Backup {
    /// File name inside the world's backup folder.
    pub file: String,
    /// Unix milliseconds.
    pub created: i64,
    pub size: u64,
}

/// `<backups root>/<world folder>`. The root is `Paths::backups()/<instance id>`.
pub fn backup_dir(instance_backups: &Path, folder: &str) -> Result<PathBuf> {
    check_name(folder)?;
    Ok(instance_backups.join(folder))
}

fn zip_dir(src: &Path, prefix: &str, dest: &Path) -> Result<()> {
    use zip::write::SimpleFileOptions;
    let zerr = |e: zip::result::ZipError| Error::Archive { path: dest.into(), msg: e.to_string() };
    let f = std::fs::File::create(dest).at(dest)?;
    let mut z = zip::ZipWriter::new(std::io::BufWriter::new(f));
    let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut stack = vec![(src.to_path_buf(), prefix.to_string())];
    while let Some((dir, name)) = stack.pop() {
        z.add_directory(format!("{name}/"), opts).map_err(zerr)?;
        let mut entries: Vec<_> = std::fs::read_dir(&dir).at(&dir)?.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let file_name = e.file_name().to_string_lossy().into_owned();
            if file_name == "session.lock" { continue; }
            let Ok(m) = std::fs::symlink_metadata(e.path()) else { continue };
            let entry = format!("{name}/{file_name}");
            if m.is_dir() { stack.push((e.path(), entry)); }
            else if m.is_file() {
                let Ok(mut input) = std::fs::File::open(e.path()) else { continue };
                z.start_file(entry, opts.large_file(m.len() >= u32::MAX as u64)).map_err(zerr)?;
                std::io::copy(&mut input, &mut z).at(e.path())?;
            }
        }
    }
    z.finish().map_err(zerr)?.flush().at(dest)
}

/// Zip a world into its backup folder as `<timestamp>.zip`. Entries sit
/// under the world's folder name, so the zip can be unpacked into `saves/`.
pub fn backup_world(game_dir: &Path, instance_backups: &Path, folder: &str) -> Result<Backup> {
    let src = world_dir(game_dir, folder)?;
    let dir = backup_dir(instance_backups, folder)?;
    std::fs::create_dir_all(&dir).at(&dir)?;
    let stamp = chrono::Local::now().format("%Y-%m-%d %H.%M.%S").to_string();
    let mut file = format!("{stamp}.zip");
    let mut n = 2;
    while dir.join(&file).exists() { file = format!("{stamp} ({n}).zip"); n += 1; }
    let dest = dir.join(&file);
    let part = dir.join(format!("{file}.part"));
    if let Err(err) = zip_dir(&src, folder, &part) { let _ = std::fs::remove_file(&part); return Err(err); }
    std::fs::rename(&part, &dest).at(&dest)?;
    Ok(Backup { created: mtime_ms(&dest).unwrap_or_default(), size: std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0), file })
}

/// A world's backups, newest first.
pub fn list_backups(instance_backups: &Path, folder: &str) -> Result<Vec<Backup>> {
    let dir = backup_dir(instance_backups, folder)?;
    let Ok(rd) = std::fs::read_dir(&dir) else { return Ok(vec![]) };
    let mut v: Vec<Backup> = rd.flatten().filter_map(|e| {
        let file = e.file_name().to_string_lossy().into_owned();
        if !file.ends_with(".zip") { return None; }
        let m = e.metadata().ok()?;
        Some(Backup { created: mtime_ms(&e.path()).unwrap_or_default(), size: m.len(), file })
    }).collect();
    v.sort_by(|a, b| b.created.cmp(&a.created).then_with(|| b.file.cmp(&a.file)));
    Ok(v)
}

pub fn delete_backup(instance_backups: &Path, folder: &str, file: &str) -> Result<()> {
    check_name(file)?;
    let p = backup_dir(instance_backups, folder)?.join(file);
    crate::recycle::remove(&p)
}

/// Replace a world with one of its backups. The current world (if any) is
/// backed up first; that backup is returned.
pub fn restore_backup(game_dir: &Path, instance_backups: &Path, folder: &str, file: &str) -> Result<Option<Backup>> {
    check_name(file)?;
    let zip_path = backup_dir(instance_backups, folder)?.join(file);
    if !zip_path.is_file() { return Err(other("That backup doesn't exist any more.")); }
    let saves = saves_dir(game_dir);
    let target = saves.join(folder);
    let safety = if target.join("level.dat").is_file() { Some(backup_world(game_dir, instance_backups, folder)?) } else { None };

    std::fs::create_dir_all(&saves).at(&saves)?;
    let tmp = saves.join(format!(".restoring-{}", uuid::Uuid::new_v4().simple()));
    let result = (|| -> Result<()> {
        let zerr = |e: zip::result::ZipError| Error::Archive { path: zip_path.clone(), msg: e.to_string() };
        let mut z = zip::ZipArchive::new(std::fs::File::open(&zip_path).at(&zip_path)?).map_err(zerr)?;
        let names: Vec<PathBuf> = (0..z.len()).filter_map(|i| z.by_index(i).ok()?.enclosed_name()).collect();
        // Strip a single top-level folder unless level.dat sits at the root.
        let first = |p: &PathBuf| p.components().next().map(|c| c.as_os_str().to_owned());
        let strip = !names.iter().any(|n| n == Path::new("level.dat"))
            && names.first().and_then(first).is_some_and(|top| names.iter().all(|n| first(n).as_ref() == Some(&top) && n.components().count() >= 1));
        for i in 0..z.len() {
            let mut entry = z.by_index(i).map_err(zerr)?;
            let Some(name) = entry.enclosed_name() else { continue };
            let rel: PathBuf = if strip { name.components().skip(1).collect() } else { name };
            if rel.as_os_str().is_empty() { continue; }
            let out = tmp.join(&rel);
            if entry.is_dir() { std::fs::create_dir_all(&out).at(&out)?; continue; }
            crate::paths::ensure_parent(&out).at(&out)?;
            let mut f = std::fs::File::create(&out).at(&out)?;
            std::io::copy(&mut entry, &mut f).at(&out)?;
        }
        if !tmp.join("level.dat").is_file() { return Err(other("That backup doesn't contain a world.")); }
        remove_all(&target)?;
        std::fs::rename(&tmp, &target).at(&target)
    })();
    if result.is_err() { let _ = std::fs::remove_dir_all(&tmp); }
    result.map(|_| safety)
}

/// Back up every world; returns how many were backed up.
pub fn backup_all(game_dir: &Path, instance_backups: &Path) -> Result<usize> {
    let worlds = list_worlds(game_dir);
    for w in &worlds { backup_world(game_dir, instance_backups, &w.folder)?; }
    Ok(worlds.len())
}

// ---------- data packs ----------

#[derive(Debug, Clone, Serialize)]
pub struct DataPack {
    /// File (`.zip`) or folder name.
    pub name: String,
    /// In the instance's `datapacks/` folder, so it can be added to worlds.
    pub in_instance: bool,
    /// In this world's `datapacks/` folder.
    pub in_world: bool,
}

pub fn instance_datapacks_dir(game_dir: &Path) -> PathBuf { game_dir.join("datapacks") }

fn pack_names(dir: &Path) -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    rd.flatten().filter(|e| {
        let n = e.file_name().to_string_lossy().to_lowercase();
        !n.starts_with('.') && (e.path().is_dir() || n.ends_with(".zip"))
    }).map(|e| e.file_name().to_string_lossy().into_owned()).collect()
}

/// The instance's data packs and the world's, merged by name.
pub fn list_datapacks(game_dir: &Path, folder: &str) -> Result<Vec<DataPack>> {
    let world = world_dir(game_dir, folder)?.join("datapacks");
    let inst = pack_names(&instance_datapacks_dir(game_dir));
    let here = pack_names(&world);
    let mut v: Vec<DataPack> = inst.iter().map(|n| DataPack { name: n.clone(), in_instance: true, in_world: here.contains(n) }).collect();
    v.extend(here.iter().filter(|n| !inst.contains(n)).map(|n| DataPack { name: n.clone(), in_instance: false, in_world: true }));
    v.sort_by_key(|p| p.name.to_lowercase());
    Ok(v)
}

/// Copy a pack from the instance's `datapacks/` into the world, or remove it from the world.
pub fn set_datapack(game_dir: &Path, folder: &str, name: &str, enabled: bool) -> Result<()> {
    check_name(name)?;
    let dest = world_dir(game_dir, folder)?.join("datapacks").join(name);
    if enabled {
        let src = instance_datapacks_dir(game_dir).join(name);
        if !src.exists() { return Err(other(format!("{name} isn't in the instance's datapacks folder."))); }
        if dest.exists() { return Ok(()); }
        crate::paths::ensure_parent(&dest).at(&dest)?;
        if let Err(err) = copy_all(&src, &dest) { let _ = remove_all(&dest); return Err(err); }
        Ok(())
    } else {
        remove_all(&dest)
    }
}

/// The instance's copy of a data pack was replaced (an update): in every world
/// that had `old_name`, put `new_file` in its place as `new_name`. Returns how
/// many worlds changed. Best effort: a world that can't be changed is skipped.
pub fn replace_datapack_in_worlds(game_dir: &Path, old_name: &str, new_file: &Path, new_name: &str) -> usize {
    if check_name(old_name).is_err() || check_name(new_name).is_err() { return 0; }
    let Ok(rd) = std::fs::read_dir(saves_dir(game_dir)) else { return 0 };
    let mut n = 0;
    for w in rd.flatten() {
        let packs = w.path().join("datapacks");
        let old = packs.join(old_name);
        if std::fs::symlink_metadata(&old).is_err() { continue; }
        let new = packs.join(new_name);
        if old != new && new.exists() { let _ = remove_all(&old); n += 1; continue; }
        // Copy next to it first, so a failed copy leaves the old pack.
        let tmp = packs.join(format!(".{new_name}.part"));
        if copy_all(new_file, &tmp).is_err() { let _ = remove_all(&tmp); continue; }
        if remove_all(&old).is_err() { let _ = remove_all(&tmp); continue; }
        if std::fs::rename(&tmp, &new).is_ok() { n += 1; } else { let _ = remove_all(&tmp); }
    }
    n
}

// ---------- servers ----------

#[derive(Debug, Clone, Serialize)]
pub struct Server {
    pub name: String,
    pub ip: String,
    /// Base64 PNG the game saved from the server's last ping.
    pub icon: Option<String>,
    /// None: ask; true: always download the server's resource pack; false: never.
    pub accept_textures: Option<bool>,
}

pub fn servers_file(game_dir: &Path) -> PathBuf { game_dir.join("servers.dat") }

fn load_servers_nbt(game_dir: &Path) -> Result<NbtFile> {
    let p = servers_file(game_dir);
    if !p.exists() {
        let mut root = Compound::new();
        root.insert("servers", Tag::List(10, vec![]));
        return Ok(NbtFile { name: String::new(), root: Tag::Compound(root), gzip: false });
    }
    NbtFile::read(&p)
}

fn server_list(f: &mut NbtFile) -> Result<&mut Vec<Tag>> {
    let root = f.root.as_compound_mut().ok_or_else(|| other("servers.dat is damaged."))?;
    if !matches!(root.get("servers"), Some(Tag::List(10, _)) | Some(Tag::List(0, _))) { root.insert("servers", Tag::List(10, vec![])); }
    match root.get_mut("servers") {
        Some(Tag::List(t, v)) => { *t = 10; Ok(v) }
        _ => unreachable!(),
    }
}

fn to_server(t: &Tag) -> Option<Server> {
    let c = t.as_compound()?;
    Some(Server {
        name: c.str("name").unwrap_or("Minecraft Server").to_string(),
        ip: c.str("ip").unwrap_or_default().to_string(),
        icon: c.str("icon").filter(|s| !s.is_empty()).map(String::from),
        accept_textures: c.int("acceptTextures").map(|v| v != 0),
    })
}

pub fn read_servers(game_dir: &Path) -> Result<Vec<Server>> {
    let mut f = load_servers_nbt(game_dir)?;
    Ok(server_list(&mut f)?.iter().filter_map(to_server).collect())
}

/// A change to the server list. Edits name the server by index *and* its
/// current address, so a list that changed underneath is caught.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
pub enum ServerEdit {
    Add { name: String, ip: String },
    Edit { index: usize, ip: String, new_name: String, new_ip: String },
    Remove { index: usize, ip: String },
    /// Move by `by` places (-1 up, 1 down).
    Move { index: usize, ip: String, by: i32 },
}

fn clean(name: &str, ip: &str) -> Result<(String, String)> {
    let ip = ip.trim();
    if ip.is_empty() { return Err(other("Enter the server's address.")); }
    if ip.contains(char::is_whitespace) { return Err(other("A server address can't contain spaces.")); }
    let name = name.trim();
    Ok((if name.is_empty() { "Minecraft Server".into() } else { name.into() }, ip.into()))
}

/// Apply an edit to servers.dat (unknown tags are kept) and return the new list.
pub fn edit_servers(game_dir: &Path, edit: ServerEdit) -> Result<Vec<Server>> {
    let mut f = load_servers_nbt(game_dir)?;
    let list = server_list(&mut f)?;
    let check = |list: &Vec<Tag>, index: usize, ip: &str| -> Result<()> {
        match list.get(index).and_then(to_server) {
            Some(s) if s.ip == ip => Ok(()),
            _ => Err(other("The server list changed in the meantime. Try again.")),
        }
    };
    match edit {
        ServerEdit::Add { name, ip } => {
            let (name, ip) = clean(&name, &ip)?;
            let mut c = Compound::new();
            c.insert("name", Tag::String(name));
            c.insert("ip", Tag::String(ip));
            list.push(Tag::Compound(c));
        }
        ServerEdit::Edit { index, ip, new_name, new_ip } => {
            check(list, index, &ip)?;
            let (name, new_ip) = clean(&new_name, &new_ip)?;
            let c = list[index].as_compound_mut().unwrap();
            c.insert("name", Tag::String(name));
            if new_ip != ip {
                c.insert("ip", Tag::String(new_ip));
                c.remove("icon"); // it belonged to the old address
            }
        }
        ServerEdit::Remove { index, ip } => { check(list, index, &ip)?; list.remove(index); }
        ServerEdit::Move { index, ip, by } => {
            check(list, index, &ip)?;
            let to = (index as i64 + by as i64).clamp(0, list.len() as i64 - 1) as usize;
            let t = list.remove(index);
            list.insert(to, t);
        }
    }
    std::fs::create_dir_all(game_dir).at(game_dir)?;
    f.write(&servers_file(game_dir))?;
    read_servers(game_dir)
}

// ---------- screenshots ----------

#[derive(Debug, Clone, Serialize)]
pub struct Screenshot {
    pub name: String,
    /// Absolute path.
    pub path: String,
    /// Unix milliseconds.
    pub modified: i64,
    pub size: u64,
}

pub fn screenshots_dir(game_dir: &Path) -> PathBuf { game_dir.join("screenshots") }

/// `screenshots/*.png`, newest first.
pub fn list_screenshots(game_dir: &Path) -> Vec<Screenshot> {
    let Ok(rd) = std::fs::read_dir(screenshots_dir(game_dir)) else { return vec![] };
    let mut v: Vec<Screenshot> = rd.flatten().filter_map(|e| {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.to_lowercase().ends_with(".png") || name.starts_with('.') { return None; }
        let m = e.metadata().ok()?;
        if !m.is_file() { return None; }
        Some(Screenshot { path: e.path().display().to_string(), modified: mtime_ms(&e.path()).unwrap_or_default(), size: m.len(), name })
    }).collect();
    v.sort_by(|a, b| b.modified.cmp(&a.modified).then_with(|| b.name.cmp(&a.name)));
    v
}

pub fn screenshot_path(game_dir: &Path, name: &str) -> Result<PathBuf> {
    check_name(name)?;
    if !name.to_lowercase().ends_with(".png") { return Err(other("Only PNG screenshots can be opened.")); }
    let p = screenshots_dir(game_dir).join(name);
    if !p.is_file() { return Err(other("That screenshot doesn't exist any more.")); }
    Ok(p)
}

pub fn delete_screenshot(game_dir: &Path, name: &str) -> Result<()> {
    let p = screenshot_path(game_dir, name)?;
    crate::recycle::remove(&p)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_world(game: &Path, folder: &str, name: &str, last: i64) {
        let dir = saves_dir(game).join(folder);
        std::fs::create_dir_all(dir.join("region")).unwrap();
        std::fs::write(dir.join("region/r.0.0.mca"), vec![7u8; 5000]).unwrap();
        std::fs::write(dir.join("session.lock"), b"x").unwrap();
        let mut data = Compound::new();
        data.insert("LevelName", Tag::String(name.into()));
        data.insert("LastPlayed", Tag::Long(last));
        data.insert("GameType", Tag::Int(1));
        data.insert("SomethingUnknown", Tag::IntArray(vec![1, 2, 3]));
        let mut root = Compound::new();
        root.insert("Data", Tag::Compound(data));
        NbtFile { name: String::new(), root: Tag::Compound(root), gzip: true }.write(&dir.join("level.dat")).unwrap();
    }

    #[test]
    fn names() {
        for ok in ["New World", "World (2)", "pack.zip", "..dots"] { assert!(check_name(ok).is_ok(), "{ok}"); }
        for bad in ["", ".", "..", "a/b", "a\\b", "../x", "/abs", "C:", "C:x"] { assert!(check_name(bad).is_err(), "{bad}"); }
    }

    #[test]
    fn list_rename_duplicate() {
        let t = tempfile::tempdir().unwrap();
        let game = t.path();
        make_world(game, "Old", "Old one", 1000);
        make_world(game, "New", "New one", 2000);
        let w = list_worlds(game);
        assert_eq!(w.iter().map(|w| w.folder.as_str()).collect::<Vec<_>>(), ["New", "Old"]);
        assert_eq!(w[0].game_mode, "creative");
        assert!(w[0].size >= 5000);

        rename_world(game, "Old", "Renamed").unwrap();
        let f = NbtFile::read(&saves_dir(game).join("Old/level.dat")).unwrap();
        assert!(f.gzip);
        let data = level_data(&f).unwrap();
        assert_eq!(data.str("LevelName"), Some("Renamed"));
        assert_eq!(data.get("SomethingUnknown"), Some(&Tag::IntArray(vec![1, 2, 3])));

        let copy = duplicate_world(game, "Old").unwrap();
        assert_eq!(copy, "Old (copy)");
        assert!(!saves_dir(game).join(&copy).join("session.lock").exists());
        assert_eq!(duplicate_world(game, "Old").unwrap(), "Old (copy) 2");
        assert!(rename_world(game, "../Old", "x").is_err());
    }

    #[test]
    fn backup_and_restore() {
        let t = tempfile::tempdir().unwrap();
        let game = t.path().join("game");
        let backups = t.path().join("backups/inst");
        make_world(&game, "W", "My world", 1);
        let b = backup_world(&game, &backups, "W").unwrap();
        assert!(backups.join("W").join(&b.file).is_file());

        // Change the world, then restore the backup.
        let region = saves_dir(&game).join("W/region/r.0.0.mca");
        std::fs::write(&region, b"changed").unwrap();
        std::fs::write(saves_dir(&game).join("W/extra.txt"), b"new").unwrap();
        let safety = restore_backup(&game, &backups, "W", &b.file).unwrap().expect("current world backed up first");
        assert_ne!(safety.file, b.file);
        assert_eq!(std::fs::read(&region).unwrap(), vec![7u8; 5000]);
        assert!(!saves_dir(&game).join("W/extra.txt").exists());
        assert_eq!(list_worlds(&game)[0].name, "My world");
        assert_eq!(list_backups(&backups, "W").unwrap().len(), 2);

        // Restoring works when the world was deleted too.
        delete_world(&game, "W").unwrap();
        assert!(restore_backup(&game, &backups, "W", &b.file).unwrap().is_none());
        assert!(saves_dir(&game).join("W/level.dat").is_file());

        delete_backup(&backups, "W", &b.file).unwrap();
        assert_eq!(list_backups(&backups, "W").unwrap().len(), 1);
        assert!(restore_backup(&game, &backups, "W", "../../x.zip").is_err());
        assert!(backup_world(&game, &backups, "..").is_err());
    }

    #[test]
    fn datapacks() {
        let t = tempfile::tempdir().unwrap();
        let game = t.path();
        make_world(game, "W", "W", 1);
        let inst = instance_datapacks_dir(game);
        std::fs::create_dir_all(inst.join("folder-pack/data")).unwrap();
        std::fs::write(inst.join("folder-pack/pack.mcmeta"), b"{}").unwrap();
        std::fs::write(inst.join("zip-pack.zip"), b"PK").unwrap();
        std::fs::create_dir_all(saves_dir(game).join("W/datapacks/world-only")).unwrap();

        set_datapack(game, "W", "folder-pack", true).unwrap();
        assert!(saves_dir(game).join("W/datapacks/folder-pack/pack.mcmeta").is_file());
        let packs = list_datapacks(game, "W").unwrap();
        let get = |n: &str| packs.iter().find(|p| p.name == n).unwrap().clone();
        assert!(get("folder-pack").in_world && get("folder-pack").in_instance);
        assert!(!get("zip-pack.zip").in_world);
        assert!(!get("world-only").in_instance && get("world-only").in_world);

        set_datapack(game, "W", "world-only", false).unwrap();
        set_datapack(game, "W", "folder-pack", false).unwrap();
        assert!(list_datapacks(game, "W").unwrap().iter().all(|p| !p.in_world));
        assert!(set_datapack(game, "W", "../../x", true).is_err());
    }

    #[test]
    fn updated_datapacks_reach_worlds() {
        let dir = tempfile::tempdir().unwrap();
        let game = dir.path();
        make_world(game, "A", "A", 1);
        make_world(game, "B", "B", 2);
        std::fs::create_dir_all(game.join("saves/A/datapacks")).unwrap();
        std::fs::write(game.join("saves/A/datapacks/terralith-1.zip"), b"old").unwrap();
        std::fs::create_dir_all(game.join("datapacks")).unwrap();
        std::fs::write(game.join("datapacks/terralith-2.zip"), b"new").unwrap();
        let n = replace_datapack_in_worlds(game, "terralith-1.zip", &game.join("datapacks/terralith-2.zip"), "terralith-2.zip");
        assert_eq!(n, 1);
        assert!(!game.join("saves/A/datapacks/terralith-1.zip").exists());
        assert_eq!(std::fs::read(game.join("saves/A/datapacks/terralith-2.zip")).unwrap(), b"new");
        // A world without the pack doesn't get it.
        assert!(!game.join("saves/B/datapacks/terralith-2.zip").exists());
    }

    #[test]
    fn servers_edit_keeps_unknown_tags() {
        let t = tempfile::tempdir().unwrap();
        let game = t.path();
        // A servers.dat the game wrote, with tags we don't model.
        let mut s1 = Compound::new();
        s1.insert("hidden", Tag::Byte(0));
        s1.insert("ip", Tag::String("mc.example.com".into()));
        s1.insert("icon", Tag::String("iVBORw0KGgo=".into()));
        s1.insert("name", Tag::String("Example".into()));
        s1.insert("acceptTextures", Tag::Byte(1));
        let mut root = Compound::new();
        root.insert("servers", Tag::List(10, vec![Tag::Compound(s1)]));
        root.insert("futureThing", Tag::LongArray(vec![42]));
        let original = NbtFile { name: String::new(), root: Tag::Compound(root), gzip: false };
        original.write(&servers_file(game)).unwrap();
        assert_eq!(std::fs::read(servers_file(game)).unwrap(), original.to_bytes().unwrap());

        let list = read_servers(game).unwrap();
        assert_eq!(list[0].name, "Example");
        assert_eq!(list[0].accept_textures, Some(true));
        assert!(list[0].icon.is_some());

        let list = edit_servers(game, ServerEdit::Add { name: " Local ".into(), ip: "localhost:25566".into() }).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[1].name, "Local");
        let list = edit_servers(game, ServerEdit::Move { index: 1, ip: "localhost:25566".into(), by: -1 }).unwrap();
        assert_eq!(list[0].ip, "localhost:25566");
        let list = edit_servers(game, ServerEdit::Edit { index: 1, ip: "mc.example.com".into(), new_name: "Renamed".into(), new_ip: "mc.example.com".into() }).unwrap();
        assert_eq!(list[1].name, "Renamed");
        assert!(list[1].icon.is_some(), "same address keeps the icon");
        assert!(edit_servers(game, ServerEdit::Remove { index: 0, ip: "wrong".into() }).is_err());

        let f = NbtFile::read(&servers_file(game)).unwrap();
        assert!(!f.gzip);
        let root = f.root.as_compound().unwrap();
        assert_eq!(root.get("futureThing"), Some(&Tag::LongArray(vec![42])));
        let Some(Tag::List(10, l)) = root.get("servers") else { panic!() };
        let s = l[1].as_compound().unwrap();
        assert_eq!(s.get("hidden"), Some(&Tag::Byte(0)));
        assert_eq!(s.get("acceptTextures"), Some(&Tag::Byte(1)));
        // Key order is kept.
        assert_eq!(s.0.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), ["hidden", "ip", "icon", "name", "acceptTextures"]);

        let list = edit_servers(game, ServerEdit::Remove { index: 0, ip: "localhost:25566".into() }).unwrap();
        assert_eq!(list.len(), 1);
    }

    #[test]
    fn screenshots() {
        let t = tempfile::tempdir().unwrap();
        let dir = screenshots_dir(t.path());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.png"), b"x").unwrap();
        std::fs::write(dir.join("notes.txt"), b"x").unwrap();
        assert_eq!(list_screenshots(t.path()).len(), 1);
        assert!(screenshot_path(t.path(), "../a.png").is_err());
        delete_screenshot(t.path(), "a.png").unwrap();
        assert!(list_screenshots(t.path()).is_empty());
    }
}
