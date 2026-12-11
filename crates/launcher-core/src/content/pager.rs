//! A project's versions one page at a time (Browse's Versions list).
//!
//! Big projects have thousands of versions (JEI: ~4,100 on Modrinth, a 7.6 MB
//! answer), so the list is never sent to the UI whole. A [`VersionCache`]
//! (kept by the shell for the whole run) remembers what each source returned:
//! Modrinth's full list per (project, kind), filtered here for any game version
//! or loader, and CurseForge's files per (project, kind, filter), fetched 50 at
//! a time only as far as the requested page needs. Changing pages or filters
//! then costs nothing, or one more CurseForge page.

use super::{curseforge, loader_slug, modrinth, prefixed, Compat, Content, FileRef, Kind, ProjectRef, Source};
use crate::instance::LoaderKind;
use crate::Result;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long fetched versions are reused.
const TTL: Duration = Duration::from_secs(10 * 60);
/// Lists kept at most (the least recently used go first).
const MAX_ENTRIES: usize = 24;

/// One source's versions of one project, as far as they've been fetched.
#[derive(Default)]
struct Feed {
    made: Option<Instant>,
    items: Arc<Vec<FileRef>>,
    /// Every game version and loader in `items` (filter options).
    game_versions: Vec<String>,
    loaders: Vec<String>,
    /// How many there are in all, when the source says.
    total: Option<u64>,
    /// Everything has been fetched.
    done: bool,
    /// Where the next CurseForge page starts.
    next: u32,
}

impl Feed {
    fn fresh(&self) -> bool { self.made.is_some_and(|m| m.elapsed() < TTL) }
    fn reset(&mut self) { *self = Feed::default(); }
    fn set_items(&mut self, items: Vec<FileRef>) {
        let mut gv = BTreeSet::new();
        let mut ld = BTreeSet::new();
        for f in &items { gv.extend(f.game_versions.iter().cloned()); ld.extend(f.loaders.iter().map(|l| l.to_lowercase())); }
        self.game_versions = gv.into_iter().collect();
        self.loaders = ld.into_iter().collect();
        self.items = Arc::new(items);
    }
}

type Slot = Arc<tokio::sync::Mutex<Feed>>;

/// Versions fetched this run (see the module docs). Cheap to share: keep one in an `Arc`.
#[derive(Default)]
pub struct VersionCache { slots: Mutex<HashMap<String, (Instant, Slot)>> }

impl VersionCache {
    fn slot(&self, key: String) -> Slot {
        let mut m = self.slots.lock().unwrap();
        let now = Instant::now();
        if let Some((used, s)) = m.get_mut(&key) { *used = now; return s.clone(); }
        if m.len() >= MAX_ENTRIES {
            let mut by_age: Vec<(Instant, String)> = m.iter().map(|(k, (u, _))| (*u, k.clone())).collect();
            by_age.sort();
            for (_, k) in by_age.into_iter().take(m.len() + 1 - MAX_ENTRIES) { m.remove(&k); }
        }
        let s: Slot = Default::default();
        m.insert(key, (now, s.clone()));
        s
    }

    /// Modrinth's whole version list of a project (any game version and loader), fetched once.
    async fn modrinth_all(&self, c: &Content, project: &str, kind: Kind) -> Result<(Arc<Vec<FileRef>>, Vec<String>, Vec<String>)> {
        let slot = self.slot(format!("modrinth|{project}|{kind:?}"));
        let mut f = slot.lock().await;
        if !f.fresh() {
            f.reset();
            let items = modrinth::versions(&c.http, project, None, kind).await?;
            f.set_items(items);
            f.done = true;
            f.made = Some(Instant::now());
        }
        Ok((f.items.clone(), f.game_versions.clone(), f.loaders.clone()))
    }

    /// Modrinth's whole list when it's already here (not stale).
    async fn modrinth_cached(&self, project: &str, kind: Kind) -> Option<Arc<Vec<FileRef>>> {
        let slot = self.slots.lock().unwrap().get(&format!("modrinth|{project}|{kind:?}")).map(|(_, s)| s.clone())?;
        let f = slot.lock().await;
        f.fresh().then(|| f.items.clone())
    }
}

