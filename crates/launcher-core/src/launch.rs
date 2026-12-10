//! Building the java command line and running the game.

use crate::install::Resolved;
use crate::meta::Argument;
use crate::paths::Paths;
use crate::platform::{Os, Platform};
use crate::rules::{allowed, Features};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Who is playing. Comes from `auth` after Microsoft sign-in.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Session {
    pub username: String,
    /// Undashed UUID as returned by Minecraft services.
    pub uuid: String,
    pub access_token: String,
    pub xuid: Option<String>,
}

#[derive(Debug, Clone)]
pub struct LaunchOptions {
    pub java: PathBuf,
    pub game_dir: PathBuf,
    pub memory_mb: u32,
    pub extra_jvm_args: Vec<String>,
    pub resolution: Option<(u32, u32)>,
    pub client_id: Option<String>,
    /// Go straight into a world or server.
    pub quick_play: Option<QuickPlay>,
}

/// Where Quick Play goes. Serialized as `{ "kind": "singleplayer", "target": "<world folder>" }`
/// or `{ "kind": "multiplayer", "target": "<host[:port]>" }`.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", content = "target", rename_all = "lowercase")]
pub enum QuickPlay {
    Singleplayer(String),
    Multiplayer(String),
}

/// Whether the version understands `--quickPlaySingleplayer`/`--quickPlayMultiplayer` (1.20+).
/// Older versions can still join a server with `--server`/`--port`.
pub fn supports_quick_play(v: &crate::meta::VersionJson) -> bool {
    v.arguments.as_ref().is_some_and(|a| a.game.iter().any(|g| match g {
        Argument::Plain(s) => s.contains("${quickPlayMultiplayer}"),
        Argument::Ruled { value, .. } => value.values().iter().any(|s| s.contains("${quickPlayMultiplayer}")),
    }))
}

/// Split "host", "host:port", "[v6]:port" or a bare IPv6 address. Port defaults to 25565.
pub fn split_address(addr: &str) -> (String, u16) {
    let addr = addr.trim();
    if let Some(rest) = addr.strip_prefix('[')
        && let Some((host, tail)) = rest.split_once(']') {
            let port = tail.strip_prefix(':').and_then(|p| p.parse().ok()).unwrap_or(25565);
            return (host.to_string(), port);
        }
    match addr.rsplit_once(':') {
        // More than one colon without brackets: a bare IPv6 address.
        Some((host, port)) if !host.contains(':') => match port.parse() {
            Ok(p) => (host.to_string(), p),
            Err(_) => (addr.to_string(), 25565),
        },
        _ => (addr.to_string(), 25565),
    }
}

fn substitute(s: &str, vars: &HashMap<&str, String>) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        match rest[start..].find('}') {
            Some(end) => {
                let key = &rest[start + 2..start + end];
                match vars.get(key) {
                    Some(v) => out.push_str(v),
                    None => out.push_str(&rest[start..start + end + 1]),
                }
                rest = &rest[start + end + 1..];
            }
            None => { out.push_str(&rest[start..]); rest = ""; }
        }
    }
    out.push_str(rest);
    out
}

fn expand(args: &[Argument], p: &Platform, f: &Features) -> Vec<String> {
    let mut out = vec![];
    for a in args {
        match a {
            Argument::Plain(s) => out.push(s.clone()),
            Argument::Ruled { rules, value } => if allowed(rules, p, f) { out.extend(value.values()) },
        }
    }
    out
}

