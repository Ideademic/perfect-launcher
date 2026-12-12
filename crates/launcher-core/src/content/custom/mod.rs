//! Custom sources: git repositories (GitHub, GitLab, Gitea/Forgejo, or any
//! HTTPS folder) holding Modrinth-shaped JSON files, used like Modrinth and
//! CurseForge everywhere. The format is specified in SOURCES.md.
//!
//! The list of sources (built-in and custom), their order, colors and
//! whether they're on is a `Vec<SourceConfig>` the shell keeps in its
//! settings; API keys live in the OS keychain and are handed in when a
//! [`Content`] is made. A copy of each custom source's files is cached in
//! `<data>/cache/sources/<id>.json` (see [`snapshot`]).

pub mod drafts;
pub mod fileinfo;
pub mod format;
pub mod github;
pub mod host;
pub mod publish;
pub mod snapshot;

use super::{Content, Source};
use crate::error::IoCtx;
use crate::http::Http;
use crate::{Error, Result};
use host::{HostKind, Location};
use serde::{Deserialize, Serialize};
use snapshot::Snapshot;

use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Source colors (the UI maps each name to a pastel that reads in light and dark themes).
pub const PALETTE: [&str; 18] = [
    "rose", "coral", "peach", "apricot", "butter", "lime", "mint", "sage", "teal",
    "aqua", "sky", "periwinkle", "lavender", "lilac", "orchid", "blush", "sand", "slate",
];

/// A cached copy older than this is read again before use.
const STALE_AFTER_MINUTES: i64 = 30;

fn yes() -> bool { true }

/// One entry of the Sources list. The list's order is the priority order.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SourceConfig {
    /// "modrinth", "curseforge", or a custom source's id (see [`valid_id`]).
    pub id: String,
    pub name: String,
    /// A [`PALETTE`] name.
    pub color: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Custom sources: the repository (or folder) URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Custom sources: branch, tag or commit (the default branch when None).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_ref: Option<String>,
    /// Custom sources: the kind of server, found when the source was added.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<HostKind>,
    /// Custom sources: renamed in Settings, so the name no longer follows source.json.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub renamed: bool,
    /// Custom sources: recolored in Settings, so the color no longer follows source.json.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub recolored: bool,
}

impl SourceConfig {
    /// Take the name and color from the source's source.json, unless the person
    /// picked their own in Settings. True when something changed.
    pub fn follow(&mut self, meta: &format::SourceMeta) -> bool {
        let before = (self.name.clone(), self.color.clone());
        let name = meta.name.trim();
        if !self.builtin() && !self.renamed && !name.is_empty() { self.name = name.to_string(); }
        if !self.builtin() && !self.recolored && let Some(c) = meta.color.as_deref().filter(|c| PALETTE.contains(c)) { self.color = c.to_string(); }
        before != (self.name.clone(), self.color.clone())
    }

    pub fn source(&self) -> Source { Source::from_id(&self.id) }
    pub fn builtin(&self) -> bool { matches!(self.id.as_str(), "modrinth" | "curseforge" | "horizon") }
    pub fn location(&self) -> Result<Location> {
        let url = self.url.as_deref().ok_or_else(|| Error::Other(format!("{} has no address.", self.name)))?;
        Location::parse(url, self.git_ref.as_deref(), self.host)
    }
}

/// Modrinth and CurseForge (Java content) and Horizon's mod registry (Horizon content), in their default order.
pub fn builtins() -> Vec<SourceConfig> {
    let b = |id: &str, name: &str, color: &str| SourceConfig { id: id.into(), name: name.into(), color: color.into(), enabled: true, url: None, git_ref: None, host: None, renamed: false, recolored: false };
    vec![b("modrinth", "Modrinth", "mint"), b("curseforge", "CurseForge", "apricot"), b("horizon", "Horizon Mods", "lavender")]
}

/// A saved list made whole: built-ins present (appended if missing), ids
/// unique and valid, colors from the palette, built-in names fixed.
pub fn normalize(list: Vec<SourceConfig>) -> Vec<SourceConfig> {
    let mut out: Vec<SourceConfig> = vec![];
    for mut s in list {
        if out.iter().any(|o| o.id == s.id) { continue; }
        if let Some(b) = builtins().into_iter().find(|b| b.id == s.id) {
            s.name = b.name; s.url = None; s.git_ref = None; s.host = None;
        } else if !valid_id(&s.id) || s.url.is_none() { continue; }
        if !PALETTE.contains(&s.color.as_str()) { s.color = pick_color(None, &out); }
        out.push(s);
    }
    for b in builtins() { if !out.iter().any(|o| o.id == b.id) { out.push(b); } }
    out
}

/// Custom source ids: 1 to 40 lowercase letters, digits and '-', and not a built-in's.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !matches!(id, "modrinth" | "curseforge" | "horizon")
}

