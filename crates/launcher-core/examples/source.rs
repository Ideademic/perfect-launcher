//! Check a custom source: read every file the launcher would read and print
//! what's wrong (see SOURCES.md).
//!
//! cargo run -p launcher-core --example source -- <repository url> [api key] [--ref <branch>] [--host github|gitlab|gitea|plain]
//!
//! The key can also come from PL_SOURCE_KEY, so it doesn't end up in your shell history.
//! Exits with 1 when there are errors.

use launcher_core::content::custom::{self, host::HostKind};
use launcher_core::http::Http;

#[tokio::main]
async fn main() {
    let mut args = std::env::args().skip(1);
    let (mut url, mut key, mut git_ref, mut host) = (None, std::env::var("PL_SOURCE_KEY").ok(), None, None);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--ref" => git_ref = args.next(),
            "--host" => host = args.next().and_then(|h| serde_json::from_value::<HostKind>(serde_json::Value::String(h)).ok()),
            _ if url.is_none() => url = Some(a),
            _ => key = Some(a),
        }
    }
    let Some(url) = url else {
        eprintln!("usage: cargo run -p launcher-core --example source -- <repository url> [api key] [--ref <branch>] [--host github|gitlab|gitea|plain]");
        std::process::exit(2);
    };
    match custom::probe(&Http::new(), &url, git_ref.as_deref(), host, key.as_deref()).await {
        Err(e) => {
            eprintln!("error: {e}");
            std::process::exit(1);
        }
        Ok((loc, snap)) => {
            println!("{} ({}{})", snap.meta.name, loc.kind.label(), loc.git_ref.as_deref().map(|r| format!(", {r}")).unwrap_or_default());
            if !snap.meta.description.is_empty() { println!("{}", snap.meta.description); }
            let versions: usize = snap.projects.values().map(|e| e.versions.len()).sum();
            println!("{} usable project(s), {versions} version(s), {} listed in index.json", snap.projects.len(), snap.hits.len());
            for e in snap.projects.values() {
                println!("  {} [{}] {} – {} version(s)", e.project.id, e.project.project_type, e.project.title, e.versions.len());
            }
            let errors = snap.problems.iter().filter(|p| p.is_error()).count();
            if snap.problems.is_empty() { println!("No problems found."); }
            for p in &snap.problems { println!("{p}"); }
            if errors > 0 {
                println!("{errors} error(s): projects with errors are left out.");
                std::process::exit(1);
            }
        }
    }
}
