//! Browse: tags per source, finding search hits' counterparts on the other
//! sources, project pages, changelogs, and which instances a project fits.

use super::{curseforge, loader_slug, platform_fits, prefixed, same_project, sort_newest_first, Compat, Content, FileRef, Hit, HitRef, Kind, Manifest, Platform, ProjectRef, Source, VersionList};
use crate::http::Http;
use crate::instance::{Instance, LoaderKind};
use crate::paths::Paths;
use crate::{Error, Result};
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// A Minecraft version and (for mods) a loader some instance uses.
type Pair = (String, Option<LoaderKind>);

const MODRINTH: &str = "https://api.modrinth.com/v2";

fn enc(s: &str) -> String { url::form_urlencoded::byte_serialize(s.as_bytes()).collect() }

// ---------- a small in-memory cache shared by every `Content` ----------

type Store<T> = Mutex<HashMap<String, (Instant, T)>>;

fn cached<T: Clone>(store: &Store<T>, key: &str, ttl: Duration) -> Option<T> {
    store.lock().unwrap().get(key).filter(|(t, _)| t.elapsed() < ttl).map(|(_, v)| v.clone())
}
fn remember<T>(store: &Store<T>, key: String, v: T) {
    let mut m = store.lock().unwrap();
    if m.len() > 5000 { m.clear(); }
    m.insert(key, (Instant::now(), v));
}
/// [`remember`] for big values: at most `cap` entries; expired ones go first, then the oldest.
fn remember_capped<T>(store: &Store<T>, key: String, v: T, cap: usize, ttl: Duration) {
    let mut m = store.lock().unwrap();
    if !m.contains_key(&key) && m.len() >= cap {
        m.retain(|_, (t, _)| t.elapsed() < ttl);
        while m.len() >= cap {
            let Some(oldest) = m.iter().min_by_key(|(_, (t, _))| *t).map(|(k, _)| k.clone()) else { break };
            m.remove(&oldest);
        }
    }
    m.insert(key, (Instant::now(), v));
}

fn categories_store() -> &'static Store<Vec<Category>> { static S: OnceLock<Store<Vec<Category>>> = OnceLock::new(); S.get_or_init(Default::default) }
fn counterpart_store() -> &'static Store<Option<Hit>> { static S: OnceLock<Store<Option<Hit>>> = OnceLock::new(); S.get_or_init(Default::default) }
fn page_store() -> &'static Store<ProjectPage> { static S: OnceLock<Store<ProjectPage>> = OnceLock::new(); S.get_or_init(Default::default) }

const CATEGORIES_TTL: Duration = Duration::from_secs(6 * 3600);
const COUNTERPART_TTL: Duration = Duration::from_secs(3600);
/// Project pages (one per source, kind and project), so switching a page's source tabs is instant.
const PAGE_TTL: Duration = Duration::from_secs(600);
const PAGE_CAP: usize = 100;
/// How long a search waits for other-source lookups before showing what it has.
const ENRICH_BUDGET: Duration = Duration::from_millis(3500);

// ---------- tags ----------

/// A tag a source can filter by. `id` is what search takes (Modrinth's
/// category name, CurseForge's category id, a custom source's category).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Category {
    pub id: String,
    pub name: String,
    /// A heading for tags of one kind ("features", "resolutions", or a
    /// CurseForge parent category's name); None for plain categories.
    #[serde(default)]
    pub group: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceCategories { pub source: Source, pub categories: Vec<Category> }

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CategoryList {
    /// Enabled sources that have tags for the kind, in priority order.
    pub sources: Vec<SourceCategories>,
    pub notices: Vec<String>,
}

/// "game-mechanics" → "Game mechanics", "8x-" → "≤8x".
pub fn pretty_tag(s: &str) -> String {
    if let Some(r) = s.strip_suffix('-') { return format!("≤{r}"); }
    let t = s.replace(['-', '_'], " ");
    let mut c = t.chars();
    match c.next() { Some(f) => f.to_uppercase().chain(c).collect(), None => t }
}

fn modrinth_type(kind: Kind) -> &'static str {
    // Data packs use mod categories on Modrinth.
    match kind { Kind::Mod | Kind::DataPack => "mod", Kind::Modpack => "modpack", Kind::ResourcePack => "resourcepack", Kind::Shader => "shader" }
}