/// A new id from a source's name, unique among `taken`.
pub fn new_id(name: &str, taken: &[SourceConfig]) -> String {
    let mut base: String = name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    while base.contains("--") { base = base.replace("--", "-"); }
    let mut base = base.trim_matches('-').chars().take(32).collect::<String>().trim_matches('-').to_string();
    if base.is_empty() { base = "source".into(); }
    let mut id = base.clone();
    let mut n = 2;
    while taken.iter().any(|t| t.id == id) || !valid_id(&id) { id = format!("{base}-{n}"); n += 1; }
    id
}

/// `suggested` when it's a palette color nobody uses, else the first unused one.
pub fn pick_color(suggested: Option<&str>, taken: &[SourceConfig]) -> String {
    let used = |c: &str| taken.iter().any(|t| t.color == c);
    if let Some(s) = suggested.filter(|s| PALETTE.contains(s) && !used(s)) { return s.to_string(); }
    PALETTE.iter().find(|c| !used(c)).unwrap_or(&PALETTE[0]).to_string()
}

/// A custom source as a [`Content`] uses it.
#[derive(Debug, Clone)]
pub struct CustomSource { pub config: SourceConfig, pub location: Location, pub key: Option<String> }

/// What's cached about a custom source, for Settings → Sources.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SourceStatus {
    pub description: String,
    pub refreshed: Option<chrono::DateTime<chrono::Utc>>,
    pub checked: Option<chrono::DateTime<chrono::Utc>>,
    pub error: Option<String>,
    pub projects: usize,
    pub problems: Vec<format::Problem>,
}

impl SourceStatus {
    pub fn of(s: &Snapshot) -> Self {
        SourceStatus { description: s.meta.description.clone(), refreshed: s.refreshed, checked: s.checked, error: s.error.clone(),
            projects: s.projects.len(), problems: s.problems.clone() }
    }
}

pub fn snapshot_file(cache: &Path, id: &str) -> PathBuf { cache.join(format!("{id}.json")) }

pub fn load_snapshot(cache: &Path, id: &str) -> Option<Snapshot> {
    std::fs::read(snapshot_file(cache, id)).ok().and_then(|d| serde_json::from_slice(&d).ok())
}

pub fn save_snapshot(cache: &Path, id: &str, s: &Snapshot) -> Result<()> {
    let f = snapshot_file(cache, id);
    crate::paths::ensure_parent(&f).at(&f)?;
    // A temporary name of its own: two refreshes of one source can save at the same time.
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp = f.with_extension(format!("json.{}-{n}.part", std::process::id()));
    std::fs::write(&tmp, serde_json::to_vec(s).unwrap()).at(&tmp)?;
    std::fs::rename(&tmp, &f).at(&f).inspect_err(|_| { let _ = std::fs::remove_file(&tmp); })
}

/// Read a source for the first time (adding it, or checking it with the
/// `source` example): find the kind of server, then read every file.
pub async fn probe(http: &Http, url: &str, git_ref: Option<&str>, kind: Option<HostKind>, key: Option<&str>) -> Result<(Location, Snapshot)> {
    let loc = Location::detect(http, url, git_ref, kind).await?;
    let name = host::authority(&loc.origin).unwrap_or_else(|| "The source".into());
    let snap = Snapshot::refresh(http, &loc, key.filter(|k| !k.is_empty()), &name, None).await?;
    Ok((loc, snap))
}

impl Content {
    /// Content that knows one custom source, `id`, whose files are `snap` (it's
    /// never read from the network): Perfect Source Tool's "Preview in Browse"
    /// searches, pages and lists versions of a draft with the launcher's own code.
    /// `url` is the repository's page.
    pub fn with_snapshot(http: Http, id: &str, name: &str, color: &str, url: &str, snap: Snapshot) -> Content {
        let cfg = SourceConfig { id: id.into(), name: name.into(), color: color.into(), enabled: true, url: Some(url.into()), git_ref: None,
            host: Some(HostKind::Github), renamed: true, recolored: true };
        let c = Content::configured(http, &[cfg], &Default::default(), None);
        c.snapshots.lock().unwrap().insert(id.into(), Arc::new(snap));
        c
    }

    /// A custom source this content knows (on or off).
    pub(crate) fn custom_source(&self, id: &str) -> Result<&CustomSource> {
        self.custom.iter().find(|c| c.config.id == id)
            .ok_or_else(|| Error::Other("That source isn't in Settings → Sources any more, so its content can't be looked up.".into()))
    }

