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
    let features = Features { has_custom_resolution: opts.resolution.is_some() };
    let v = &r.version;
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

    let mut jvm = vec![format!("-Xmx{}M", opts.memory_mb), "-Xms512M".to_string()];
    let (jvm_tpl, game_tpl) = match &v.arguments {
        Some(a) if !a.jvm.is_empty() || !a.game.is_empty() => {
            let mut j = expand(&a.jvm, &p, &features);
            // Some loader-only profiles lack the vanilla JVM block.
            if !j.iter().any(|x| x == "-cp" || x == "-classpath") {
                j.extend(["-Djava.library.path=${natives_directory}".into(), "-cp".into(), "${classpath}".into()]);
            }
            let mut g = expand(&a.game, &p, &features);
            if let Some(legacy) = &v.minecraft_arguments { if g.is_empty() { g = legacy.split_whitespace().map(String::from).collect(); } }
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
}
