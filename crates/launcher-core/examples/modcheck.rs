//! Run the pre-launch mod check over a game folder (read-only, no caches).
//!
//! cargo run -p launcher-core --example modcheck -- <game dir> <minecraft> <loader> [loader version]
//!
//! <loader> is fabric, quilt, forge or neoforge. Prints every problem and the
//! full report as JSON.

use launcher_core::content::modcheck::{self, Env, Severity};
use launcher_core::instance::LoaderKind;
use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 3 {
        eprintln!("usage: modcheck <game dir> <minecraft> <fabric|quilt|forge|neoforge> [loader version]");
        std::process::exit(2);
    }
    let loader = match args[2].to_lowercase().as_str() {
        "fabric" => LoaderKind::Fabric, "quilt" => LoaderKind::Quilt, "forge" => LoaderKind::Forge, "neoforge" => LoaderKind::NeoForge,
        other => { eprintln!("unknown loader {other}"); std::process::exit(2); }
    };
    let env = Env { minecraft: args[1].clone(), loader, loader_version: args.get(3).cloned() };
    let started = std::time::Instant::now();
    let report = modcheck::check_dir(&PathBuf::from(&args[0]), &env);
    eprintln!("checked {} jars in {:?}", report.checked, started.elapsed());
    for p in &report.problems {
        let sev = if p.severity == Severity::Error { "ERROR" } else { "warn " };
        eprintln!("{sev} {:?} {} ({}) {} other={:?} want={:?} have={:?}{}", p.kind, p.mod_name, p.mod_id, p.file, p.other_id, p.want, p.have,
            p.suggest.as_ref().map(|s| format!(" → install {}", s.title)).unwrap_or_default());
    }
    if report.problems.is_empty() { eprintln!("no problems"); }
    println!("{}", serde_json::to_string_pretty(&report).unwrap());
}
