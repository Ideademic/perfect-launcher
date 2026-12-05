//! cargo run --example smoke -- <version> [fabric|quilt|neoforge|forge] [loader-version]
//! Installs into ./smoke-data, then launches with a dummy session.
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

    let loader = match args.get(2).map(String::as_str) {
        Some("fabric") => instance::Loader { kind: instance::LoaderKind::Fabric, version: args.get(3).cloned() },
        Some("quilt") => instance::Loader { kind: instance::LoaderKind::Quilt, version: args.get(3).cloned() },
        Some("forge") => instance::Loader { kind: instance::LoaderKind::Forge, version: args.get(3).cloned() },
        Some("neoforge") => instance::Loader { kind: instance::LoaderKind::NeoForge, version: args.get(3).cloned() },
        _ => instance::Loader { kind: instance::LoaderKind::Vanilla, version: None },
    };
    let id = loaders::ensure_profile(&http, &paths, &rt.java, &mc, &loader).await?;
    let stage: install::StageFn = Arc::new(|s, p| if p.is_none() { println!("stage {:?}", s) });
    let r = install::install_version(&http, &paths, &id, 32, Some(stage)).await?;
    println!("installed {} in {:?}, {} classpath entries, rosetta={}", id, t.elapsed(), r.classpath.len(), r.needs_rosetta);

    let session = launch::Session { username: "Dev".into(), uuid: "00000000000000000000000000000000".into(), access_token: "0".into(), xuid: None };
    let opts = launch::LaunchOptions { java: rt.java.clone(), game_dir: paths.root.join("game"), memory_mb: 2048, extra_jvm_args: vec![], resolution: None, client_id: None };
    let (prog, a) = launch::build_command(&paths, &r, &session, &opts);
    let shown: Vec<String> = a.iter().map(|x| if x.len() > 160 { format!("{}…", &x[..160]) } else { x.clone() }).collect();
    println!("{} {}", prog.display(), shown.join(" "));
    let mut child = launch::spawn(&prog, &a, &opts.game_dir, r.needs_rosetta || rt.rosetta).unwrap();
    let (mut so, mut se) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
    let out_task = tokio::spawn(async move { let mut s = String::new(); let _ = tokio::io::AsyncReadExt::read_to_string(&mut so, &mut s).await; s });
    let err_task = tokio::spawn(async move { let mut s = String::new(); let _ = tokio::io::AsyncReadExt::read_to_string(&mut se, &mut s).await; s });
    let status = match tokio::time::timeout(std::time::Duration::from_secs(60), child.wait()).await {
        Ok(s) => format!("exited: {:?}", s),
        Err(_) => { let _ = child.kill().await; "still running after 60s (good sign), stopped it".to_string() }
    };
    let tail = |s: String| s.lines().rev().take(25).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("\n");
    println!("{status}\n--- stdout tail\n{}\n--- stderr tail\n{}", tail(out_task.await.unwrap()), tail(err_task.await.unwrap()));
    Ok(())
}