async fn modrinth_categories(http: &Http, kind: Kind) -> Result<Vec<Category>> {
    #[derive(Deserialize)] struct T { name: String, project_type: String, #[serde(default)] header: String }
    let all: Vec<T> = http.get_json(&format!("{MODRINTH}/tag/category")).await?;
    let want = modrinth_type(kind);
    let mut v: Vec<Category> = all.into_iter().filter(|t| t.project_type == want).map(|t| Category {
        name: pretty_tag(&t.name), id: t.name, group: Some(t.header).filter(|h| !h.is_empty() && h != "categories"),
    }).collect();
    v.sort_by(|a, b| a.group.cmp(&b.group).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(v)
}

async fn curseforge_categories(c: &curseforge::Client<'_>, kind: Kind) -> Result<Vec<Category>> {
    #[derive(Deserialize)] #[serde(rename_all = "camelCase")]
    struct C { id: u64, name: String, #[serde(default)] parent_category_id: Option<u64>, #[serde(default)] is_class: Option<bool> }
    let class = curseforge::class_id(kind);
    let r: curseforge::Data<Vec<C>> = c.get(&format!("/categories?gameId={}&classId={class}", curseforge::MINECRAFT)).await?;
    let names: HashMap<u64, String> = r.data.iter().map(|c| (c.id, c.name.clone())).collect();
    let mut v: Vec<Category> = r.data.iter().filter(|c| c.is_class != Some(true) && c.id != class as u64).map(|c| Category {
        id: c.id.to_string(), name: c.name.clone(),
        group: c.parent_category_id.filter(|p| *p != class as u64).and_then(|p| names.get(&p).cloned()),
    }).collect();
    v.sort_by(|a, b| a.group.cmp(&b.group).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(v)
}

// ---------- other-source lookups for search hits ----------

/// The sources a hit is on (its own and `others`).
fn sources_of(h: &Hit) -> impl Iterator<Item = &Source> { std::iter::once(&h.source).chain(h.others.iter().map(|o| &o.source)) }

/// Add `found` hits (looked up on other sources by slug) to the hits they're
/// the same project as (see [`same_project`]): into `others`, or as the main
/// entry when their source has a higher priority. Downloads are summed. A
/// found hit already on the page, matching several hits, or for a source a
/// hit already has, is left out.
pub fn attach_counterparts(mut hits: Vec<Hit>, found: Vec<Hit>, order: &[Source]) -> Vec<Hit> {
    let rank = |s: &Source| order.iter().position(|o| o == s).unwrap_or(usize::MAX);
    let present = |hits: &[Hit], s: &Source, id: &str| hits.iter().any(|h| (&h.source == s && h.id == id) || h.others.iter().any(|o| &o.source == s && o.id == id));
    for f in found {
        if present(&hits, &f.source, &f.id) { continue; }
        let matches: Vec<usize> = (0..hits.len()).filter(|&i| !sources_of(&hits[i]).any(|s| s == &f.source) && same_project(&hits[i], &f)).collect();
        let [i] = matches[..] else { continue };
        let h = &mut hits[i];
        let total = h.downloads + f.downloads;
        if rank(&f.source) < rank(&h.source) {
            let old = std::mem::replace(h, f);
            if h.author.is_empty() { h.author = old.author.clone(); }
            if h.icon.is_none() { h.icon = old.icon.clone(); }
            h.others = std::iter::once(HitRef { source: old.source, id: old.id, slug: old.slug, url: old.url, downloads: old.downloads - old.others.iter().map(|o| o.downloads).sum::<u64>() })
                .chain(old.others).collect();
        } else {
            h.others.push(HitRef { source: f.source, id: f.id, slug: f.slug, url: f.url, downloads: f.downloads });
        }
        h.others.sort_by_key(|o| rank(&o.source));
        h.downloads = total;
    }
    hits
}

/// The order a project page tries `refs` in: the configured source priority
/// (`order`, enabled sources highest first; others after, in the order given).
/// Modrinth and CurseForge are equal citizens, so neither goes first on its own.
pub fn page_order<'a>(refs: &'a [ProjectRef], order: &[Source]) -> Vec<&'a ProjectRef> {
    let mut v: Vec<&ProjectRef> = refs.iter().collect();
    v.sort_by_key(|r| order.iter().position(|o| *o == r.source).unwrap_or(usize::MAX));
    v
}

impl Content {
    /// Look up hits that are on only some sources on the other enabled ones
    /// (by slug), so a project shows every source it's on whatever page it
    /// was found on. Best effort: failures and slow sites just leave hits as they are.
    pub(crate) async fn enrich(&self, hits: Vec<Hit>, kind: Kind) -> Vec<Hit> {
        if hits.is_empty() || self.order.len() < 2 { return hits; }
        // Java hits only look for Java counterparts: a Horizon port is another project.
        let lookups = futures::future::join_all(self.order.iter().filter(|t| t.serves(Platform::Java) && **t != Source::Horizon).map(|target| {
            let slugs: Vec<String> = hits.iter().filter(|h| !sources_of(h).any(|s| s == target) && !h.slug.is_empty())
                .map(|h| h.slug.to_lowercase()).collect();
            self.counterparts(target, slugs, kind)
        }));
        let found = tokio::time::timeout(ENRICH_BUDGET, lookups).await.map(|v| v.into_iter().flatten().collect()).unwrap_or_default();
        attach_counterparts(hits, found, &self.order)
    }

    /// Look mod ids up as project slugs (also with `_` as `-`) on the enabled Java sources, in
    /// priority order: the first source with a matching slug wins. Ids not found are left out.
    pub async fn find_by_slugs(&self, ids: &[String], kind: Kind) -> Vec<(String, Hit)> {
        let variants = |id: &str| -> Vec<String> {
            let mut v = vec![id.to_lowercase(), id.to_lowercase().replace('_', "-")];
            v.dedup();
            v
        };
        let mut found: Vec<(String, Hit)> = vec![];
        for target in self.order.iter().filter(|t| t.serves(Platform::Java) && **t != Source::Horizon) {
            let left: Vec<&String> = ids.iter().filter(|id| !found.iter().any(|(f, _)| f == *id)).collect();
            if left.is_empty() { break; }
            let slugs: Vec<String> = left.iter().flat_map(|id| variants(id)).collect();
            let hits = self.counterparts(target, slugs, kind).await;
            for id in left {
                let v = variants(id);
                if let Some(h) = hits.iter().find(|h| v.iter().any(|s| h.slug.eq_ignore_ascii_case(s))) { found.push((id.clone(), h.clone())); }
            }
        }
        found
    }

    /// Projects of `kind` on `target` with these slugs (cached, including misses).
    async fn counterparts(&self, target: &Source, mut slugs: Vec<String>, kind: Kind) -> Vec<Hit> {
        slugs.sort(); slugs.dedup();
        let key = |s: &str| format!("{}|{kind:?}|{s}", target.key());
        let store = counterpart_store();
        let mut out = vec![];
        let mut todo = vec![];
        for s in slugs {
            match cached(store, &key(&s), COUNTERPART_TTL) { Some(h) => out.extend(h), None => todo.push(s) }
        }
        if todo.is_empty() { return out; }
        match target {
            Source::Modrinth => {
                for chunk in todo.chunks(100) {
                    let Ok(found) = modrinth_projects(&self.http, chunk, kind).await else { continue };
                    for s in chunk {
                        let h = found.iter().find(|h| h.slug.eq_ignore_ascii_case(s) || h.id == *s).cloned();
                        remember(store, key(s), h.clone());
                        out.extend(h);
                    }
                }
            }
            Source::CurseForge => {
                let Ok(cf) = self.cf() else { return out };
                let found: Vec<(String, Result<Option<Hit>>)> = futures::stream::iter(todo.into_iter().map(|s| {
                    let cf = &cf;
                    async move { let r = cf.by_slug(&s, kind).await; (s, r) }
                })).buffer_unordered(6).collect().await;
                for (s, r) in found {
                    // Errors aren't remembered, so the next search tries again.
                    let Ok(h) = r else { continue };
                    remember(store, key(&s), h.clone());
                    out.extend(h);
                }
            }
            Source::Custom(id) => {
                let Ok(snap) = self.snapshot(id).await else { return out };
                let page = self.custom_page(id);
                out.extend(todo.iter().filter_map(|s| snap.hit_of_kind(target, &page, s, kind)).filter(|h| h.platform == Platform::Java));
            }
            Source::Horizon => {}
        }
        out
    }

    // ---------- tags ----------

    /// Tags each enabled source offers for `kind` (cached for a few hours).
    pub async fn categories(&self, kind: Kind) -> CategoryList {
        let rs = futures::future::join_all(self.order.iter().map(|s| self.categories_of(s, kind))).await;
        let mut out = CategoryList::default();
        for (s, r) in self.order.iter().zip(rs) {
            match r {
                Ok(c) if !c.is_empty() => out.sources.push(SourceCategories { source: s.clone(), categories: c }),
                Ok(_) => {}
                Err(e) => out.notices.push(prefixed(&self.name_of(s), e)),
            }
        }
        out
    }

    async fn categories_of(&self, s: &Source, kind: Kind) -> Result<Vec<Category>> {
        if let Source::Custom(id) = s {
            let snap = self.snapshot(id).await?;
            return Ok(snap.categories(kind).into_iter().map(|c| Category { name: pretty_tag(&c), id: c, group: None }).collect());
        }
        if *s == Source::Horizon {
            let reg = self.horizon_registry().await?;
            return Ok(reg.index.categories(kind).into_iter().map(|c| Category { name: pretty_tag(&c), id: c, group: None }).collect());
        }
        let key = format!("{}|{kind:?}", s.key());
        if let Some(c) = cached(categories_store(), &key, CATEGORIES_TTL) { return Ok(c); }
        let c = match s {
            Source::Modrinth => modrinth_categories(&self.http, kind).await?,
            _ => curseforge_categories(&self.cf()?, kind).await?,
        };
        remember(categories_store(), key, c.clone());
        Ok(c)
    }

    // ---------- project pages ----------

    /// A project's page from the first of `refs` that can give one, in the
    /// configured source priority (see [`page_order`]); one ref means that
    /// source only (the project page's source tabs). Pages are cached for a
    /// while; failures aren't.
    pub async fn project_page(&self, refs: &[ProjectRef], kind: Kind) -> Result<ProjectPage> {
        let mut errors = vec![];
        for r in page_order(refs, &self.order) {
            let key = format!("{}|{kind:?}|{}", r.source.key(), r.id);
            let page = match cached(page_store(), &key, PAGE_TTL) {
                Some(p) => Ok(p),
                None => {
                    let p = match &r.source {
                        Source::Modrinth => modrinth_page(&self.http, &r.id, kind).await,
                        Source::CurseForge => match self.cf() { Ok(cf) => cf.page(&r.id).await, Err(e) => Err(e) },
                        Source::Custom(id) => self.custom_project_page(&r.source, id, &r.id).await,
                        Source::Horizon => self.horizon_project_page(&r.id).await,
                    };
                    if let Ok(p) = &p { remember_capped(page_store(), key, p.clone(), PAGE_CAP, PAGE_TTL); }
                    p
                }
            };
            match page {
                Ok(mut p) => { p.notices = errors; return Ok(p); }
                Err(e) => errors.push(prefixed(&self.name_of(&r.source), e)),
            }
        }
        Err(Error::Other(errors.into_iter().next().unwrap_or_else(|| "There's nothing to show for this project.".into())))
    }

    async fn custom_project_page(&self, source: &Source, id: &str, project: &str) -> Result<ProjectPage> {
        self.snapshot(id).await?.project_page(source, &self.name_of(source), project)
    }

    async fn horizon_project_page(&self, project: &str) -> Result<ProjectPage> {
        let reg = self.horizon_registry().await?;
        let p = reg.index.project(project).ok_or_else(|| Error::Other("Horizon's registry doesn't have this project any more.".into()))?;
        let hit = reg.index.hit(p);
        let mut links = vec![Link { kind: "website".into(), url: hit.url.clone() }];
        if p.source.starts_with("https://") { links.push(Link { kind: "source".into(), url: p.source.clone() }); }
        let published = p.versions.iter().map(|v| v.published.as_str()).filter(|d| !d.is_empty()).min().unwrap_or("").to_string();
        let updated = p.versions.iter().map(|v| v.published.as_str()).max().unwrap_or(p.updated.as_str()).to_string();
        let mut notices = vec![];
        if p.kind == "native-mod" {
            notices.push("A native mod: Rust code the game is built with on this computer before it runs (a one-time build that takes a while). It runs with your rights, outside any sandbox.".into());
        }
        if p.key.as_deref().is_none_or(|k| k.trim().is_empty()) { notices.push("Its author doesn't sign its files.".into()); }
        Ok(ProjectPage {
            source: Source::Horizon, id: p.id.clone(), slug: p.id.clone(), title: hit.title, summary: p.summary.clone(), author: hit.author, icon: hit.icon,
            body: p.description.clone(), body_format: "markdown".into(),
            gallery: p.screenshots.iter().filter(|u| u.starts_with("https://")).map(|u| GalleryImage { url: u.clone(), thumbnail: u.clone(), title: String::new(), description: String::new() }).collect(),
            links, categories: p.categories.iter().map(|c| pretty_tag(c)).collect(), downloads: p.downloads, followers: (p.stars > 0).then_some(p.stars),
            published, updated,
            license: (!p.license.is_empty()).then(|| License { id: p.license.clone(), name: String::new(), url: None }),
            client_side: None, server_side: None, notices,
        })
    }

    /// A version's changelog; None when it has none.
    pub async fn changelog(&self, source: &Source, project: &str, version: &str) -> Result<Option<RichText>> {
        let (text, format) = match source {
            Source::Modrinth => {
                #[derive(Deserialize)] struct V { #[serde(default)] changelog: Option<String> }
                let v: V = self.http.get_json(&format!("{MODRINTH}/version/{}", enc(version))).await?;
                (v.changelog.unwrap_or_default(), "markdown")
            }
            Source::CurseForge => {
                let r: curseforge::Data<String> = self.cf()?.get(&format!("/mods/{}/files/{}/changelog", enc(project), enc(version))).await?;
                (r.data, "html")
            }
            Source::Custom(id) => (self.snapshot(id).await?.changelog(project, version).unwrap_or_default(), "markdown"),
            Source::Horizon => {
                let reg = self.horizon_registry().await?;
                let text = reg.index.project(project).and_then(|p| p.versions.iter().find(|v| v.version == version)).map(|v| v.changelog.clone()).unwrap_or_default();
                (text, "markdown")
            }
        };
        Ok(Some(RichText { text, format: format.into() }).filter(|r| !r.text.trim().is_empty()))
    }

    // ---------- which instances a project fits ----------

    /// Versions of a project fitting a Minecraft version and/or loader (any
    /// when None), from every source in `refs`, newest first.
    pub async fn filtered_versions(&self, refs: &[ProjectRef], minecraft: Option<&str>, loader: Option<LoaderKind>, kind: Kind) -> VersionList {
        let platform = if loader == Some(LoaderKind::Horizon) || (!refs.is_empty() && refs.iter().all(|r| r.source == Source::Horizon)) { Platform::Horizon } else { Platform::Java };
        let compat = (minecraft.is_some() || loader.is_some()).then_some(Compat { minecraft, loader: loader.filter(|l| *l != LoaderKind::Vanilla), platform });
        let rs = futures::future::join_all(refs.iter().map(|r| self.versions_with(&r.source, &r.id, compat, kind))).await;
        self.merge_versions(refs, rs)
    }

    async fn versions_with(&self, source: &Source, project: &str, compat: Option<Compat<'_>>, kind: Kind) -> Result<Vec<FileRef>> {
        match source {
            Source::Modrinth => super::pager::modrinth_versions(self, project, compat, kind).await,
            Source::CurseForge => self.cf()?.files(project, compat).await,
            Source::Custom(id) => self.snapshot(id).await?.versions(source, &self.custom_page(id), project, compat, kind),
            Source::Horizon => {
                let reg = self.horizon_registry().await?;
                reg.index.versions(project, compat.and_then(|c| c.minecraft), &self.horizon_support(None))
            }
        }
    }

    fn merge_versions(&self, refs: &[ProjectRef], rs: Vec<Result<Vec<FileRef>>>) -> VersionList {
        let mut out = VersionList::default();
        let mut seen = std::collections::HashSet::new();
        for (r, res) in refs.iter().zip(rs) {
            match res {
                Ok(v) => out.versions.extend(v.into_iter().filter(|f| seen.insert((f.source.clone(), f.version_id.clone())))),
                Err(e) => { let n = prefixed(&self.name_of(&r.source), e); if !out.notices.contains(&n) { out.notices.push(n); } }
            }
        }
        sort_newest_first(&mut out.versions);
        out
    }

    /// For every instance: the version of the project it would get (the
    /// newest fitting one from the highest-priority source that has one) and
    /// what's installed. With `version`, only that version is considered.
    pub async fn compatible(&self, paths: &Paths, instances: &[Instance], refs: &[ProjectRef], kind: Kind, version: Option<FileRef>) -> Compatibility {
        let list = match version {
            Some(v) => VersionList { versions: vec![v], notices: vec![] },
            None => {
                // CurseForge lists 50 files at a time: also ask per Minecraft version (and loader) the instances use.
                let mut pairs: Vec<Pair> = instances.iter()
                    .map(|i| (i.minecraft.clone(), Some(i.loader.kind).filter(|l| kind == Kind::Mod && *l != LoaderKind::Vanilla))).collect();
                pairs.sort_by_key(|(m, l)| (m.clone(), l.and_then(loader_slug)));
                pairs.dedup_by_key(|(m, l)| (m.clone(), l.and_then(loader_slug)));
                let mut jobs: Vec<(usize, Option<Pair>)> = vec![];
                for (n, r) in refs.iter().enumerate() {
                    jobs.push((n, None));
                    if r.source == Source::CurseForge { jobs.extend(pairs.iter().map(|p| (n, Some(p.clone())))); }
                }
                let results: Vec<(usize, Result<Vec<FileRef>>)> = futures::stream::iter(jobs.into_iter().map(|(n, pair)| async move {
                    let r = &refs[n];
                    let compat = pair.as_ref().map(|(m, l)| Compat { minecraft: Some(m.as_str()), loader: *l, platform: Platform::of(l.unwrap_or(LoaderKind::Vanilla)) });
                    (n, self.versions_with(&r.source, &r.id, compat, kind).await)
                })).buffer_unordered(6).collect().await;
                // Per source: every list that worked, or the first error when none did.
                let mut per: Vec<Vec<Result<Vec<FileRef>>>> = refs.iter().map(|_| vec![]).collect();
                for (n, r) in results { per[n].push(r); }
                let per: Vec<Result<Vec<FileRef>>> = per.into_iter().map(|rs| {
                    if rs.iter().any(|r| r.is_ok()) { Ok(rs.into_iter().filter_map(|r| r.ok()).flatten().collect()) }
                    else { rs.into_iter().next().unwrap_or(Ok(vec![])) }
                }).collect();
                self.merge_versions(refs, per)
            }
        };
        let instances = instances.iter().map(|i| {
            let manifest = Manifest::load(paths, i);
            let installed = manifest.items.iter().find(|it| it.kind == kind && refs.iter().any(|r| r.source == it.source && r.id == it.project_id))
                .map(|it| InstalledRef { source: it.source.clone(), version_id: it.version_id.clone(), version_name: it.version_name.clone() });
            InstanceFit { instance: i.id.clone(), file: best_for(&list.versions, &i.minecraft, i.loader.kind, kind, &self.order).cloned(), installed }
        }).collect();
        // Only what "new instance with this" needs: huge projects have thousands of versions.
        Compatibility { instances, versions: newest_per_target(list.versions), notices: list.notices }
    }
}

/// The newest version (of `versions`, newest first) for every (Minecraft version, loader)
/// pair any of them names, in order: what the UI picks "new instance with this" from
/// (`newestTarget`) gets the same answer as from the whole list.
pub fn newest_per_target(versions: Vec<FileRef>) -> Vec<FileRef> {
    let mut seen: std::collections::HashSet<(String, String)> = std::collections::HashSet::new();
    versions.into_iter().filter(|f| {
        let loaders: Vec<String> = if f.loaders.is_empty() { vec![String::new()] } else { f.loaders.iter().map(|l| l.to_lowercase()).collect() };
        let gvs: Vec<&str> = if f.game_versions.is_empty() { vec![""] } else { f.game_versions.iter().map(String::as_str).collect() };
        let mut new = false;
        for g in &gvs { for l in &loaders { new |= seen.insert((g.to_string(), l.clone())); } }
        new
    }).collect()
}

/// Whether version `f` works in an instance of `minecraft` with `loader`:
/// the Minecraft version is listed (or none are) and, for mods, the loader
/// is (Quilt runs Fabric mods; vanilla runs none).
pub fn fits(f: &FileRef, minecraft: &str, loader: LoaderKind, kind: Kind) -> bool {
    if kind == Kind::Modpack { return false; }
    // Java and Horizon content don't mix (Java resource packs work in Horizon too).
    let content = if f.loaders.iter().any(|l| l.eq_ignore_ascii_case("horizon")) { Platform::Horizon } else { Platform::Java };
    if !platform_fits(content, Platform::of(loader), kind) { return false; }
    if !f.game_versions.is_empty() && !f.game_versions.iter().any(|v| v == minecraft) { return false; }
    if kind != Kind::Mod { return true; }
    let Some(slug) = loader_slug(loader) else { return false };
    let has = |l: &str| f.loaders.iter().any(|x| x.eq_ignore_ascii_case(l));
    f.loaders.is_empty() || has(slug) || (loader == LoaderKind::Quilt && has("fabric"))
}

/// The version an instance would get out of `versions` (newest first): the
/// newest fitting one from the highest-priority source (by `order`) that has one.
pub fn best_for<'a>(versions: &'a [FileRef], minecraft: &str, loader: LoaderKind, kind: Kind, order: &[Source]) -> Option<&'a FileRef> {
    let rank = |s: &Source| order.iter().position(|o| o == s).unwrap_or(usize::MAX);
    let fitting = versions.iter().filter(|f| fits(f, minecraft, loader, kind));
    let best = fitting.clone().map(|f| rank(&f.source)).min()?;
    fitting.into_iter().find(|f| rank(&f.source) == best)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledRef { pub source: Source, pub version_id: String, pub version_name: String }