/// Modrinth's versions of a project fitting `compat`, from the cache when it
/// has the whole list; a query without a filter fills the cache.
pub(crate) async fn modrinth_versions(c: &Content, project: &str, compat: Option<Compat<'_>>, kind: Kind) -> Result<Vec<FileRef>> {
    let Some(cache) = c.versions.as_deref() else { return modrinth::versions(&c.http, project, compat, kind).await };
    let all = match cache.modrinth_cached(project, kind).await {
        Some(all) => all,
        None if compat.is_none() => cache.modrinth_all(c, project, kind).await?.0,
        None => return modrinth::versions(&c.http, project, compat, kind).await,
    };
    let (mc, ld) = compat.map(|c| (c.minecraft, c.loader)).unwrap_or((None, None));
    Ok(all.iter().filter(|f| matches(f, mc, ld)).cloned().collect())
}

/// Whether `f` is listed for `minecraft` and `loader` (any when None), the way
/// Modrinth's own filters work: Quilt also takes Fabric versions.
pub fn matches(f: &FileRef, minecraft: Option<&str>, loader: Option<LoaderKind>) -> bool {
    if let Some(mc) = minecraft && !f.game_versions.iter().any(|v| v == mc) { return false; }
    let has = |l: &str| f.loaders.iter().any(|x| x.eq_ignore_ascii_case(l));
    match loader {
        None | Some(LoaderKind::Vanilla) => true,
        Some(LoaderKind::Quilt) => has("quilt") || has("fabric"),
        Some(k) => loader_slug(k).is_some_and(has),
    }
}

/// Which page of a project's versions to show, and the filters.
#[derive(Debug, Clone, Deserialize)]
pub struct VersionQuery {
    /// The project on every source it's on.
    pub refs: Vec<ProjectRef>,
    pub kind: Kind,
    #[serde(default)]
    pub minecraft: Option<String>,
    /// Mods and modpacks only.
    #[serde(default)]
    pub loader: Option<LoaderKind>,
    /// Only these sources (every one in `refs` when empty).
    #[serde(default)]
    pub sources: Vec<Source>,
    /// From 0.
    #[serde(default)]
    pub page: u32,
    #[serde(default = "per_page")]
    pub per_page: u32,
}
fn per_page() -> u32 { 30 }

/// One page of versions, newest first, from every source asked.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct VersionPage {
    pub versions: Vec<FileRef>,
    pub page: u32,
    pub per_page: u32,
    /// How many versions match (an estimate while `total_exact` is false).
    pub total: u64,
    pub total_exact: bool,
    /// There's a page after this one.
    pub has_more: bool,
    /// Per-source problems (e.g. CurseForge key missing); the other sources still return.
    pub notices: Vec<String>,
    /// Every game version and loader the project's versions name, for the
    /// filters; only meaningful when `options_complete` (CurseForge lists
    /// arrive a page at a time, so with it these are partial).
    pub game_versions: Vec<String>,
    pub loaders: Vec<String>,
    pub options_complete: bool,
}

/// One source's versions in a page request.
enum Lane {
    /// Everything there is (Modrinth's cached list filtered, a custom source's).
    Whole(Arc<Vec<FileRef>>, Vec<usize>),
    /// CurseForge, a page at a time.
    Paged { slot: Slot, project: String, items: Arc<Vec<FileRef>>, total: Option<u64>, done: bool, failed: bool },
}

impl Lane {
    fn len(&self) -> usize { match self { Lane::Whole(_, ix) => ix.len(), Lane::Paged { items, .. } => items.len() } }
    fn get(&self, n: usize) -> &FileRef { match self { Lane::Whole(all, ix) => &all[ix[n]], Lane::Paged { items, .. } => &items[n] } }
    fn open(&self) -> bool { matches!(self, Lane::Paged { done: false, failed: false, .. }) }
}

