//! Perfect Source Tool: a window (Settings → Advanced) for making and
//! updating custom sources on GitHub without writing JSON. The engine is
//! `launcher_core::content::custom::{github, publish, fileinfo}`.
//!
//! The GitHub token is kept in the OS keychain (its own entry, never in
//! settings.json) and only sent to api.github.com and uploads.github.com.
//! The repositories opened recently are remembered in `<data>/source-tool.json`.

use crate::{e, AppState, Res};
use base64::Engine as _;
use launcher_core::content::custom::fileinfo::{self, FileInfo};
use launcher_core::content::custom::format::Problem;
use launcher_core::content::custom::github::{self, GhAsset, GhCommit, GhRelease, GhRepo, GitHub};
use launcher_core::content::custom::publish::{self, Edit, IconChange, MetaDoc, Preview, Session};
use launcher_core::install;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};

const LABEL: &str = "source-tool";
const KEYCHAIN_SERVICE: &str = "Perfect Launcher";
const TOKEN_ENTRY: &str = "source-tool:github-token";

/// The tool's state: the token (read from the keychain once) and the open source.
#[derive(Default)]
pub struct ToolState {
    token: Mutex<Option<Option<String>>>,
    login: Mutex<Option<String>>,
    open: tokio::sync::Mutex<Option<Open>>,
}

struct Open { session: Session, files_repo: String }

fn entry() -> Res<keyring::Entry> { keyring::Entry::new(KEYCHAIN_SERVICE, TOKEN_ENTRY).map_err(e) }

impl ToolState {
    fn token(&self) -> Option<String> {
        self.token.lock().unwrap().get_or_insert_with(|| entry().ok()?.get_password().ok().filter(|t| !t.is_empty())).clone()
    }
    fn github(&self, s: &AppState) -> Res<GitHub> {
        let t = self.token().ok_or("Paste a GitHub token first.")?;
        Ok(GitHub::new(&s.http, &t))
    }
}

/// Open the tool's window, or bring it forward when it's open.
#[tauri::command]
pub async fn open_source_tool(app: AppHandle) -> Res<()> {
    if let Some(w) = app.get_webview_window(LABEL) {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return Ok(());
    }
    WebviewWindowBuilder::new(&app, LABEL, WebviewUrl::App("source-tool.html".into()))
        .title("Perfect Source Tool")
        .inner_size(1180.0, 780.0)
        .min_inner_size(880.0, 600.0)
        .build()
        .map_err(|err| format!("Couldn't open Perfect Source Tool: {err}"))?;
    Ok(())
}

/// The account a token belongs to. `scopes` is None for fine-grained tokens.
#[derive(Serialize)]
pub struct ToolAccount { login: String, name: Option<String>, avatar_url: Option<String>, html_url: Option<String>, scopes: Option<Vec<String>> }

async fn account(t: &ToolState, gh: &GitHub) -> Res<ToolAccount> {
    let (u, scopes) = gh.user().await.map_err(e)?;
    *t.login.lock().unwrap() = Some(u.login.clone());
    Ok(ToolAccount { login: u.login, name: u.name, avatar_url: u.avatar_url, html_url: u.html_url, scopes })
}

/// The saved token's account, or None without a token.
#[tauri::command]
pub async fn tool_account(s: State<'_, Arc<AppState>>, t: State<'_, ToolState>) -> Res<Option<ToolAccount>> {
    if t.token().is_none() { return Ok(None); }
    let gh = t.github(&s)?;
    account(&t, &gh).await.map(Some)
}

/// Check a token with GitHub, then keep it in the keychain.
#[tauri::command]
pub async fn tool_set_token(s: State<'_, Arc<AppState>>, t: State<'_, ToolState>, token: String) -> Res<ToolAccount> {
    let token = token.trim().to_string();
    if token.is_empty() { return Err("Paste a GitHub token.".into()); }
    let a = account(&t, &GitHub::new(&s.http, &token)).await?;
    entry()?.set_password(&token).map_err(|err| format!("Couldn't save the token to the keychain: {err}"))?;
    *t.token.lock().unwrap() = Some(Some(token));
    Ok(a)
}

/// Forget the token (and close the open source).
#[tauri::command]
pub async fn tool_forget_token(t: State<'_, ToolState>) -> Res<()> {
    match entry()?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => {}
        Err(err) => return Err(format!("Couldn't remove the token from the keychain: {err}")),
    }
    *t.token.lock().unwrap() = Some(None);
    *t.login.lock().unwrap() = None;
    *t.open.lock().await = None;
    Ok(())
}

#[tauri::command]
pub async fn tool_repos(s: State<'_, Arc<AppState>>, t: State<'_, ToolState>) -> Res<Vec<GhRepo>> {
    t.github(&s)?.writable_repos().await.map_err(e)
}