/// One instance and a project: what it would install, and what it has.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstanceFit {
    pub instance: String,
    /// None when no version fits the instance.
    pub file: Option<FileRef>,
    pub installed: Option<InstalledRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Compatibility {
    pub instances: Vec<InstanceFit>,
    /// Every version looked at, newest first (for "new instance with this").
    pub versions: Vec<FileRef>,
    pub notices: Vec<String>,
}

/// Markdown (Modrinth, custom sources) or HTML (CurseForge) text, unsanitized.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RichText { pub text: String, pub format: String }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GalleryImage { pub url: String, pub thumbnail: String, pub title: String, pub description: String }

/// `kind`: "website", "source", "issues", "wiki", "discord" or "donation".
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Link { pub kind: String, pub url: String }

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct License { pub id: String, pub name: String, pub url: Option<String> }

/// What a project page shows, from one source (see [`Content::project_page`]).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectPage {
    pub source: Source,
    pub id: String,
    pub slug: String,
    pub title: String,
    pub summary: String,
    pub author: String,
    pub icon: Option<String>,
    /// The description, unsanitized: the UI sanitizes it.
    pub body: String,
    /// "markdown" or "html".
    pub body_format: String,
    pub gallery: Vec<GalleryImage>,
    pub links: Vec<Link>,
    pub categories: Vec<String>,
    pub downloads: u64,
    pub followers: Option<u64>,
    pub published: String,
    pub updated: String,
    pub license: Option<License>,
    pub client_side: Option<String>,
    pub server_side: Option<String>,
    /// Sources tried first that failed.
    pub notices: Vec<String>,
}

