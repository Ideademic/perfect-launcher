//! Horizon end to end, without starting the game or using an account:
//! list builds, download and check one, ask it what it supports, install
//! vanilla's files, prepare the resources, check them, and install a few
//! things from Horizon's registry into a throwaway instance.
//!
//!   cargo run -p launcher-core --example horizon_smoke -- [build id] [--no-prepare] [--native <mod id>] [--yes-download-rust]
//!   cargo run -p launcher-core --example horizon_smoke -- --rust      what Rust this computer has for native mods, then stop
//!   cargo run -p launcher-core --example horizon_smoke -- --remove-tools   remove Horizon's build tools and what they made
//!
//! `--native <mod id>` also installs that native mod from Horizon's registry and builds it
//! end to end through Perfect Launcher's path (Horizon's build tools, headless), then checks
//! the built game answers `--launch-api`. No game window, no account. Without
//! `--yes-download-rust` the build stops when Rust would have to be downloaded (the consent
//! the app asks for); with it, the consent is given and the build runs again.
//!
//! Everything goes into ./smoke-data/horizon.

use launcher_core::content::{Content, Kind, Manifest, Platform, SearchQuery, Source};
use launcher_core::horizon::{builds, hmod, native, prepare, rust, tool};
use launcher_core::http::Http;
use launcher_core::instance::{Instance, Loader, LoaderKind};
use launcher_core::paths::Paths;
use launcher_core::{install, java};
use std::time::Instant;

#[tokio::main]
async fn main() -> launcher_core::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let no_prepare = args.iter().any(|a| a == "--no-prepare");
    let native_mod = args.iter().position(|a| a == "--native").and_then(|i| args.get(i + 1)).cloned();
    let yes_rust = args.iter().any(|a| a == "--yes-download-rust");
    let wanted = args.iter().enumerate().find(|(i, a)| !a.starts_with("--") && (*i == 0 || args[i - 1] != "--native")).map(|(_, a)| a.clone());
    let paths = Paths::new(std::env::current_dir().unwrap().join("smoke-data/horizon"));
    let http = Http::new();

    if args.iter().any(|a| a == "--rust") {
        let log = |l: String| eprintln!("  | {l}");
        let t = tool::ensure(&http, &paths, &log).await?;
        let version = rust::pinned_version(&http, &t).await?;
        let target = native::host_target().unwrap_or_default();
        println!("horizon-launcher {} pins Rust {version} ({target})", t.version);
        let env = rust::Env::current();
        println!("looking in: RUSTUP_HOME={:?} CARGO_HOME={:?} HOME={:?}", env.rustup_home, env.cargo_home, env.home);
        let d = rust::detect(&env, &version, target);
        match &d.exact { Some(f) => println!("exact match: Rust {} ({}) at {}", f.version, f.origin, f.path.display()), None => println!("no exact match") }
        for o in &d.others { println!("found, wrong version: Rust {} ({}) at {}", o.version, o.origin, o.path.display()); }
        println!("consent step would say: {}", rust::Need::new(&version, target, d.others.clone()).sentence());
        println!("download consented: {}", rust::consented(&paths, &version));
        return Ok(());
    }
    if args.iter().any(|a| a == "--remove-tools") {
        let before = rust::storage(&paths);
        println!("before: {before:?}");
        let t = Instant::now();
        let after = rust::remove_all(&paths, &|l| eprintln!("  | {l}")).await?;
        println!("after ({:?}): {after:?}", t.elapsed());
        println!("freed {:.1} MB", (before.total - after.total) as f64 / 1e6);
        return Ok(());
    }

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

    if let Some(id) = native_mod {
        let t = Instant::now();
        c.install(&paths, &inst, &Source::Horizon, &id, &id, Kind::Mod).await?;
        println!("installed native mod {id} in {:?}", t.elapsed());
        let plan = native::plan(&paths, &inst, &rec).expect("the instance has a native mod on");
        println!("plan {}: {:?} (cached: {})", plan.key, plan.mods.iter().map(|m| (&m.id, &m.path, &m.horizon[..7])).collect::<Vec<_>>(), plan.cached);
        println!("prerequisites: {:?}", native::prerequisites());
        native::set_consent(&paths, &plan.mods.iter().map(|m| m.sha256.clone()).collect::<Vec<_>>(), true)?;
        assert!(native::consented(&paths, &plan));
        let t = Instant::now();
        let log = |l: String| eprintln!("  | {l}");
        let progress = |p: native::Progress| eprintln!("  > {:>5} {:<8} {}", p.fraction.map(|f| format!("{:.0}%", f * 100.0)).unwrap_or_default(), p.step, p.label);
        let started = |pid: u32| eprintln!("  build tools running as pid {pid}");
        let reporter = native::Reporter { log: &log, progress: &progress, started: &started };
        let built = match native::build(&http, &paths, &rec, &inst.game_dir(&paths), &plan, &reporter).await {
            Err(launcher_core::Error::Other(e)) if e.starts_with(rust::NEEDS_RUST) => {
                let need: rust::Need = serde_json::from_str(&e[rust::NEEDS_RUST.len()..]).expect("NEEDS_RUST is JSON");
                println!("the build stopped for consent after {:?}: {}", t.elapsed(), need.sentence());
                if !yes_rust { println!("not downloading Rust (pass --yes-download-rust to agree)"); return Ok(()); }
                println!("agreeing to download Rust {}", need.version);
                rust::set_consent(&paths, &need.version, true)?;
                native::build(&http, &paths, &rec, &inst.game_dir(&paths), &plan, &reporter).await?
            }
            r => r?,
        };
        println!("built {} ({}) in {:?} (its own count: {} s), mods {:?}, left out {:?}", built.tag, built.key, t.elapsed(), built.secs, built.mods, built.left_out);
        println!("tool: {:?}", tool::installed(&paths).map(|t| (t.version, t.origin)));
        let program = native::program(&paths, &built.key);
        println!("game: {} ({} bytes)", program.display(), std::fs::metadata(&program).map(|m| m.len()).unwrap_or(0));
        let api = builds::probe(&program).await?;
        println!("--launch-api: launch_api {} minecraft {} native_mod {} options {:?}", api["launch_api"], api["minecraft"], api["content"]["native_mod"],
            builds::BuildRecord::options(&api));
        assert!(native::plan(&paths, &inst, &rec).unwrap().cached, "the plan finds the build now");
        let du = |p: &std::path::Path| std::process::Command::new("du").arg("-sh").arg(p).output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
        println!("storage: {:?}", rust::storage(&paths));
        println!("rust source: {:?}", rust::adopted(&paths));
        for p in [native::root(&paths), tool::dir(&paths), tool::data_home(&paths), rust::root(&paths), tool::data_home(&paths).join("native")] { println!("  {}", du(&p)); }
    }
    Ok(())
}
