//! Run the crash analyzer over a game folder (read-only).
//!
//! cargo run -p launcher-core --example crash -- <game dir> [crash file ...]
//!
//! With no files, analyses the newest crash report / hs_err log / latest.log
//! like the "Analyze last crash" button does.

use launcher_core::crash;
use std::collections::HashMap;
use std::path::PathBuf;

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(game) = args.next().map(PathBuf::from) else {
        eprintln!("usage: crash <game dir> [crash file ...]");
        std::process::exit(2);
    };
    let files: Vec<PathBuf> = args.map(PathBuf::from).collect();
    let titles = HashMap::new();
    if files.is_empty() {
        let info = crash::analyze(&game, None, &[], &titles);
        println!("{}", serde_json::to_string_pretty(&info).unwrap());
        return;
    }
    let index = crash::ModIndex::scan(&game);
    eprintln!("indexed {} enabled mod jars", index.mods.len());
    for f in files {
        let text = String::from_utf8_lossy(&std::fs::read(&f).expect("read file")).into_owned();
        let name = f.file_name().unwrap().to_string_lossy().to_string();
        let info = if name.starts_with("hs_err") {
            crash::analyze_hs_err(&text, &index, &titles, Some(name.clone()))
        } else if name.ends_with(".log") {
            crash::analyze_log(&text, &index, &titles, Some(name.clone())).unwrap_or_else(|| panic!("nothing found in {name}"))
        } else {
            crash::analyze_report(&text, &index, &titles, Some(name.clone()))
        };
        println!("=== {name}\n{}", serde_json::to_string_pretty(&info).unwrap());
    }
}