// ---------- Modrinth ----------

#[derive(Deserialize)]
struct MProject {
    id: String, slug: String, title: String, #[serde(default)] description: String, #[serde(default)] icon_url: Option<String>,
    #[serde(default)] downloads: u64, project_type: String, #[serde(default)] loaders: Vec<String>,
}

fn modrinth_kind_ok(p: &MProject, kind: Kind) -> bool {
    let datapack = p.project_type == "datapack" || p.loaders.iter().any(|l| l == "datapack");
    match kind {
        Kind::DataPack => datapack,
        Kind::Mod => p.project_type == "mod" && !(datapack && p.loaders.iter().all(|l| l == "datapack")),
        k => p.project_type == modrinth_type(k),
    }
}

/// Projects by slug or id, as hits (no author: Modrinth's project has a team instead).
async fn modrinth_projects(http: &Http, slugs: &[String], kind: Kind) -> Result<Vec<Hit>> {
    let ps: Vec<MProject> = http.get_json(&format!("{MODRINTH}/projects?ids={}", enc(&serde_json::to_string(slugs).unwrap()))).await?;
    Ok(ps.into_iter().filter(|p| modrinth_kind_ok(p, kind)).map(|p| Hit {
        source: Source::Modrinth,
        url: format!("https://modrinth.com/{}/{}", if kind == Kind::DataPack { "datapack" } else { p.project_type.as_str() }, p.slug),
        id: p.id, slug: p.slug, title: p.title, summary: p.description, author: String::new(), icon: p.icon_url, downloads: p.downloads, others: vec![], platform: crate::content::Platform::Java, native: false,
    }).collect())
}