/// Returns (program, args). Pure, so it's unit-testable.
pub fn build_command(paths: &Paths, r: &Resolved, session: &Session, opts: &LaunchOptions) -> (PathBuf, Vec<String>) {
    let p = Platform::current();
    let v = &r.version;
    let quick_play_args = supports_quick_play(v);
    let features = Features {
        has_custom_resolution: opts.resolution.is_some(),
        is_quick_play_singleplayer: quick_play_args && matches!(opts.quick_play, Some(QuickPlay::Singleplayer(_))),
        is_quick_play_multiplayer: quick_play_args && matches!(opts.quick_play, Some(QuickPlay::Multiplayer(_))),
    };
    let sep = p.classpath_separator();
    let classpath = r.classpath.iter().map(|c| c.to_string_lossy().into_owned()).collect::<Vec<_>>().join(sep);
    let assets_id = v.asset_index.as_ref().map(|a| a.id.clone()).or(v.assets.clone()).unwrap_or_else(|| "legacy".into());
    let is_virtual = r.assets_index.as_ref().is_some_and(|i| i.is_virtual);
    let map_to_resources = r.assets_index.as_ref().is_some_and(|i| i.map_to_resources);
    let game_assets = if map_to_resources { opts.game_dir.join("resources") }
        else if is_virtual { paths.assets().join("virtual").join(&assets_id) }
        else { paths.assets() };

    let mut vars: HashMap<&str, String> = HashMap::new();
    let s = |p: &Path| p.to_string_lossy().into_owned();
    vars.insert("auth_player_name", session.username.clone());
    vars.insert("version_name", v.id.clone());
    vars.insert("game_directory", s(&opts.game_dir));
    vars.insert("assets_root", s(&paths.assets()));
    vars.insert("game_assets", s(&game_assets));
    vars.insert("assets_index_name", assets_id);
    vars.insert("auth_uuid", session.uuid.clone());
    vars.insert("auth_access_token", session.access_token.clone());
    vars.insert("auth_session", format!("token:{}:{}", session.access_token, session.uuid));
    vars.insert("auth_xuid", session.xuid.clone().unwrap_or_else(|| "0".into()));
    vars.insert("clientid", opts.client_id.clone().unwrap_or_default());
    vars.insert("user_type", "msa".into());
    vars.insert("user_properties", "{}".into());
    vars.insert("version_type", if v.kind.is_empty() { "release".into() } else { v.kind.clone() });
    vars.insert("natives_directory", s(&r.natives_dir));
    vars.insert("launcher_name", crate::LAUNCHER_NAME.into());
    vars.insert("launcher_version", crate::LAUNCHER_VERSION.into());
    vars.insert("classpath", classpath);
    vars.insert("classpath_separator", sep.into());
    vars.insert("library_directory", s(&paths.libraries()));
    if let Some((w, h)) = opts.resolution {
        vars.insert("resolution_width", w.to_string());
        vars.insert("resolution_height", h.to_string());
    }
    // ${quickPlayPath} (a log the game writes) is left unset, so it's dropped below.
    match &opts.quick_play {
        Some(QuickPlay::Singleplayer(world)) => { vars.insert("quickPlaySingleplayer", world.clone()); }
        Some(QuickPlay::Multiplayer(server)) => { vars.insert("quickPlayMultiplayer", server.clone()); }
        None => {}
    }

    let mut jvm = vec![format!("-Xmx{}M", opts.memory_mb), "-Xms512M".to_string()];
    let (jvm_tpl, game_tpl) = match &v.arguments {
        Some(a) if !a.jvm.is_empty() || !a.game.is_empty() => {
            let mut j = expand(&a.jvm, &p, &features);
            // Some loader-only profiles lack the vanilla JVM block.
            if !j.iter().any(|x| x == "-cp" || x == "-classpath") {
                j.extend(["-Djava.library.path=${natives_directory}".into(), "-cp".into(), "${classpath}".into()]);
            }
            let mut g = expand(&a.game, &p, &features);
            if let Some(legacy) = &v.minecraft_arguments && g.is_empty() { g = legacy.split_whitespace().map(String::from).collect(); }
            (j, g)
        }
        _ => {
            let mut j = vec![];
            if p.os == Os::MacOs { j.push("-XstartOnFirstThread".to_string()); }
            j.extend(["-Djava.library.path=${natives_directory}".into(), "-cp".into(), "${classpath}".into()]);
            let g = v.minecraft_arguments.as_deref().unwrap_or("").split_whitespace().map(String::from).collect();
            (j, g)
        }
    };
    if p.os == Os::MacOs {
        jvm.push("-Dapple.awt.application.name=Minecraft".into());
    }
    if let Some(log) = v.logging.as_ref().and_then(|l| l.client.as_ref()) {
        let cfg = paths.log_config(&log.file.id);
        jvm.push(log.argument.replace("${path}", &cfg.to_string_lossy()));
    }
    jvm.extend(opts.extra_jvm_args.iter().cloned());
    jvm.extend(jvm_tpl.iter().map(|a| substitute(a, &vars)));

    let mut game: Vec<String> = game_tpl.iter().map(|a| substitute(a, &vars)).collect();
    // Drop flags whose value was never filled in (e.g. quick play).
    let mut cleaned = Vec::with_capacity(game.len());
    let mut i = 0;
    while i < game.len() {
        if game[i].starts_with("--") && game.get(i + 1).is_some_and(|n| n.contains("${")) { i += 2; continue; }
        if game[i].contains("${") { i += 1; continue; }
        cleaned.push(std::mem::take(&mut game[i]));
        i += 1;
    }
    // Before 1.20 the game can only join a server directly (singleplayer just starts normally).
    if let (false, Some(QuickPlay::Multiplayer(server))) = (quick_play_args, &opts.quick_play) {
        let (host, port) = split_address(server);
        cleaned.extend(["--server".into(), host, "--port".into(), port.to_string()]);
    }

    let mut args = jvm;
    args.push(v.main_class.clone());
    args.extend(cleaned);
    (opts.java.clone(), args)
}

/// Mask the access token for logs shown in the UI.
pub fn redact(args: &[String], session: &Session) -> Vec<String> {
    args.iter().map(|a| a.replace(&session.access_token, "<access token>")).collect()
}

