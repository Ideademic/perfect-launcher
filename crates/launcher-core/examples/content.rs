//! cargo run --example content [-- <curseforge-key>]
//! Searches both sites, installs Sodium (+deps) into a Fabric 1.21.4 instance,
//! and imports a Modrinth modpack. Uses ./smoke-data.
use launcher_core::content::*;
use launcher_core::instance::*;
use launcher_core::*;

#[tokio::main]
async fn main() -> Result<()> {
    let paths = paths::Paths::new(std::env::current_dir().unwrap().join("smoke-data"));
    let c = Content::new(http::Http::new(), std::env::args().nth(1));

    let q = SearchQuery { text: "sodium".into(), kind: Kind::Mod, minecraft: Some("1.21.4".into()), loader: Some(LoaderKind::Fabric), offset: 0, limit: 5, sort: None, sources: None, categories: Default::default(), platform: Default::default() };
    let r = c.search(&q).await;
    println!("search: total={} notices={:?}", r.total, r.notices);
    for h in &r.hits {
        println!("  [{:?}] {} by {} ({} downloads) {}", h.source, h.title, h.author, h.downloads, h.id);
        for o in &h.others { println!("      also [{:?}] {} ({} downloads) {}", o.source, o.slug, o.downloads, o.id); }
    }
    for text in ["jei", "jade", "create", "waystones"] {
        let r = c.search(&SearchQuery { text: text.into(), kind: Kind::Mod, minecraft: None, loader: None, offset: 0, limit: 20, sort: None, sources: None, categories: Default::default(), platform: Default::default() }).await;
        let both: Vec<String> = r.hits.iter().filter(|h| !h.others.is_empty())
            .map(|h| format!("{} [{:?} {} + {:?} {}]", h.title, h.source, h.slug, h.others[0].source, h.others[0].slug)).collect();
        println!("search {text:?}: {} results, on both: {both:?}", r.hits.len());
    }

    let inst = Instance::new(&paths, "Content test", "1.21.4", Loader { kind: LoaderKind::Fabric, version: Some("0.16.14".into()) });
    inst.save(&paths)?;
    // Versions from both sites when Sodium was found on both (needs a CurseForge key).
    if let Some(h) = r.hits.iter().find(|h| !h.others.is_empty()).or(r.hits.first()) {
        let refs: Vec<ProjectRef> = std::iter::once(ProjectRef { source: h.source.clone(), id: h.id.clone() })
            .chain(h.others.iter().map(|o| ProjectRef { source: o.source.clone(), id: o.id.clone() })).collect();
        let v = c.project_versions(&refs, Some(&inst), Kind::Mod).await;
        println!("{} versions for 1.21.4 fabric: {} notices={:?}", h.title, v.versions.len(), v.notices);
        for f in v.versions.iter().take(6) { println!("  [{:?}] {} {} {:?} {:?}", f.source, f.published, f.version_name, f.game_versions, f.loaders); }
    }
    // Iris requires Sodium: exercises dependency resolution.
    let manual = c.install(&paths, &inst, &Source::Modrinth, "YL57xq9U", "Iris", Kind::Mod).await?;
    println!("installed Iris; manual={manual:?}");
    for i in Manifest::load(&paths, &inst).items { println!("  {} {} -> {} (dep={})", i.title, i.version_name, i.path, i.dependency); }

    let pack = c.search(&SearchQuery { text: "fabulously optimized".into(), kind: Kind::Modpack, minecraft: None, loader: None, offset: 0, limit: 1, sort: None, sources: None, categories: Default::default(), platform: Default::default() }).await;
    if let Some(h) = pack.hits.iter().find(|h| h.source == Source::Modrinth) {
        let imp = modpack::install_from(&c, &paths, &Source::Modrinth, &h.id).await?;
        let mods = std::fs::read_dir(imp.instance.game_dir(&paths).join("mods")).map(|d| d.count()).unwrap_or(0);
        println!("imported {} -> MC {} {:?} {:?}, {mods} mods", imp.instance.name, imp.instance.minecraft, imp.instance.loader.kind, imp.instance.loader.version);
    }
    Ok(())
}