async fn modrinth_page(http: &Http, project: &str, kind: Kind) -> Result<ProjectPage> {
    #[derive(Deserialize)] struct G { url: String, #[serde(default)] raw_url: Option<String>, #[serde(default)] title: Option<String>, #[serde(default)] description: Option<String>, #[serde(default)] ordering: i64, #[serde(default)] featured: bool }
    #[derive(Deserialize)] struct D { url: String }
    #[derive(Deserialize)] struct L { #[serde(default)] id: String, #[serde(default)] name: String, #[serde(default)] url: Option<String> }
    #[derive(Deserialize)]
    struct P {
        id: String, slug: String, title: String, #[serde(default)] description: String, #[serde(default)] body: String, #[serde(default)] icon_url: Option<String>,
        #[serde(default)] gallery: Vec<G>, #[serde(default)] issues_url: Option<String>, #[serde(default)] source_url: Option<String>,
        #[serde(default)] wiki_url: Option<String>, #[serde(default)] discord_url: Option<String>, #[serde(default)] donation_urls: Vec<D>,
        #[serde(default)] license: Option<L>, #[serde(default)] downloads: u64, #[serde(default)] followers: Option<u64>,
        #[serde(default)] published: String, #[serde(default)] updated: String, #[serde(default)] categories: Vec<String>,
        #[serde(default)] client_side: Option<String>, #[serde(default)] server_side: Option<String>,
    }
    #[derive(Deserialize)] struct U { username: String }
    #[derive(Deserialize)] struct M { user: U, #[serde(default)] role: String, #[serde(default)] is_owner: Option<bool> }
    let (purl, murl) = (format!("{MODRINTH}/project/{}", enc(project)), format!("{MODRINTH}/project/{}/members", enc(project)));
    let (p, members) = futures::join!(http.get_json::<P>(&purl), http.get_json::<Vec<M>>(&murl));
    let p = p?;
    let author = members.ok().and_then(|m| {
        m.iter().find(|m| m.is_owner == Some(true)).or_else(|| m.iter().find(|m| m.role.eq_ignore_ascii_case("owner"))).or(m.first()).map(|m| m.user.username.clone())
    }).unwrap_or_default();
    let mut gallery = p.gallery;
    gallery.sort_by_key(|g| (!g.featured, g.ordering));
    let https = |u: Option<String>| u.filter(|u| u.starts_with("https://"));
    let mut links = vec![];
    for (kind, u) in [("source", p.source_url), ("issues", p.issues_url), ("wiki", p.wiki_url), ("discord", p.discord_url)] {
        if let Some(u) = https(u) { links.push(Link { kind: kind.into(), url: u }); }
    }
    links.extend(p.donation_urls.into_iter().filter_map(|d| https(Some(d.url))).map(|url| Link { kind: "donation".into(), url }));
    let _ = kind;
    Ok(ProjectPage {
        source: Source::Modrinth, id: p.id, slug: p.slug, title: p.title, summary: p.description, author, icon: p.icon_url,
        body: p.body, body_format: "markdown".into(),
        gallery: gallery.into_iter().map(|g| GalleryImage { thumbnail: g.url.clone(), url: g.raw_url.unwrap_or(g.url), title: g.title.unwrap_or_default(), description: g.description.unwrap_or_default() }).collect(),
        links, categories: p.categories.iter().map(|c| pretty_tag(c)).collect(), downloads: p.downloads, followers: p.followers,
        published: p.published, updated: p.updated,
        license: p.license.filter(|l| !l.id.is_empty() || !l.name.is_empty()).map(|l| License { id: l.id, name: l.name, url: l.url }),
        client_side: p.client_side, server_side: p.server_side, notices: vec![],
    })
}