fn time(f: &FileRef) -> i64 {
    chrono::DateTime::parse_from_rfc3339(&f.published).map(|d| d.timestamp_millis()).unwrap_or(i64::MIN)
}

/// Every lane's versions merged newest first, as (time, lane, index).
fn merge(lanes: &[Lane]) -> Vec<(i64, usize, usize)> {
    let mut out: Vec<(i64, usize, usize)> = vec![];
    for (l, lane) in lanes.iter().enumerate() {
        let mut seen = HashSet::new();
        for n in 0..lane.len() {
            // A CurseForge upload between two page fetches shifts the pages: skip repeats.
            if seen.insert(&lane.get(n).version_id) { out.push((time(lane.get(n)), l, n)); }
        }
    }
    out.sort_by_key(|(t, l, n)| (std::cmp::Reverse(*t), *l, *n));
    out
}

/// Lanes that must fetch more before the first `need` merged versions are
/// final: an open lane whose oldest fetched version is newer than the last
/// one needed (or when there aren't `need` yet) may still have some in between.
pub(crate) fn wanting(merged_times: &[i64], need: usize, oldest: &[Option<i64>], open: &[bool]) -> Vec<usize> {
    (0..open.len()).filter(|&l| open[l] && (merged_times.len() < need || oldest[l].is_none_or(|o| o > merged_times[need - 1]))).collect()
}

impl Content {
    /// Use `cache` for project versions (see [`VersionCache`]).
    pub fn with_versions(mut self, cache: Arc<VersionCache>) -> Self { self.versions = Some(cache); self }

    /// One page of a project's versions across its sources (see the module docs).
    pub async fn versions_page(&self, q: &VersionQuery) -> VersionPage {
        let cache = self.versions.clone().unwrap_or_default();
        let per = q.per_page.clamp(5, 100) as usize;
        let need = (q.page as usize + 1) * per;
        let mc = q.minecraft.as_deref().filter(|m| !m.is_empty());
        let loader = q.loader.filter(|l| *l != LoaderKind::Vanilla && matches!(q.kind, Kind::Mod | Kind::Modpack));
        let platform = if loader == Some(LoaderKind::Horizon) || (!q.refs.is_empty() && q.refs.iter().all(|r| r.source == Source::Horizon)) { crate::content::Platform::Horizon } else { crate::content::Platform::Java };
        let compat = (mc.is_some() || loader.is_some()).then_some(Compat { minecraft: mc, loader, platform });
        let refs: Vec<&ProjectRef> = q.refs.iter().filter(|r| q.sources.is_empty() || q.sources.contains(&r.source)).collect();

        let mut out = VersionPage { page: q.page, per_page: per as u32, options_complete: true, ..Default::default() };
        let mut gv = BTreeSet::new();
        let mut ld = BTreeSet::new();
        let note = |out: &mut VersionPage, s: &Source, e: crate::Error| {
            let n = prefixed(&self.name_of(s), e);
            if !out.notices.contains(&n) { out.notices.push(n); }
        };

        // Open every lane (Modrinth's list and custom sources at once).
        let opened = futures::future::join_all(refs.iter().map(|r| self.open_lane(&cache, r, q.kind, mc, loader, compat))).await;
        let mut lanes = vec![];
        for (r, l) in refs.iter().zip(opened) {
            match l {
                Ok((lane, opts)) => {
                    match opts {
                        Some((g, l)) => { gv.extend(g); ld.extend(l); }
                        None => out.options_complete = false,
                    }
                    lanes.push(lane);
                }
                Err(e) => note(&mut out, &r.source, e),
            }
        }

        // Fetch CurseForge pages until the requested page is settled.
        loop {
            let merged = merge(&lanes);
            let times: Vec<i64> = merged.iter().map(|m| m.0).collect();
            let oldest: Vec<Option<i64>> = lanes.iter().map(|l| (l.len() > 0).then(|| time(l.get(l.len() - 1)))).collect();
            let open: Vec<bool> = lanes.iter().map(Lane::open).collect();
            let want = wanting(&times, need, &oldest, &open);
            if want.is_empty() {
                let lane_total = |l: &Lane| match l {
                    Lane::Whole(_, ix) => ix.len() as u64,
                    Lane::Paged { items, total, done, .. } => if *done { items.len() as u64 } else { total.unwrap_or(0).max(items.len() as u64) },
                };
                out.total = lanes.iter().map(lane_total).sum();
                out.total_exact = !lanes.iter().any(Lane::open);
                out.has_more = merged.len() > need || lanes.iter().any(Lane::open);
                out.versions = merged.iter().skip(need - per).take(per).map(|(_, l, n)| lanes[*l].get(*n).clone()).collect();
                break;
            }
            let fetched = futures::future::join_all(want.iter().map(|&l| self.grow(&lanes[l], compat))).await;
            for (&l, r) in want.iter().zip(fetched) {
                let Lane::Paged { items, total, done, failed, .. } = &mut lanes[l] else { continue };
                match r {
                    Ok((i, t, d)) => { *items = i; *total = t; *done = d; }
                    Err(e) => { *failed = true; note(&mut out, &Source::CurseForge, e); }
                }
            }
        }
        // Options from CurseForge's pages so far (partial; the UI keeps every version then).
        for l in &lanes {
            if let Lane::Paged { items, .. } = l {
                for f in items.iter() { gv.extend(f.game_versions.iter().cloned()); ld.extend(f.loaders.iter().map(|l| l.to_lowercase())); }
            }
        }
        out.game_versions = gv.into_iter().collect();
        out.loaders = ld.into_iter().collect();
        out
    }