    /// A custom source's files, read again when the cached copy is old.
    /// If that fails, an older copy is still used.
    pub(crate) async fn snapshot(&self, id: &str) -> Result<Arc<Snapshot>> {
        if let Some(s) = self.snapshots.lock().unwrap().get(id) { return Ok(s.clone()); }
        // One refresh per source at a time; whoever waited reads what it saved.
        let lock = self.refresh_lock(id);
        let _one = lock.lock().await;
        let cached = self.cache.as_deref().and_then(|c| load_snapshot(c, id));
        let fresh = cached.as_ref().and_then(|s| s.checked).is_some_and(|t| chrono::Utc::now() - t < chrono::Duration::minutes(STALE_AFTER_MINUTES));
        let snap = match cached {
            Some(s) if fresh && s.refreshed.is_some() => Arc::new(s),
            cached => self.refresh_with(id, cached).await?,
        };
        self.snapshots.lock().unwrap().insert(id.to_string(), snap.clone());
        Ok(snap)
    }

    /// Read a custom source again now (Settings → Sources → Refresh).
    pub async fn refresh_source(&self, id: &str) -> Result<Arc<Snapshot>> {
        let lock = self.refresh_lock(id);
        let _one = lock.lock().await;
        let cached = self.cache.as_deref().and_then(|c| load_snapshot(c, id));
        let snap = self.refresh_with(id, cached).await?;
        self.snapshots.lock().unwrap().insert(id.to_string(), snap.clone());
        if let Some(e) = &snap.error { return Err(Error::Other(e.clone())); }
        Ok(snap)
    }

    /// The lock that keeps two refreshes of one source (in any `Content`) from running at once.
    fn refresh_lock(&self, id: &str) -> Arc<tokio::sync::Mutex<()>> {
        static LOCKS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, Arc<tokio::sync::Mutex<()>>>>> = std::sync::OnceLock::new();
        let key = format!("{}|{id}", self.cache.as_deref().map(|c| c.display().to_string()).unwrap_or_default());
        LOCKS.get_or_init(Default::default).lock().unwrap().entry(key).or_default().clone()
    }

    async fn refresh_with(&self, id: &str, cached: Option<Snapshot>) -> Result<Arc<Snapshot>> {
        let cs = self.custom_source(id)?;
        let r = Snapshot::refresh(&self.http, &cs.location, cs.key.as_deref(), &cs.config.name, cached.as_ref()).await;
        let snap = match (r, cached) {
            (Ok(s), _) => s,
            // Keep using what worked before, and remember why reading failed.
            (Err(e), Some(mut old)) if old.refreshed.is_some() => {
                old.error = Some(e.to_string());
                old.checked = Some(chrono::Utc::now());
                old
            }
            (Err(e), old) => {
                let mut s = old.unwrap_or_default();
                s.error = Some(e.to_string());
                s.checked = Some(chrono::Utc::now());
                if let Some(c) = &self.cache { let _ = save_snapshot(c, id, &s); }
                return Err(e);
            }
        };
        // The copy on disk is only a cache: failing to save it never fails the lookup.
        if let Some(c) = &self.cache && let Err(e) = save_snapshot(c, id, &snap) { tracing::warn!("couldn't cache source {id}: {e}"); }
        Ok(Arc::new(snap))
    }

    /// The URL and headers to download `url` with: a custom source's API key
    /// goes only to that source's own hosts (the `hint` source first, then
    /// the others in priority order), and GitHub release links become API
    /// asset downloads so private repositories work.
    pub(crate) async fn authorize(&self, url: &str, hint: Option<&Source>) -> Result<(String, Vec<(String, String)>)> {
        let mut candidates: Vec<&CustomSource> = self.custom.iter().filter(|c| c.key.as_deref().is_some_and(|k| !k.is_empty()) && c.location.may_send_key(url)).collect();
        candidates.sort_by_key(|c| (Some(&c.config.source()) != hint, self.priority(&c.config.source())));
        match candidates.first() {
            Some(c) => host::resolve_download(&self.http, &c.location, c.key.as_deref(), url, &self.assets).await,
            None => Ok((url.to_string(), vec![])),
        }
    }

    /// The custom source in Settings (on or off) that a pack names: the same
    /// address and branch.
    pub fn source_for(&self, p: &super::export::PackSource) -> Option<Source> {
        let want = host::normalize_url(&p.url);
        self.custom.iter().find(|c| {
            c.config.url.as_deref().map(host::normalize_url).as_deref() == Some(want.as_str())
                && c.config.git_ref.as_deref().unwrap_or("") == p.git_ref.as_deref().unwrap_or("")
        }).map(|c| c.config.source())
    }

    /// Where a source is in the priority order (disabled ones last).
    pub fn priority(&self, s: &Source) -> usize { self.order.iter().position(|o| o == s).unwrap_or(usize::MAX) }

    /// Enabled custom sources, in priority order.
    pub(crate) fn enabled_custom(&self) -> Vec<&CustomSource> {
        let mut v: Vec<&CustomSource> = self.custom.iter().filter(|c| self.order.contains(&c.config.source())).collect();
        v.sort_by_key(|c| self.priority(&c.config.source()));
        v
    }
}

#[cfg(test)]
mod tests;