// ---------- CurseForge ----------

impl curseforge::Client<'_> {
    /// The project with this slug, if it's of `kind`.
    pub(crate) async fn by_slug(&self, slug: &str, kind: Kind) -> Result<Option<Hit>> {
        let r: curseforge::Data<Vec<curseforge::Mod>> = self.get(&format!("/mods/search?gameId={}&classId={}&slug={}", curseforge::MINECRAFT, curseforge::class_id(kind), enc(slug))).await?;
        Ok(r.data.into_iter().find(|m| m.slug.eq_ignore_ascii_case(slug)).map(curseforge::hit))
    }

    /// A project page: the project and its HTML description.
    pub(crate) async fn page(&self, project: &str) -> Result<ProjectPage> {
        #[derive(Deserialize)] #[serde(rename_all = "camelCase")]
        struct Links { #[serde(default)] website_url: Option<String>, #[serde(default)] wiki_url: Option<String>, #[serde(default)] issues_url: Option<String>, #[serde(default)] source_url: Option<String> }
        #[derive(Deserialize)] #[serde(rename_all = "camelCase")]
        struct Shot { #[serde(default)] title: String, #[serde(default)] description: String, #[serde(default)] thumbnail_url: String, url: String }
        #[derive(Deserialize)] struct Cat { name: String }
        #[derive(Deserialize)] #[serde(rename_all = "camelCase")]
        struct M {
            id: u64, name: String, slug: String, #[serde(default)] summary: String, #[serde(default)] download_count: f64,
            #[serde(default)] logo: Option<curseforge::Logo>, #[serde(default)] authors: Vec<curseforge::Author>, #[serde(default)] links: Option<Links>,
            #[serde(default)] screenshots: Vec<Shot>, #[serde(default)] categories: Vec<Cat>, #[serde(default)] date_created: String, #[serde(default)] date_modified: String,
        }
        let (mp, dp) = (format!("/mods/{}", enc(project)), format!("/mods/{}/description", enc(project)));
        let (m, d) = futures::join!(self.get::<M>(&mp), self.get::<String>(&dp));
        let m = m?.data;
        let https = |u: Option<String>| u.filter(|u| u.starts_with("https://"));
        let mut links = vec![];
        if let Some(l) = m.links {
            for (kind, u) in [("source", l.source_url), ("issues", l.issues_url), ("wiki", l.wiki_url)] {
                if let Some(u) = https(u) { links.push(Link { kind: kind.into(), url: u }); }
            }
            // The website link is CurseForge's own page; the UI links it as "CurseForge".
            let _ = l.website_url;
        }
        Ok(ProjectPage {
            source: Source::CurseForge, id: m.id.to_string(), slug: m.slug, title: m.name, summary: m.summary,
            author: m.authors.first().map(|a| a.name.clone()).unwrap_or_default(), icon: m.logo.and_then(|l| l.thumbnail_url),
            body: d.map(|d| d.data).unwrap_or_default(), body_format: "html".into(),
            gallery: m.screenshots.into_iter().filter(|s| s.url.starts_with("https://")).map(|s| GalleryImage {
                thumbnail: if s.thumbnail_url.starts_with("https://") { s.thumbnail_url } else { s.url.clone() }, url: s.url, title: s.title, description: s.description,
            }).collect(),
            links, categories: m.categories.into_iter().map(|c| c.name).collect(), downloads: m.download_count as u64, followers: None,
            published: m.date_created, updated: m.date_modified, license: None, client_side: None, server_side: None, notices: vec![],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(source: Source, id: &str, slug: &str, title: &str, author: &str, downloads: u64) -> Hit {
        Hit { source, id: id.into(), slug: slug.into(), title: title.into(), summary: String::new(), author: author.into(),
              icon: None, downloads, url: format!("https://x/{slug}"), others: vec![], platform: crate::content::Platform::Java, native: false }
    }
    const MR: Source = Source::Modrinth;
    const CF: Source = Source::CurseForge;

    #[test]
    fn counterpart_joins_a_one_source_hit() {
        // JEI only made CurseForge's page; looking it up on Modrinth finds the same project.
        let hits = vec![hit(CF, "238222", "jei", "Just Enough Items (JEI)", "mezz", 400), hit(CF, "1", "other", "Other", "x", 5)];
        let found = vec![hit(MR, "u6dRKJwZ", "jei", "Just Enough Items (JEI)", "", 90)];
        let g = attach_counterparts(hits, found, &[MR, CF]);
        assert_eq!(g.len(), 2);
        // Modrinth comes first in the order, so it becomes the main entry; the author is kept.
        assert_eq!((g[0].source.clone(), g[0].id.as_str(), g[0].downloads, g[0].author.as_str()), (MR, "u6dRKJwZ", 490, "mezz"));
        assert_eq!((g[0].others[0].source.clone(), g[0].others[0].id.as_str(), g[0].others[0].downloads), (CF, "238222", 400));
        assert!(g[1].others.is_empty());
        // With CurseForge first, it stays the main entry.
        let g = attach_counterparts(vec![hit(CF, "238222", "jei", "Just Enough Items", "mezz", 400)], vec![hit(MR, "u6dRKJwZ", "jei", "Just Enough Items (JEI)", "", 90)], &[CF, MR]);
        assert_eq!((g[0].source.clone(), g[0].downloads, g[0].others.len()), (CF, 490, 1));
    }

    #[test]
    fn counterpart_keeps_existing_others_and_sums() {
        let fr = Source::Custom("friends".into());
        let mut main = hit(MR, "AANobbMI", "sodium", "Sodium", "jellysquid3", 150);
        main.others.push(HitRef { source: fr.clone(), id: "sodium".into(), slug: "sodium".into(), url: String::new(), downloads: 50 });
        let g = attach_counterparts(vec![main], vec![hit(CF, "394468", "sodium", "Sodium", "JellySquid", 40)], &[CF, MR, fr.clone()]);
        assert_eq!((g[0].source.clone(), g[0].downloads), (CF, 190));
        let others: Vec<(Source, u64)> = g[0].others.iter().map(|o| (o.source.clone(), o.downloads)).collect();
        assert_eq!(others, [(MR, 100), (fr, 50)]);
    }

    #[test]
    fn counterpart_is_strict() {
        // Different title: not the same project.
        let g = attach_counterparts(vec![hit(CF, "1", "create", "Create", "simibubi", 1)], vec![hit(MR, "2", "create", "Create Fabric", "", 1)], &[MR, CF]);
        assert!(g[0].others.is_empty() && g[0].source == CF);
        // Already on the page: not added twice.
        let g = attach_counterparts(vec![hit(CF, "1", "x", "X", "me", 1), hit(MR, "2", "x", "X", "me", 1)], vec![hit(MR, "2", "x", "X", "", 1)], &[MR, CF]);
        assert!(g.iter().all(|h| h.others.is_empty()));
        // Matches two hits: ambiguous, left out.
        let g = attach_counterparts(vec![hit(CF, "1", "x", "X", "me", 1), hit(CF, "3", "x", "X", "me", 1)], vec![hit(MR, "2", "x", "X", "", 1)], &[MR, CF]);
        assert!(g.iter().all(|h| h.others.is_empty()));
        // A hit that already has that source isn't given a second one.
        let mut h = hit(CF, "1", "x", "X", "me", 1);
        h.others.push(HitRef { source: MR, id: "9".into(), slug: "x".into(), url: String::new(), downloads: 1 });
        let g = attach_counterparts(vec![h], vec![hit(MR, "2", "x", "X", "", 1)], &[MR, CF]);
        assert_eq!(g[0].others.len(), 1);
    }

    fn file(source: Source, id: &str, published: &str, mc: &[&str], loaders: &[&str]) -> FileRef {
        FileRef { source, project_id: "p".into(), version_id: id.into(), version_name: id.into(), filename: format!("{id}.jar"), url: Some("u".into()),
                  sha1: None, size: None, required_deps: vec![], page: String::new(), published: published.into(),
                  game_versions: mc.iter().map(|s| s.to_string()).collect(), loaders: loaders.iter().map(|s| s.to_string()).collect(),
                  sha512: None, external_deps: vec![], sha256: None, native: false }
    }

    #[test]
    fn fits_checks_minecraft_and_loader() {
        let f = file(MR, "a", "", &["1.21.4", "1.21.5"], &["fabric"]);
        assert!(fits(&f, "1.21.4", LoaderKind::Fabric, Kind::Mod));
        assert!(fits(&f, "1.21.4", LoaderKind::Quilt, Kind::Mod), "Quilt runs Fabric mods");
        assert!(!fits(&f, "1.21.4", LoaderKind::Forge, Kind::Mod));
        assert!(!fits(&f, "1.21.4", LoaderKind::Vanilla, Kind::Mod), "vanilla can't load mods");
        assert!(!fits(&f, "1.20.1", LoaderKind::Fabric, Kind::Mod));
        // Packs only care about the Minecraft version.
        let p = file(CF, "b", "", &["1.21.4"], &[]);
        assert!(fits(&p, "1.21.4", LoaderKind::Vanilla, Kind::ResourcePack));
        assert!(fits(&p, "1.21.4", LoaderKind::Forge, Kind::Shader));
        assert!(!fits(&p, "1.21.1", LoaderKind::Vanilla, Kind::DataPack));
        // Fabric mods don't run on Quilt's sibling the other way round.
        assert!(!fits(&file(MR, "c", "", &["1.21.4"], &["quilt"]), "1.21.4", LoaderKind::Fabric, Kind::Mod));
        assert!(!fits(&p, "1.21.4", LoaderKind::Fabric, Kind::Modpack));
    }

    #[test]
    fn best_for_prefers_source_order_then_newest() {
        let vs = vec![
            file(CF, "cf-new", "2025-03-01T00:00:00Z", &["1.21.4"], &["fabric"]),
            file(MR, "mr-new", "2025-02-01T00:00:00Z", &["1.21.4"], &["fabric"]),
            file(MR, "mr-forge", "2025-01-15T00:00:00Z", &["1.21.4"], &["forge"]),
            file(MR, "mr-old", "2025-01-01T00:00:00Z", &["1.20.1"], &["fabric", "forge"]),
            file(CF, "cf-old", "2024-12-01T00:00:00Z", &["1.20.1"], &["forge"]),
        ];
        let order = [MR, CF];
        assert_eq!(best_for(&vs, "1.21.4", LoaderKind::Fabric, Kind::Mod, &order).unwrap().version_id, "mr-new");
        assert_eq!(best_for(&vs, "1.21.4", LoaderKind::Forge, Kind::Mod, &order).unwrap().version_id, "mr-forge");
        assert_eq!(best_for(&vs, "1.20.1", LoaderKind::Forge, Kind::Mod, &order).unwrap().version_id, "mr-old");
        assert_eq!(best_for(&vs, "1.21.4", LoaderKind::Fabric, Kind::Mod, &[CF, MR]).unwrap().version_id, "cf-new");
        assert!(best_for(&vs, "1.19.2", LoaderKind::Fabric, Kind::Mod, &order).is_none());
        assert!(best_for(&vs, "1.21.4", LoaderKind::NeoForge, Kind::Mod, &order).is_none());
    }

    #[test]
    fn newest_per_target_keeps_one_per_pair() {
        let vs = vec![
            file(MR, "a", "2025-03-01T00:00:00Z", &["1.21.4"], &["fabric"]),
            file(MR, "b", "2025-02-01T00:00:00Z", &["1.21.4"], &["fabric"]),
            file(MR, "c", "2025-01-15T00:00:00Z", &["1.21.4", "1.21.3"], &["fabric", "forge"]),
            file(CF, "d", "2025-01-01T00:00:00Z", &["1.21.3"], &["Forge"]),
            file(CF, "e", "2024-12-01T00:00:00Z", &[], &[]),
        ];
        let kept: Vec<String> = newest_per_target(vs).into_iter().map(|f| f.version_id).collect();
        assert_eq!(kept, ["a", "c", "e"]);
    }

    #[test]
    fn pages_follow_the_source_priority() {
        let fr = Source::Custom("friends".into());
        let r = |s: &Source, id: &str| ProjectRef { source: s.clone(), id: id.into() };
        let refs = [r(&MR, "a"), r(&fr, "b"), r(&CF, "c")];
        let ids = |order: &[Source]| page_order(&refs, order).into_iter().map(|r| r.id.as_str()).collect::<Vec<_>>();
        assert_eq!(ids(&[MR, CF, fr.clone()]), ["a", "c", "b"]);
        // CurseForge first in Settings: its page comes first, not Modrinth's.
        assert_eq!(ids(&[CF, MR, fr.clone()]), ["c", "a", "b"]);
        assert_eq!(ids(&[fr.clone(), CF, MR]), ["b", "c", "a"]);
        // Sources that aren't enabled go last, in the order given.
        assert_eq!(ids(&[CF]), ["c", "a", "b"]);
        assert!(page_order(&[], &[MR]).is_empty());
    }

    #[test]
    fn capped_store_drops_the_oldest() {
        let store: Store<u32> = Default::default();
        let ttl = Duration::from_secs(60);
        for n in 0..5 { remember_capped(&store, format!("k{n}"), n, 3, ttl); std::thread::sleep(Duration::from_millis(2)); }
        let m = store.lock().unwrap();
        assert_eq!(m.len(), 3);
        assert!(m.contains_key("k2") && m.contains_key("k3") && m.contains_key("k4"));
        drop(m);
        // Replacing a key that's there doesn't evict anything.
        remember_capped(&store, "k4".into(), 40, 3, ttl);
        assert_eq!(store.lock().unwrap().len(), 3);
        assert_eq!(cached(&store, "k4", ttl), Some(40));
    }

    #[test]
    fn pretty_tags() {
        assert_eq!(pretty_tag("game-mechanics"), "Game mechanics");
        assert_eq!(pretty_tag("8x-"), "≤8x");
        assert_eq!(pretty_tag("worldgen"), "Worldgen");
    }

    #[test]
    fn searched_sources() {
        let fr = Source::Custom("friends".into());
        let order = [MR, CF, fr.clone()];
        let mut q = crate::content::SearchQuery::new("", Kind::Mod);
        assert_eq!(q.searched(&order), order);
        q.sources = Some(vec![CF, fr.clone()]);
        assert_eq!(q.searched(&order), [CF, fr.clone()]);
        // Tags from one source: only that source.
        q.sources = None;
        q.categories.insert(MR, vec!["optimization".into()]);
        q.categories.insert(CF, vec![]);
        assert_eq!(q.searched(&order), [MR]);
        q.sources = Some(vec![CF]);
        assert!(q.searched(&order).is_empty());
    }
}
