//! Commands for the instance's Worlds and Screenshots tabs: worlds and their
//! backups and data packs, the server list, and screenshots.

use crate::{AppState, Res};
use launcher_core::instance::Instance;
use launcher_core::worlds::{self, Backup, DataPack, Screenshot, Server, ServerEdit, World};
use std::path::PathBuf;
use std::sync::Arc;
use tauri::State;

fn e<E: std::fmt::Display>(err: E) -> String { err.to_string() }

/// The instance's game folder and its world backups root.
fn dirs(s: &AppState, id: &str) -> Res<(PathBuf, PathBuf)> {
    worlds::check_name(id).map_err(|_| "Invalid instance.".to_string())?;
    let inst = Instance::load(&s.paths, id).map_err(e)?;
    Ok((inst.game_dir(&s.paths), s.paths.backups().join(id)))
}

/// Files the game holds open can't be changed safely while it runs.
fn not_running(s: &AppState, id: &str, what: &str) -> Res<()> {
    if s.running.lock().unwrap().contains_key(id) {
        return Err(format!("Quit Minecraft first: {what} while the game is running could lose your changes or damage the world."));
    }
    Ok(())
}

/// Run file work off the async runtime.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Res<T> + Send + 'static) -> Res<T> {
    tokio::task::spawn_blocking(f).await.map_err(e)?
}

// ---------- worlds ----------

#[tauri::command]
pub async fn list_worlds(s: State<'_, Arc<AppState>>, id: String) -> Res<Vec<World>> {
    let (game, _) = dirs(&s, &id)?;
    blocking(move || Ok(worlds::list_worlds(&game))).await
}

#[tauri::command]
pub fn world_folder(s: State<'_, Arc<AppState>>, id: String, world: String) -> Res<String> {
    let (game, _) = dirs(&s, &id)?;
    worlds::check_name(&world).map_err(e)?;
    Ok(worlds::saves_dir(&game).join(world).display().to_string())
}

#[tauri::command]
pub async fn world_backup(s: State<'_, Arc<AppState>>, id: String, world: String) -> Res<Backup> {
    let (game, backups) = dirs(&s, &id)?;
    blocking(move || worlds::backup_world(&game, &backups, &world).map_err(e)).await
}

/// Back up every world of the instance; returns how many.
#[tauri::command]
pub async fn world_backup_all(s: State<'_, Arc<AppState>>, id: String) -> Res<usize> {
    let (game, backups) = dirs(&s, &id)?;
    blocking(move || worlds::backup_all(&game, &backups).map_err(e)).await
}

#[tauri::command]
pub fn world_backups(s: State<'_, Arc<AppState>>, id: String, world: String) -> Res<Vec<Backup>> {
    let (_, backups) = dirs(&s, &id)?;
    worlds::list_backups(&backups, &world).map_err(e)
}

/// Replace the world with a backup, backing up the current world first (returned).
#[tauri::command]
pub async fn world_restore(s: State<'_, Arc<AppState>>, id: String, world: String, file: String) -> Res<Option<Backup>> {
    not_running(&s, &id, "restoring a world")?;
    let (game, backups) = dirs(&s, &id)?;
    blocking(move || worlds::restore_backup(&game, &backups, &world, &file).map_err(e)).await
}

#[tauri::command]
pub fn world_delete_backup(s: State<'_, Arc<AppState>>, id: String, world: String, file: String) -> Res<()> {
    let (_, backups) = dirs(&s, &id)?;
    worlds::delete_backup(&backups, &world, &file).map_err(e)
}

#[tauri::command]
pub async fn world_duplicate(s: State<'_, Arc<AppState>>, id: String, world: String) -> Res<String> {
    not_running(&s, &id, "copying a world")?;
    let (game, _) = dirs(&s, &id)?;
    blocking(move || worlds::duplicate_world(&game, &world).map_err(e)).await
}

#[tauri::command]
pub fn world_rename(s: State<'_, Arc<AppState>>, id: String, world: String, name: String) -> Res<()> {
    not_running(&s, &id, "renaming a world")?;
    let (game, _) = dirs(&s, &id)?;
    worlds::rename_world(&game, &world, &name).map_err(e)
}

#[tauri::command]
pub async fn world_delete(s: State<'_, Arc<AppState>>, id: String, world: String) -> Res<()> {
    not_running(&s, &id, "deleting a world")?;
    let (game, _) = dirs(&s, &id)?;
    blocking(move || worlds::delete_world(&game, &world).map_err(e)).await
}

#[tauri::command]
pub fn world_datapacks(s: State<'_, Arc<AppState>>, id: String, world: String) -> Res<Vec<DataPack>> {
    let (game, _) = dirs(&s, &id)?;
    worlds::list_datapacks(&game, &world).map_err(e)
}

/// Copy a data pack from the instance's datapacks folder into the world, or remove it from the world.
#[tauri::command]
pub async fn world_set_datapack(s: State<'_, Arc<AppState>>, id: String, world: String, name: String, enabled: bool) -> Res<()> {
    not_running(&s, &id, "changing a world's data packs")?;
    let (game, _) = dirs(&s, &id)?;
    blocking(move || worlds::set_datapack(&game, &world, &name, enabled).map_err(e)).await
}

/// The instance's `datapacks/` folder (created if missing), for "Open folder".
#[tauri::command]
pub fn instance_datapacks_folder(s: State<'_, Arc<AppState>>, id: String) -> Res<String> {
    let (game, _) = dirs(&s, &id)?;
    let dir = worlds::instance_datapacks_dir(&game);
    std::fs::create_dir_all(&dir).map_err(|err| format!("Couldn't create the datapacks folder: {err}"))?;
    Ok(dir.display().to_string())
}

// ---------- servers ----------

#[tauri::command]
pub fn list_servers(s: State<'_, Arc<AppState>>, id: String) -> Res<Vec<Server>> {
    let (game, _) = dirs(&s, &id)?;
    worlds::read_servers(&game).map_err(e)
}

/// Add, edit, remove or move a server; returns the new list.
#[tauri::command]
pub fn edit_servers(s: State<'_, Arc<AppState>>, id: String, edit: ServerEdit) -> Res<Vec<Server>> {
    not_running(&s, &id, "changing the server list")?;
    let (game, _) = dirs(&s, &id)?;
    worlds::edit_servers(&game, edit).map_err(e)
}

// ---------- screenshots ----------

#[tauri::command]
pub async fn list_screenshots(s: State<'_, Arc<AppState>>, id: String) -> Res<Vec<Screenshot>> {
    let (game, _) = dirs(&s, &id)?;
    blocking(move || Ok(worlds::list_screenshots(&game))).await
}

#[tauri::command]
pub fn delete_screenshot(s: State<'_, Arc<AppState>>, id: String, name: String) -> Res<()> {
    let (game, _) = dirs(&s, &id)?;
    worlds::delete_screenshot(&game, &name).map_err(e)
}

/// The PNG's bytes (for copying it to the clipboard).
#[tauri::command]
pub async fn screenshot_bytes(s: State<'_, Arc<AppState>>, id: String, name: String) -> Res<tauri::ipc::Response> {
    let (game, _) = dirs(&s, &id)?;
    let p = worlds::screenshot_path(&game, &name).map_err(e)?;
    let bytes = tokio::fs::read(&p).await.map_err(|err| format!("Couldn't read the screenshot: {err}"))?;
    Ok(tauri::ipc::Response::new(bytes))
}
