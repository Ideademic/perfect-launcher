//! Identify mod jars on Modrinth and CurseForge, as the content tab does:
//! `PL_CF_KEY=<key> cargo run -p launcher-core --example identify -- <jar>...`
//! (copies the jars into ./smoke-data/identify; the key is optional).
use launcher_core::content::Content;
use launcher_core::http::Http;
use launcher_core::instance::{Instance, Loader, LoaderKind};
use launcher_core::paths::Paths;

#[tokio::main]
async fn main() -> launcher_core::Result<()> {
    let paths = Paths::new("smoke-data/identify");
    let inst = Instance::new(&paths, "Identify", "1.21.4", Loader { kind: LoaderKind::Fabric, version: None });
    inst.save(&paths)?;
    let mods = inst.game_dir(&paths).join("mods");
    std::fs::create_dir_all(&mods).unwrap();
    for f in std::env::args().skip(1) {
        let p = std::path::Path::new(&f);
        std::fs::copy(p, mods.join(p.file_name().unwrap())).unwrap();
    }
    let c = Content { http: Http::new(), curseforge_key: std::env::var("PL_CF_KEY").ok() };
    let r = c.identify_local(&paths, &inst, false).await?;
    for i in &r.items { println!("{:?} {} ({}) <- {}", i.source, i.title, i.version_name, i.path); }
    for n in &r.notices { println!("notice: {n}"); }
    let again = c.identify_local(&paths, &inst, false).await?;
    println!("second run identified {} more (cached)", again.items.len());
    Ok(())
}
