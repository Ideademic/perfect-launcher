//! Skins and capes for a signed-in account: live profile, skin library, uploads, capes.
//! Textures reach the UI as data: URLs (fetched here, never from JS).

use crate::{authenticator, store, AppState, Res};
use launcher_core::auth::{Account, Skin};
use launcher_core::http::Http;
use launcher_core::skins::{self, LibrarySkin, McProfile, SkinLibrary, Variant};
use serde::Serialize;
use std::future::Future;
use std::sync::Arc;
use tauri::State;

#[derive(Serialize)]
pub struct LibraryItem {
    id: String,
    name: String,
    variant: Variant,
    added: chrono::DateTime<chrono::Utc>,
    /// The PNG as a data: URL.
    data: String,
}

#[derive(Serialize)]
pub struct CurrentSkin {
    /// The texture as a data: URL; None if it couldn't be downloaded.
    data: Option<String>,
    variant: Variant,
    /// Set for one of Minecraft's default skins (e.g. "STEVE").
    alias: Option<String>,
}

#[derive(Serialize)]
pub struct CapeItem {
    id: String,
    alias: Option<String>,
    active: bool,
    data: Option<String>,
}

/// What the Skins view shows: the live profile plus the local library.
#[derive(Serialize)]
pub struct SkinView {
    uuid: String,
    name: String,
    skin: Option<CurrentSkin>,
    capes: Vec<CapeItem>,
    /// Library id of the current skin.
    current: Option<String>,
    library: Vec<LibraryItem>,
}

#[derive(Serialize)]
pub struct SkinFile {
    /// File name without ".png", as a default library name.
    name: String,
    data: String,
}

fn item(paths: &launcher_core::paths::Paths, s: &LibrarySkin) -> Option<LibraryItem> {
    let bytes = std::fs::read(SkinLibrary::file(paths, &s.id).ok()?).ok()?;
    Some(LibraryItem { id: s.id.clone(), name: s.name.clone(), variant: s.variant, added: s.added, data: skins::data_url(&bytes) })
}

fn library_items(state: &AppState, lib: &SkinLibrary) -> Vec<LibraryItem> {
    lib.skins.iter().filter_map(|s| item(&state.paths, s)).collect()
}

/// The account with a usable Minecraft token (refreshed when old, or always with `force`).
async fn account(state: &AppState, uuid: &str, force: bool) -> Res<Account> {
    let mut account = store::load_secret(uuid)?;
    if force || account.needs_refresh() {
        account = authenticator(state)?.refresh(&account).await.map_err(|e| e.to_string())?;
        store::save_secret(&account)?;
        let mut list = store::AccountList::load(&state.paths);
        list.upsert(&account);
        let _ = list.save(&state.paths);
    }
    Ok(account)
}

/// Run one services call with the account's token; on 401 refresh the token and retry once.
/// The account summary (and its head avatar) then follows the returned profile.
async fn call<F, Fut>(state: &AppState, uuid: &str, f: F) -> Res<McProfile>
where F: Fn(Http, String) -> Fut, Fut: Future<Output = launcher_core::Result<McProfile>> {
    let acct = account(state, uuid, false).await?;
    let result = match f(state.http.clone(), acct.mc_token.clone()).await {
        Err(err) if skins::is_unauthorized(&err) => {
            let acct = account(state, uuid, true).await?;
            f(state.http.clone(), acct.mc_token.clone()).await
        }
        r => r,
    };
    let profile = result.map_err(|err| {
        if skins::is_unauthorized(&err) { "This account needs to sign in again.".to_string() } else { err.to_string() }
    })?;
    sync_account(state, uuid, &profile);
    Ok(profile)
}

/// Keep the stored account (keychain + accounts.json) in step with the profile.
fn sync_account(state: &AppState, uuid: &str, p: &McProfile) {
    let Ok(mut acct) = store::load_secret(uuid) else { return };
    acct.profile.name = p.name.clone();
    acct.profile.skins = p.skins.iter().map(|s| Skin { id: s.id.clone(), state: s.state.clone(), url: s.url.clone(), variant: s.variant.clone() }).collect();
    let _ = store::save_secret(&acct);
    let mut list = store::AccountList::load(&state.paths);
    list.upsert(&acct);
    let _ = list.save(&state.paths);
}

/// Build the view. `applied` is the library skin just uploaded, linked to the new texture.
/// A current skin that isn't in the library yet (changed elsewhere) is added to it.
async fn view(state: &AppState, uuid: &str, p: McProfile, applied: Option<&str>) -> Res<SkinView> {
    let mut lib = SkinLibrary::load(&state.paths);
    let mut current = None;
    let skin = match p.active_skin() {
        None => None,
        Some(s) => {
            let variant = Variant::parse(s.variant.as_deref().unwrap_or("classic"));
            let key = skins::texture_key(&s.url);
            let bytes = skins::texture(&state.http, &state.paths, &s.url).await.ok();
            if let (Some(id), Some(k)) = (applied, &key) { lib.note_texture(id, k); }
            let sha = bytes.as_deref().map(skins::sha1_hex);
            current = lib.current(key.as_deref(), sha.as_deref()).map(|e| e.id.clone());
            // Default skins (with an alias) aren't worth keeping.
            if current.is_none() && s.alias.is_none() {
                if let Some(b) = bytes.as_deref().filter(|b| skins::validate_skin(b).is_ok()) {
                    let name = format!("Skin from {}", chrono::Local::now().format("%b %-d, %Y"));
                    if let Ok((entry, _)) = lib.add(&state.paths, b, &name, variant) {
                        if let Some(k) = &key { lib.note_texture(&entry.id, k); }
                        current = Some(entry.id);
                    }
                }
            }
            let _ = lib.save(&state.paths);
            Some(CurrentSkin { data: bytes.as_deref().map(skins::data_url), variant, alias: s.alias.clone() })
        }
    };
    let mut capes = Vec::new();
    for c in &p.capes {
        let data = skins::texture(&state.http, &state.paths, &c.url).await.ok().map(|b| skins::data_url(&b));
        capes.push(CapeItem { id: c.id.clone(), alias: c.alias.clone(), active: c.state == "ACTIVE", data });
    }
    Ok(SkinView { uuid: uuid.to_string(), name: p.name, skin, capes, current, library: library_items(state, &lib) })
}