#[tauri::command]
pub async fn tool_orgs(s: State<'_, Arc<AppState>>, t: State<'_, ToolState>) -> Res<Vec<String>> {
    Ok(t.github(&s)?.orgs().await.unwrap_or_default())
}

/// A repository opened before.
#[derive(Serialize, Deserialize, Clone, PartialEq)]
pub struct Recent { repo: String, files_repo: String, branch: String }

#[derive(Serialize, Deserialize, Default)]
struct ToolFile { #[serde(default)] recent: Vec<Recent> }

fn tool_file(s: &AppState) -> std::path::PathBuf { s.paths.root.join("source-tool.json") }
fn load_recent(s: &AppState) -> Vec<Recent> {
    std::fs::read(tool_file(s)).ok().and_then(|d| serde_json::from_slice::<ToolFile>(&d).ok()).unwrap_or_default().recent
}
fn remember(s: &AppState, r: Recent) {
    let mut list = load_recent(s);
    list.retain(|x| !x.repo.eq_ignore_ascii_case(&r.repo));
    list.insert(0, r);
    list.truncate(8);
    let _ = std::fs::create_dir_all(&s.paths.root);
    let _ = std::fs::write(tool_file(s), serde_json::to_vec_pretty(&ToolFile { recent: list }).unwrap());
}

#[tauri::command]
pub fn tool_recent(s: State<'_, Arc<AppState>>) -> Vec<Recent> { load_recent(&s) }

/// The open source, as the tool shows it.
#[derive(Serialize)]
pub struct ToolSource {
    #[serde(flatten)]
    session: Session,
    /// Where release files go ("owner/name"; the same repository by default).
    files_repo: String,
}

fn view(o: &Open) -> ToolSource { ToolSource { session: o.session.clone(), files_repo: o.files_repo.clone() } }

async fn open_repo(s: &AppState, t: &ToolState, repo: &str, branch: Option<&str>, files_repo: Option<&str>) -> Res<ToolSource> {
    let gh = t.github(s)?;
    let repo = github::parse_repo(repo).map_err(e)?;
    let session = Session::load(&gh, &repo, branch).await.map_err(e)?;
    let files_repo = match files_repo.map(str::trim).filter(|f| !f.is_empty()) {
        Some(f) => {
            let f = github::parse_repo(f).map_err(e)?;
            if !f.eq_ignore_ascii_case(&session.repo) {
                let r = gh.repo(&f).await.map_err(e)?;
                if !(r.permissions.push || r.permissions.admin) { return Err(format!("The token can't upload files to {f}. Give it Contents: read and write on that repository too.")); }
                r.full_name
            } else { session.repo.clone() }
        }
        None => session.repo.clone(),
    };
    remember(s, Recent { repo: session.repo.clone(), files_repo: files_repo.clone(), branch: session.branch.clone() });
    let o = Open { session, files_repo };
    let v = view(&o);
    *t.open.lock().await = Some(o);
    Ok(v)
}

/// Open a repository the token can write to. `files_repo` holds release files (default: the same).
#[tauri::command]
pub async fn tool_open(s: State<'_, Arc<AppState>>, t: State<'_, ToolState>, repo: String, branch: Option<String>, files_repo: Option<String>) -> Res<ToolSource> {
    open_repo(&s, &t, &repo, branch.as_deref(), files_repo.as_deref()).await
}

/// Read the open source again from GitHub.
#[tauri::command]
pub async fn tool_reload(s: State<'_, Arc<AppState>>, t: State<'_, ToolState>) -> Res<ToolSource> {
    let (repo, branch, files) = {
        let g = t.open.lock().await;
        let o = g.as_ref().ok_or("No source is open.")?;
        (o.session.repo.clone(), o.session.branch.clone(), o.files_repo.clone())
    };
    open_repo(&s, &t, &repo, Some(&branch), Some(&files)).await
}

/// Where release files go: another repository (e.g. a private one), or None for the source's own.
#[tauri::command]
pub async fn tool_set_files_repo(s: State<'_, Arc<AppState>>, t: State<'_, ToolState>, files_repo: Option<String>) -> Res<ToolSource> {
    let (repo, branch) = {
        let g = t.open.lock().await;
        let o = g.as_ref().ok_or("No source is open.")?;
        (o.session.repo.clone(), o.session.branch.clone())
    };
    open_repo(&s, &t, &repo, Some(&branch), files_repo.as_deref()).await
}

/// Create a repository and set it up as a source (source.json, index.json, README).
#[tauri::command]
pub async fn tool_create_repo(s: State<'_, Arc<AppState>>, t: State<'_, ToolState>, owner: Option<String>, name: String, private: bool, meta: MetaDoc) -> Res<ToolSource> {
    let gh = t.github(&s)?;
    let name = name.trim();
    if name.is_empty() || !github::valid_repo(&format!("x/{name}")) { return Err("Repository names use letters, digits, '-', '_' and '.'.".into()); }
    if meta.meta.name.trim().is_empty() { return Err("Give the source a name.".into()); }
    let login = t.login.lock().unwrap().clone();
    let org = owner.filter(|o| !o.is_empty() && Some(o) != login.as_ref());
    let r = gh.create_repo(org.as_deref(), name, private, &meta.meta.description).await.map_err(e)?;
    let mut session = Session::load(&gh, &r.full_name, None).await.map_err(e)?;
    let head = session.head.clone();
    session.save(&gh, Edit::Init { meta }, &head, login.as_deref().unwrap_or("")).await.map_err(e)?;
    remember(&s, Recent { repo: session.repo.clone(), files_repo: session.repo.clone(), branch: session.branch.clone() });
    let o = Open { files_repo: session.repo.clone(), session };
    let v = view(&o);
    *t.open.lock().await = Some(o);
    Ok(v)
}

#[derive(Serialize)]
pub struct ToolSaved { saved: bool, problems: Vec<Problem>, message: String, project: Option<String>, source: ToolSource }

/// Apply one edit and commit it, if the source is still at `head`. A source
/// changed on GitHub since gives the error "SOURCE_CHANGED".
#[tauri::command]
pub async fn tool_save(s: State<'_, Arc<AppState>>, t: State<'_, ToolState>, mut edit: Edit, head: String, icon_png: Option<String>, remove_icon: Option<bool>) -> Res<ToolSaved> {
    let gh = t.github(&s)?;
    if let Edit::Project { icon, .. } = &mut edit {
        **icon = match (icon_png, remove_icon.unwrap_or(false)) {
            (Some(b), _) => IconChange::Set(base64::engine::general_purpose::STANDARD.decode(b.trim()).map_err(|_| "That icon couldn't be read.")?),
            (None, true) => IconChange::Remove,
            _ => IconChange::Keep,
        };
    }
    let login = t.login.lock().unwrap().clone().unwrap_or_default();
    let mut g = t.open.lock().await;
    let o = g.as_mut().ok_or("No source is open.")?;
    let r = o.session.save(&gh, edit, &head, &login).await.map_err(e)?;
    Ok(ToolSaved { saved: r.saved, problems: r.problems, message: r.message, project: r.project, source: view(o) })
}

/// Everything the launcher would report about the open source.
#[tauri::command]
pub async fn tool_check(t: State<'_, ToolState>) -> Res<Vec<Problem>> {
    let g = t.open.lock().await;
    let o = g.as_ref().ok_or("No source is open.")?;
    let mut p = o.session.problems.clone();
    for x in publish::check(&o.session.draft) { if !p.contains(&x) { p.push(x); } }
    Ok(p)
}

#[tauri::command]
pub async fn tool_history(s: State<'_, Arc<AppState>>, t: State<'_, ToolState>) -> Res<Vec<GhCommit>> {
    let gh = t.github(&s)?;
    let (repo, branch) = { let g = t.open.lock().await; let o = g.as_ref().ok_or("No source is open.")?; (o.session.repo.clone(), o.session.branch.clone()) };
    gh.commits(&repo, &branch, 30).await.map_err(e)
}

async fn files_repo(t: &ToolState) -> Res<String> {
    Ok(t.open.lock().await.as_ref().ok_or("No source is open.")?.files_repo.clone())
}

/// Releases of the files repository, newest first.
#[tauri::command]
pub async fn tool_releases(s: State<'_, Arc<AppState>>, t: State<'_, ToolState>) -> Res<Vec<GhRelease>> {
    let gh = t.github(&s)?;
    gh.releases(&files_repo(&t).await?).await.map_err(e)
}

#[tauri::command]
pub async fn tool_create_release(s: State<'_, Arc<AppState>>, t: State<'_, ToolState>, tag: String, name: Option<String>) -> Res<GhRelease> {
    let gh = t.github(&s)?;
    let tag = tag.trim();
    if tag.is_empty() || tag.contains(char::is_whitespace) || tag.contains("..") || tag.starts_with('-') { return Err("Release tags can't be empty or have spaces.".into()); }
    let name = name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()).unwrap_or_else(|| tag.to_string());
    gh.create_release(&files_repo(&t).await?, tag, &name, "Files for Perfect Launcher, uploaded with Perfect Source Tool.").await.map_err(e)
}

#[derive(Deserialize)]
pub struct UploadFile { path: String, name: String }

#[derive(Serialize, Clone)]
struct UploadProgress { name: String, done: u64, total: u64 }

/// Upload files to a release of the files repository. Progress goes out as `source-tool-upload`.
#[tauri::command]
pub async fn tool_upload(app: AppHandle, s: State<'_, Arc<AppState>>, t: State<'_, ToolState>, release_id: u64, files: Vec<UploadFile>) -> Res<Vec<GhAsset>> {
    let gh = t.github(&s)?;
    let repo = files_repo(&t).await?;
    let rel = gh.releases(&repo).await.map_err(e)?.into_iter().find(|r| r.id == release_id).ok_or("That release isn't there any more.")?;
    let mut out = vec![];
    for f in files {
        let path = f.path.clone();
        let data = tokio::task::spawn_blocking(move || std::fs::read(&path)).await.map_err(e)?.map_err(|err| format!("Couldn't read {}: {err}", f.path))?;
        let name = f.name.clone();
        let a = app.clone();
        let progress: github::UploadProgress = Arc::new(move |done, total| { let _ = a.emit_to(LABEL, "source-tool-upload", UploadProgress { name: name.clone(), done, total }); });
        out.push(gh.upload_asset(&rel, &f.name, data, Some(progress)).await.map_err(|err| format!("{}: {err}", f.name))?);
    }
    Ok(out)
}

/// Delete release files by their download links (in the files or the source repository). Returns how many were deleted.
#[tauri::command]
pub async fn tool_delete_assets(s: State<'_, Arc<AppState>>, t: State<'_, ToolState>, urls: Vec<String>) -> Res<usize> {
    let gh = t.github(&s)?;
    let (repo, files) = { let g = t.open.lock().await; let o = g.as_ref().ok_or("No source is open.")?; (o.session.repo.clone(), o.files_repo.clone()) };
    let mut n = 0;
    for u in urls {
        let Some((full, tag, name)) = release_link(&u) else { continue };
        if !full.eq_ignore_ascii_case(&repo) && !full.eq_ignore_ascii_case(&files) { continue; }
        let Some(rel) = gh.release_by_tag(&full, &tag).await.map_err(e)? else { continue };
        if let Some(a) = rel.assets.iter().find(|a| a.name == name) { gh.delete_asset(&full, a.id).await.map_err(e)?; n += 1; }
    }
    Ok(n)
}

/// (owner/name, tag, file) of `https://github.com/<o>/<r>/releases/download/<tag>/<file>`.
fn release_link(u: &str) -> Option<(String, String, String)> {
    let rest = u.strip_prefix("https://github.com/")?;
    let segs: Vec<&str> = rest.split('/').collect();
    if segs.len() < 6 || segs[2] != "releases" || segs[3] != "download" { return None; }
    Some((format!("{}/{}", segs[0], segs[1]), url_decode(&segs[4..segs.len() - 1].join("/")), url_decode(segs[segs.len() - 1])))
}

fn url_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() && let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) { out.push(v); i += 3; continue; }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Read version details from files (hashes, loaders, Minecraft versions…).
#[tauri::command]
pub async fn tool_inspect_files(s: State<'_, Arc<AppState>>, paths: Vec<String>) -> Res<Vec<FileInfo>> {
    let versions = install::version_manifest(&s.http, &s.paths).await.map(|m| m.versions).unwrap_or_default();
    tokio::task::spawn_blocking(move || paths.iter().map(|p| fileinfo::inspect(std::path::Path::new(p), &versions).map_err(e)).collect())
        .await.map_err(e)?
}

/// Read the open source the way Perfect Launcher does, with `read_key` (the token friends get) when given.
#[tauri::command]
pub async fn tool_preview(s: State<'_, Arc<AppState>>, t: State<'_, ToolState>, read_key: Option<String>) -> Res<Preview> {
    let (repo, branch) = {
        let g = t.open.lock().await;
        let o = g.as_ref().ok_or("No source is open.")?;
        (o.session.repo.clone(), o.session.branch.clone())
    };
    let gh = t.github(&s)?;
    let default_branch = gh.repo(&repo).await.map(|r| r.default_branch).unwrap_or_default();
    let git_ref = (branch != default_branch).then_some(branch);
    Ok(publish::preview(&s.http, &format!("https://github.com/{repo}"), git_ref.as_deref(), read_key.as_deref()).await)
}

#[cfg(test)]
mod tests {
    #[test]
    fn reads_release_links() {
        assert_eq!(super::release_link("https://github.com/me/files/releases/download/12-10-2026-update/glow%2B1.jar"),
            Some(("me/files".into(), "12-10-2026-update".into(), "glow+1.jar".into())));
        assert_eq!(super::release_link("https://cdn.example/x.jar"), None);
    }
}