pub fn spawn(program: &Path, args: &[String], game_dir: &Path, rosetta: bool) -> std::io::Result<tokio::process::Child> {
    std::fs::create_dir_all(game_dir)?;
    let mut cmd = if rosetta {
        let mut c = tokio::process::Command::new("/usr/bin/arch");
        c.arg("-x86_64").arg(program);
        c
    } else {
        tokio::process::Command::new(program)
    };
    // Linux: name the game's window after the runner (no-op elsewhere).
    for (k, v) in crate::runner::env() { cmd.env(k, v); }
    // Don't leak the dynamic-loader search paths of whatever started us
    // (cargo sets these); they break LWJGL's native loading on macOS.
    for var in ["DYLD_LIBRARY_PATH", "DYLD_FALLBACK_LIBRARY_PATH", "DYLD_INSERT_LIBRARIES", "LD_LIBRARY_PATH", "JAVA_TOOL_OPTIONS", "_JAVA_OPTIONS"] {
        cmd.env_remove(var);
    }
    cmd.args(args)
        .current_dir(game_dir)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(false);
    #[cfg(windows)]
    cmd.creation_flags(crate::platform::CREATE_NO_WINDOW);
    cmd.spawn()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn subst() {
        let mut v = HashMap::new();
        v.insert("a", "1".to_string());
        assert_eq!(substitute("x${a}y${b}", &v), "x1y${b}");
    }

    fn resolved(json: &str) -> Resolved {
        Resolved {
            version: serde_json::from_str(json).unwrap(), jar_id: "x".into(), classpath: vec![],
            natives_dir: PathBuf::from("/n"), needs_rosetta: false, assets_index: None,
        }
    }
    fn run(r: &Resolved, qp: Option<QuickPlay>) -> Vec<String> {
        let session = Session { username: "Steve".into(), uuid: "u".into(), access_token: "t".into(), xuid: None };
        let opts = LaunchOptions {
            java: "java".into(), game_dir: "/g".into(), memory_mb: 1024, extra_jvm_args: vec![],
            resolution: None, client_id: None, quick_play: qp,
        };
        build_command(&Paths::new("/d"), r, &session, &opts).1
    }
    fn after<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
        args.iter().position(|a| a == flag).map(|i| args[i + 1].as_str())
    }

    #[test]
    fn quick_play_modern() {
        // Trimmed from 1.21's game arguments.
        let r = resolved(r#"{"id":"1.21","mainClass":"M","arguments":{"jvm":["-cp","${classpath}"],"game":[
            "--username","${auth_player_name}",
            {"rules":[{"action":"allow","features":{"has_quick_plays_support":true}}],"value":["--quickPlayPath","${quickPlayPath}"]},
            {"rules":[{"action":"allow","features":{"is_quick_play_singleplayer":true}}],"value":["--quickPlaySingleplayer","${quickPlaySingleplayer}"]},
            {"rules":[{"action":"allow","features":{"is_quick_play_multiplayer":true}}],"value":["--quickPlayMultiplayer","${quickPlayMultiplayer}"]},
            {"rules":[{"action":"allow","features":{"is_quick_play_realms":true}}],"value":["--quickPlayRealms","${quickPlayRealms}"]}]}}"#);
        assert!(supports_quick_play(&r.version));
        let plain = run(&r, None);
        assert!(!plain.iter().any(|a| a.starts_with("--quickPlay")));
        let sp = run(&r, Some(QuickPlay::Singleplayer("New World".into())));
        assert_eq!(after(&sp, "--quickPlaySingleplayer"), Some("New World"));
        assert!(!sp.iter().any(|a| a == "--quickPlayMultiplayer" || a == "--quickPlayPath"));
        let mp = run(&r, Some(QuickPlay::Multiplayer("mc.example.com:25570".into())));
        assert_eq!(after(&mp, "--quickPlayMultiplayer"), Some("mc.example.com:25570"));
        assert!(!mp.iter().any(|a| a == "--server"));
    }

    #[test]
    fn quick_play_legacy_falls_back_to_server() {
        let r = resolved(r#"{"id":"1.12.2","mainClass":"M","minecraftArguments":"--username ${auth_player_name} --gameDir ${game_directory}"}"#);
        assert!(!supports_quick_play(&r.version));
        let mp = run(&r, Some(QuickPlay::Multiplayer("play.example.net:25570".into())));
        assert_eq!(after(&mp, "--server"), Some("play.example.net"));
        assert_eq!(after(&mp, "--port"), Some("25570"));
        let sp = run(&r, Some(QuickPlay::Singleplayer("W".into())));
        assert!(!sp.iter().any(|a| a == "--server" || a.starts_with("--quickPlay")));
    }

    #[test]
    fn addresses() {
        assert_eq!(split_address("example.com"), ("example.com".into(), 25565));
        assert_eq!(split_address("example.com:1234"), ("example.com".into(), 1234));
        assert_eq!(split_address("[::1]:25570"), ("::1".into(), 25570));
        assert_eq!(split_address("::1"), ("::1".into(), 25565));
    }

    #[test]
    fn quick_play_json_shape() {
        let q: QuickPlay = serde_json::from_str(r#"{"kind":"multiplayer","target":"a:1"}"#).unwrap();
        assert_eq!(q, QuickPlay::Multiplayer("a:1".into()));
    }
}