/// Check the live profile first, so a change never starts from stale state or a dead token.
async fn live(state: &AppState, uuid: &str) -> Res<()> {
    call(state, uuid, |http, token| async move { skins::profile(&http, &token).await }).await.map(|_| ())
}

#[tauri::command]
pub async fn skin_profile(s: State<'_, Arc<AppState>>, uuid: String) -> Res<SkinView> {
    let p = call(&s, &uuid, |http, token| async move { skins::profile(&http, &token).await }).await?;
    view(&s, &uuid, p, None).await
}

#[tauri::command]
pub fn skin_library(s: State<'_, Arc<AppState>>) -> Vec<LibraryItem> {
    library_items(&s, &SkinLibrary::load(&s.paths))
}

/// Read and validate a skin PNG the user picked, for previewing.
#[tauri::command]
pub fn read_skin_file(path: String) -> Res<SkinFile> {
    let path = std::path::PathBuf::from(path);
    let bytes = std::fs::read(&path).map_err(|_| "That file couldn't be opened.".to_string())?;
    skins::validate_skin(&bytes).map_err(|e| e.to_string())?;
    let name = path.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "Skin".into());
    Ok(SkinFile { name, data: skins::data_url(&bytes) })
}

/// Save a skin file into the library without applying it.
#[tauri::command]
pub fn add_library_skin(s: State<'_, Arc<AppState>>, path: String, name: String, variant: Variant) -> Res<Vec<LibraryItem>> {
    let bytes = std::fs::read(&path).map_err(|_| "That file couldn't be opened.".to_string())?;
    let mut lib = SkinLibrary::load(&s.paths);
    lib.add(&s.paths, &bytes, &name, variant).map_err(|e| e.to_string())?;
    lib.save(&s.paths).map_err(|e| e.to_string())?;
    Ok(library_items(&s, &lib))
}

async fn upload(state: &AppState, uuid: &str, id: &str, variant: Variant) -> Res<SkinView> {
    live(state, uuid).await?;
    let mut lib = SkinLibrary::load(&state.paths);
    let png = lib.read(&state.paths, id).map_err(|e| e.to_string())?;
    lib.set_variant(id, variant).map_err(|e| e.to_string())?;
    lib.save(&state.paths).map_err(|e| e.to_string())?;
    let p = call(state, uuid, |http, token| {
        let png = png.clone();
        async move { skins::upload_skin(&http, &token, png, variant).await }
    }).await?;
    view(state, uuid, p, Some(id)).await
}

/// Add a skin file to the library and make it the account's skin.
#[tauri::command]
pub async fn apply_skin_file(s: State<'_, Arc<AppState>>, uuid: String, path: String, name: String, variant: Variant) -> Res<SkinView> {
    let bytes = std::fs::read(&path).map_err(|_| "That file couldn't be opened.".to_string())?;
    let mut lib = SkinLibrary::load(&s.paths);
    let (entry, _) = lib.add(&s.paths, &bytes, &name, variant).map_err(|e| e.to_string())?;
    lib.save(&s.paths).map_err(|e| e.to_string())?;
    upload(&s, &uuid, &entry.id, variant).await
}

#[tauri::command]
pub async fn apply_library_skin(s: State<'_, Arc<AppState>>, uuid: String, id: String, variant: Variant) -> Res<SkinView> {
    upload(&s, &uuid, &id, variant).await
}

#[tauri::command]
pub fn rename_library_skin(s: State<'_, Arc<AppState>>, id: String, name: String) -> Res<Vec<LibraryItem>> {
    let mut lib = SkinLibrary::load(&s.paths);
    lib.rename(&id, &name).map_err(|e| e.to_string())?;
    lib.save(&s.paths).map_err(|e| e.to_string())?;
    Ok(library_items(&s, &lib))
}

#[tauri::command]
pub fn delete_library_skin(s: State<'_, Arc<AppState>>, id: String) -> Res<Vec<LibraryItem>> {
    let mut lib = SkinLibrary::load(&s.paths);
    lib.remove(&s.paths, &id).map_err(|e| e.to_string())?;
    lib.save(&s.paths).map_err(|e| e.to_string())?;
    Ok(library_items(&s, &lib))
}

#[tauri::command]
pub async fn reset_skin(s: State<'_, Arc<AppState>>, uuid: String) -> Res<SkinView> {
    live(&s, &uuid).await?;
    let p = call(&s, &uuid, |http, token| async move { skins::reset_skin(&http, &token).await }).await?;
    view(&s, &uuid, p, None).await
}

/// Show cape `cape`, or hide the cape when it's null.
#[tauri::command]
pub async fn set_cape(s: State<'_, Arc<AppState>>, uuid: String, cape: Option<String>) -> Res<SkinView> {
    live(&s, &uuid).await?;
    let p = call(&s, &uuid, |http, token| {
        let cape = cape.clone();
        async move { skins::set_cape(&http, &token, cape.as_deref()).await }
    }).await?;
    view(&s, &uuid, p, None).await
}