    /// A source's lane, and its filter options when they're complete.
    #[allow(clippy::type_complexity)]
    async fn open_lane(&self, cache: &VersionCache, r: &ProjectRef, kind: Kind, mc: Option<&str>, loader: Option<LoaderKind>, compat: Option<Compat<'_>>)
        -> Result<(Lane, Option<(Vec<String>, Vec<String>)>)> {
        match &r.source {
            Source::Modrinth => {
                let (all, g, l) = cache.modrinth_all(self, &r.id, kind).await?;
                let ix = (0..all.len()).filter(|&n| matches(&all[n], mc, loader)).collect();
                Ok((Lane::Whole(all, ix), Some((g, l))))
            }
            Source::Custom(id) => {
                let snap = self.snapshot(id).await?;
                let page = self.custom_page(id);
                let every = snap.versions(&r.source, &page, &r.id, None, kind)?;
                let mut g = BTreeSet::new();
                let mut l = BTreeSet::new();
                for f in &every { g.extend(f.game_versions.iter().cloned()); l.extend(f.loaders.iter().map(|x| x.to_lowercase())); }
                let shown = if compat.is_some() { snap.versions(&r.source, &page, &r.id, compat, kind)? } else { every };
                let n = shown.len();
                Ok((Lane::Whole(Arc::new(shown), (0..n).collect()), Some((g.into_iter().collect(), l.into_iter().collect()))))
            }
            Source::Horizon => {
                let every = self.versions(&r.source, &r.id, None, kind).await?;
                let shown: Vec<FileRef> = every.iter().filter(|f| matches(f, mc, None)).cloned().collect();
                let g: BTreeSet<String> = every.iter().flat_map(|f| f.game_versions.iter().cloned()).collect();
                let n = shown.len();
                Ok((Lane::Whole(Arc::new(shown), (0..n).collect()), Some((g.into_iter().collect(), vec!["horizon".into()]))))
            }
            Source::CurseForge => {
                self.cf()?; // no key: say so now
                let slot = cache.slot(format!("curseforge|{}|{kind:?}|{}|{:?}", r.id, mc.unwrap_or(""), loader));
                let mut f = slot.lock().await;
                if !f.fresh() { f.reset(); f.made = Some(Instant::now()); }
                let lane = Lane::Paged { slot: slot.clone(), project: r.id.clone(), items: f.items.clone(), total: f.total, done: f.done, failed: false };
                drop(f);
                Ok((lane, None))
            }
        }
    }

    /// The next CurseForge page of a lane: (all items so far, total, done).
    async fn grow(&self, lane: &Lane, compat: Option<Compat<'_>>) -> Result<(Arc<Vec<FileRef>>, Option<u64>, bool)> {
        let Lane::Paged { slot, project, items: seen, .. } = lane else { unreachable!("only CurseForge lanes grow") };
        let mut f = slot.lock().await;
        // Another request may have fetched it meanwhile.
        if f.items.len() > seen.len() || f.done { return Ok((f.items.clone(), f.total, f.done)); }
        let (page, total) = self.cf()?.files_page(project, compat, f.next).await?;
        let mut items = (*f.items).clone();
        items.extend(page);
        f.set_items(items);
        f.next += curseforge::FILES_PAGE;
        f.total = Some(total);
        // Quilt drops non-Fabric files from a page, so a short page isn't the end; the index is.
        f.done = f.next as u64 >= total || f.next + curseforge::FILES_PAGE > curseforge::MAX_INDEX;
        Ok((f.items.clone(), f.total, f.done))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(published: &str, gv: &[&str], loaders: &[&str]) -> FileRef {
        FileRef {
            source: Source::Modrinth, project_id: "p".into(), version_id: published.into(), version_name: published.into(), filename: "f.jar".into(),
            url: Some("https://x".into()), sha1: None, size: None, required_deps: vec![], page: String::new(), published: published.into(),
            game_versions: gv.iter().map(|s| s.to_string()).collect(), loaders: loaders.iter().map(|s| s.to_string()).collect(),
            sha512: None, external_deps: vec![], sha256: None, native: false,
        }
    }

    #[test]
    fn matches_like_modrinth() {
        let f = file("2024-01-01T00:00:00Z", &["1.21.1"], &["fabric"]);
        assert!(matches(&f, None, None));
        assert!(matches(&f, Some("1.21.1"), Some(LoaderKind::Fabric)));
        assert!(matches(&f, Some("1.21.1"), Some(LoaderKind::Quilt)), "Quilt takes Fabric versions");
        assert!(!matches(&f, Some("1.20.1"), None));
        assert!(!matches(&f, None, Some(LoaderKind::Forge)));
        assert!(matches(&f, None, Some(LoaderKind::Vanilla)), "no loader filter");
        let n = file("2024-01-01T00:00:00Z", &["1.21.1"], &["neoforge"]);
        assert!(matches(&n, None, Some(LoaderKind::NeoForge)));
    }

    #[test]
    fn wants_more_only_when_the_page_could_change() {
        // Merged so far: times 100, 90, 80, 70; need 3 (boundary 80).
        let times = [100, 90, 80, 70];
        // Lane 0 complete; lane 1 open with oldest 85 (could still have 82): wants more.
        assert_eq!(wanting(&times, 3, &[Some(70), Some(85)], &[false, true]), vec![1]);
        // Lane 1's oldest is older than the boundary: settled.
        assert!(wanting(&times, 3, &[Some(70), Some(75)], &[false, true]).is_empty());
        // Not enough yet: every open lane fetches.
        assert_eq!(wanting(&times, 10, &[Some(70), Some(75)], &[true, true]), vec![0, 1]);
        // An open lane with nothing fetched yet must start.
        assert_eq!(wanting(&times, 2, &[Some(70), None], &[false, true]), vec![1]);
    }

    #[test]
    fn merge_orders_newest_first_and_drops_repeats() {
        let a = Arc::new(vec![file("2024-03-01T00:00:00Z", &[], &[]), file("2024-01-01T00:00:00Z", &[], &[])]);
        let b = Arc::new(vec![file("2024-02-01T00:00:00Z", &[], &[]), file("2024-02-01T00:00:00Z", &[], &[])]);
        let lanes = vec![Lane::Whole(a, vec![0, 1]), Lane::Whole(b, vec![0, 1])];
        let m = merge(&lanes);
        assert_eq!(m.iter().map(|(_, l, n)| (*l, *n)).collect::<Vec<_>>(), vec![(0, 0), (1, 0), (0, 1)]);
    }
}
