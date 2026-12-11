//! Horizon end to end, without starting the game or using an account:
//! list builds, download and check one, ask it what it supports, install
//! vanilla's files, prepare the resources, check them, and install a few
//! things from Horizon's registry into a throwaway instance.
//!
//!   cargo run -p launcher-core --example horizon_smoke -- [build id] [--no-prepare]
//!
//! Everything goes into ./smoke-data/horizon.

use launcher_core::content::{Content, Kind, Manifest, Platform, SearchQuery, Source};
use launcher_core::horizon::{builds, hmod, prepare};
use launcher_core::http::Http;
use launcher_core::instance::{Instance, Loader, LoaderKind};
use launcher_core::paths::Paths;
use launcher_core::{install, java};
use std::time::Instant;

#[tokio::main]
async fn main() -> launcher_core::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let no_prepare = args.iter().any(|a| a == "--no-prepare");
    let wanted = args.iter().find(|a| !a.starts_with("--")).cloned();
    let paths = Paths::new(std::env::current_dir().unwrap().join("smoke-data/horizon"));
    let http = Http::new();

    let t = Instant::now();
    let list = builds::list(&http, &paths).await;
    println!("Builds for this computer (Minecraft {}, supported: {}), {:?}:", list.minecraft, list.platform_supported, t.elapsed());
    for b in &list.builds { println!("  {} {} downloaded={} online={}", b.id, b.title, b.downloaded, b.online); }
    for n in &list.notices { println!("  notice: {n}"); }
    let Some(id) = wanted.or_else(|| list.builds.first().map(|b| b.id.clone())) else { println!("No build for this computer."); return Ok(()); };

    let t = Instant::now();
    let rec = builds::ensure(&http, &paths, &id, None).await?;
    println!("Build {} ready ({}, origin {}) in {:?}", rec.id, rec.title, rec.origin, t.elapsed());
    println!("  client options: {:?}", rec.client_options());
    println!("  prepare options: {:?}", rec.prepare_options());
    println!("  minecraft {}, java {}", rec.minecraft, rec.java_major);
    #[cfg(target_os = "macos")]
    {
        let x = std::process::Command::new("xattr").arg("-l").arg(rec.client(&paths)).output().unwrap();
        println!("  xattrs on horizon-client: {:?}", String::from_utf8_lossy(&x.stdout).trim());
    }

    if !no_prepare {
        let t = Instant::now();
        println!("check before: {:?}", prepare::check(&paths, &rec).await);
        let resolved = install::install_version(&http, &paths, &rec.minecraft, 8, None).await?;
        println!("vanilla {} installed in {:?}", rec.minecraft, t.elapsed());
        let server = prepare::ensure_server_jar(&http, &paths, &resolved.version).await?;
        println!("server jar at {}", server.display());
        let java = match java::pick_java(&java::detect_system_javas(Some(&paths.runtimes())), rec.java_major, false, LoaderKind::Horizon) {
            Some(j) => j.path,
            None => {
                let comp = resolved.version.java_version.as_ref().map(|j| j.component.clone()).unwrap_or_default();
                java::ensure_runtime(&http, &paths, &comp, false, None).await?.java
            }
        };
        println!("java {}", java.display());
        let mut inputs = prepare::Inputs::of(&paths, &rec.minecraft, prepare::java_home(&java));
        inputs.server_jar = server;
        let t = Instant::now();
        prepare::pin_vanilla(&http, &paths, &rec, &mut inputs).await?;
        println!("vanilla inputs: {} / {} ({:?})", inputs.version_json.display(), inputs.assets.display(), t.elapsed());
        let t = Instant::now();
        prepare::prepare(&paths, &rec, &inputs, |f| eprint!("\r{:>5.1}%", f * 100.0), |l| eprintln!("\n  {l}")).await?;
        println!("\nprepared in {:?}", t.elapsed());
        println!("check after: {:?}", prepare::check(&paths, &rec).await);
    }

    // The registry: search, then install into a throwaway instance (checks, deps, switches).
    let c = Content::configured(http.clone(), &launcher_core::content::custom::builtins(), &Default::default(), None).with_data(paths.root.clone());
    let t = Instant::now();
    let reg = c.horizon_registry().await?;
    println!("registry: {} projects ({}), {:?}", reg.index.projects.len(), reg.origin, t.elapsed());
    for kind in [Kind::Mod, Kind::Shader, Kind::ResourcePack] {
        let mut q = SearchQuery::new("", kind);
        q.platform = Platform::Horizon;
        let r = c.search(&q).await;
        println!("  {kind:?}: {} results, first: {:?}", r.total, r.hits.iter().take(4).map(|h| (h.source.key(), h.title.clone(), h.native)).collect::<Vec<_>>());
    }
    let mut inst = Instance::new(&paths, "Horizon smoke", &rec.minecraft, Loader { kind: LoaderKind::Horizon, version: Some(rec.id.clone()) });
    inst.id = "horizon-smoke".into();
    inst.save(&paths)?;
    for (project, kind) in [("day_counter", Kind::Mod), ("alvorada", Kind::Shader), ("gleaming_ores", Kind::ResourcePack)] {
        let t = Instant::now();
        match c.install(&paths, &inst, &Source::Horizon, project, project, kind).await {
            Ok(_) => println!("installed {project} in {:?}", t.elapsed()),
            Err(e) => println!("{project} failed: {e}"),
        }
    }
    for i in Manifest::load(&paths, &inst).items { println!("  {} {} -> {}", i.title, i.version_name, i.path); }
    println!("horizon-mods.txt: {:?}", std::fs::read_to_string(inst.game_dir(&paths).join(hmod::MODS_FILE)).ok());
    Ok(())
}
