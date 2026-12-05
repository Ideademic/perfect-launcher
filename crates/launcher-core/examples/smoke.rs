//! cargo run --example smoke -- <version> [fabric|quilt|neoforge|forge] [loader-version, default newest]
//! Installs a version + loader into ./smoke-data straight from the engine (no launch).
use launcher_core::*;
use std::sync::Arc;

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let mc = args.get(1).cloned().unwrap_or("1.21.4".into());
    let paths = paths::Paths::new(std::env::current_dir().unwrap().join("smoke-data"));
    let http = http::Http::new();
    let t = std::time::Instant::now();

    let vanilla = install::resolve_chain(&http, &paths, &mc).await?.0;
    let component = vanilla.java_version.as_ref().map(|j| j.component.clone()).unwrap_or(java::default_component().into());
    let rt = java::ensure_runtime(&http, &paths, &component, false, None).await?;
    println!("java: {} {} ({:?})", rt.component, rt.version, rt.java);

    // No loader version given: take the newest one for this Minecraft version.
    let newest = |v: Vec<String>| v.into_iter().next().ok_or_else(|| Error::Other(format!("No loader versions for {mc}")));
    let given = args.get(3).cloned();
    let loader = match args.get(2).map(String::as_str) {
        Some(k @ ("fabric" | "quilt")) => {
            let (kind, flavor) = if k == "fabric" { (instance::LoaderKind::Fabric, loaders::fabric::Flavor::Fabric) } else { (instance::LoaderKind::Quilt, loaders::fabric::Flavor::Quilt) };
            let version = match given { Some(v) => v, None => newest(loaders::fabric::versions(&http, flavor, &mc).await?.into_iter().map(|v| v.version).collect())? };
            instance::Loader { kind, version: Some(version) }
        }
        Some(k @ ("forge" | "neoforge")) => {
            let (kind, flavor) = if k == "forge" { (instance::LoaderKind::Forge, loaders::forge::Flavor::Forge) } else { (instance::LoaderKind::NeoForge, loaders::forge::Flavor::NeoForge) };
            let version = match given { Some(v) => v, None => newest(loaders::forge::versions(&http, flavor, &mc).await?)? };
            instance::Loader { kind, version: Some(version) }
        }
        _ => instance::Loader { kind: instance::LoaderKind::Vanilla, version: None },
    };
    println!("loader: {:?} {}", loader.kind, loader.version.as_deref().unwrap_or("-"));
    let id = loaders::ensure_profile(&http, &paths, &rt.java, &mc, &loader).await?;
    let stage: install::StageFn = Arc::new(|s, p| if p.is_none() { println!("stage {:?}", s) });
    let r = install::install_version(&http, &paths, &id, 32, Some(stage)).await?;
    println!("installed {} in {:?}, {} classpath entries, rosetta={}", id, t.elapsed(), r.classpath.len(), r.needs_rosetta);

    println!("java: {}", rt.java.display());
    println!("version: {id}");
    println!("classpath entries: {}", r.classpath.len());
    println!("rosetta: {}", r.needs_rosetta || rt.rosetta);
    println!("Installed; launch it from the app with a Microsoft account.");
    Ok(())
}
