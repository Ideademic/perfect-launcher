//! cargo run --example content [-- <curseforge-key>]
//! Searches both sites, installs Sodium (+deps) into a Fabric 1.21.4 instance,
//! and imports a Modrinth modpack. Uses ./smoke-data.
use launcher_core::content::*;
use launcher_core::instance::*;
use launcher_core::*;

#[tokio::main]
async fn main() -> Result<()> {
    let paths = paths::Paths::new(std::env::current_dir().unwrap().join("smoke-data"));
    let c = Content { http: http::Http::new(), curseforge_key: std::env::args().nth(1) };

    let q = SearchQuery { text: "sodium".into(), kind: Kind::Mod, minecraft: Some("1.21.4".into()), loader: Some(LoaderKind::Fabric), offset: 0, limit: 5 };
    let r = c.search(&q).await;
    println!("search: total={} notices={:?}", r.total, r.notices);
    for h in &r.hits { println!("  [{:?}] {} by {} ({} downloads) {}", h.source, h.title, h.author, h.downloads, h.id); }

    let inst = Instance::new(&paths, "Content test", "1.21.4", Loader { kind: LoaderKind::Fabric, version: Some("0.16.14".into()) });
    inst.save(&paths)?;
    // Iris requires Sodium: exercises dependency resolution.
    let manual = c.install(&paths, &inst, Source::Modrinth, "YL57xq9U", "Iris", Kind::Mod).await?;
    println!("installed Iris; manual={manual:?}");
    for i in Manifest::load(&paths, &inst).items { println!("  {} {} -> {} (dep={})", i.title, i.version_name, i.path, i.dependency); }

    let pack = c.search(&SearchQuery { text: "fabulously optimized".into(), kind: Kind::Modpack, minecraft: None, loader: None, offset: 0, limit: 1 }).await;
    if let Some(h) = pack.hits.iter().find(|h| h.source == Source::Modrinth) {
        let imp = modpack::install_from(&c, &paths, Source::Modrinth, &h.id).await?;
        let mods = std::fs::read_dir(imp.instance.game_dir(&paths).join("mods")).map(|d| d.count()).unwrap_or(0);
        println!("imported {} -> MC {} {:?} {:?}, {mods} mods", imp.instance.name, imp.instance.minecraft, imp.instance.loader.kind, imp.instance.loader.version);
    }
    Ok(())
}
