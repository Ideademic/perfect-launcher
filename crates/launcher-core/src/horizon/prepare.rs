//! Preparing and starting Horizon (docs/api/launch.md, launch-guide.md).
//!
//! `horizon-prepare` turns the player's own Minecraft files (the vanilla version
//! this launcher already installs: version JSON, client jar, libraries, assets,
//! plus the server jar) into the resources `horizon-client --resources` reads,
//! one folder per build. `--check` before every start says whether they're
//! complete and current. The game then starts with the instance's folder as both
//! `--game-dir` and `--home`, and the account's session on standard input.

use super::builds::{self, BuildRecord};
use crate::paths::Paths;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tokio::io::AsyncBufReadExt;

/// The vanilla files a first preparation reads.
#[derive(Debug, Clone)]
pub struct Inputs {
    pub version_json: PathBuf,
    pub client_jar: PathBuf,
    pub libraries: PathBuf,
    pub assets: PathBuf,
    pub server_jar: PathBuf,
    pub java_home: PathBuf,
}

impl Inputs {
    /// Our shared layout for `minecraft`, with the server jar and Java given.
    pub fn of(paths: &Paths, minecraft: &str, java_home: PathBuf) -> Self {
        Inputs {
            version_json: paths.version_json(minecraft), client_jar: paths.version_jar(minecraft), libraries: paths.libraries(),
            assets: paths.assets(), server_jar: super::server_jar(paths, minecraft), java_home,
        }
    }
}

/// The vanilla server jar the first preparation reads (Horizon never downloads it; launch-guide.md,
/// step 3): from the version JSON's `downloads.server`, checked by SHA-1, kept in `horizon/server-jars/`.
pub async fn ensure_server_jar(http: &crate::http::Http, paths: &Paths, version: &crate::meta::VersionJson) -> Result<PathBuf> {
    let d = version.downloads.get("server").ok_or_else(|| Error::Other(format!("Minecraft {} has no server download, which Horizon's preparer needs.", version.id)))?;
    let dest = super::server_jar(paths, &version.id);
    let ok = d.sha1.as_deref().is_some_and(|h| crate::download::sha1_file(&dest).is_ok_and(|x| x.eq_ignore_ascii_case(h)));
    if !ok {
        let _ = std::fs::remove_file(&dest);
        let job = crate::download::Job::new(d.url.clone(), dest.clone()).sha1(d.sha1.clone()).size(d.size);
        crate::download::download_all(http, vec![job], 1, None).await?;
    }
    Ok(dest)
}

#[derive(Deserialize, Default)]
struct LockMinecraft { #[serde(default)] manifest_sha1: String, #[serde(default)] accepted_manifest_sha1: Vec<String>, #[serde(default)] accepted_asset_index_sha1: Vec<String> }
#[derive(Deserialize, Default)]
struct Lock { #[serde(default)] minecraft: LockMinecraft }

/// Point `inputs` at the vanilla files the build pins (its `research-lock.json`). Mojang
/// republishes version JSONs (new translations) and the launcher keeps the newest, which a
/// build made earlier refuses: then the pinned version JSON is downloaded beside the build's
/// resources, and when its asset index differs from ours, that index too, in a folder whose
/// `objects/` is our shared store (missing objects downloaded into it).
pub async fn pin_vanilla(http: &crate::http::Http, paths: &Paths, build: &BuildRecord, inputs: &mut Inputs) -> Result<()> {
    let lock: Lock = std::fs::read(build.dir(paths).join("research-lock.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let pin = lock.minecraft.manifest_sha1.to_ascii_lowercase();
    if pin.len() != 40 { return Ok(()); }
    let ours = crate::download::sha1_file(&inputs.version_json).unwrap_or_default().to_ascii_lowercase();
    if ours == pin || lock.minecraft.accepted_manifest_sha1.iter().any(|a| a.eq_ignore_ascii_case(&ours)) { return Ok(()); }
    let dir = super::root(paths).join("vanilla").join(&build.minecraft);
    let json = dir.join(format!("{pin}.json"));
    let job = crate::download::Job::new(format!("https://piston-meta.mojang.com/v1/packages/{pin}/{}.json", build.minecraft), json.clone()).sha1(Some(pin.clone()));
    crate::download::download_all(http, vec![job], 1, None).await?;
    inputs.version_json = json.clone();
    let v: crate::meta::VersionJson = serde_json::from_slice(&std::fs::read(&json).map_err(|e| Error::Other(e.to_string()))?).map_err(|e| Error::Other(e.to_string()))?;
    // Its libraries can be other builds than the newer JSON's (same shared folder, so both stay).
    crate::download::download_all(http, crate::install::library_jobs(paths, &v.libraries), 8, None).await?;
    let Some(ai) = v.asset_index.as_ref() else { return Ok(()) };
    let ours = crate::download::sha1_file(&paths.asset_index(&ai.id)).unwrap_or_default();
    let want = ai.sha1.clone().unwrap_or_default();
    if ours.eq_ignore_ascii_case(&want) || lock.minecraft.accepted_asset_index_sha1.iter().any(|a| a.eq_ignore_ascii_case(&ours)) { return Ok(()); }
    let assets = super::root(paths).join("vanilla").join("assets");
    let index = assets.join("indexes").join(format!("{}.json", ai.id));
    crate::download::download_all(http, vec![crate::download::Job::new(ai.url.clone(), index.clone()).sha1(ai.sha1.clone())], 1, None).await?;
    #[derive(Deserialize)] struct Obj { hash: String, size: u64 }
    #[derive(Deserialize)] struct Ix { objects: std::collections::HashMap<String, Obj> }
    let ix: Ix = serde_json::from_slice(&std::fs::read(&index).map_err(|e| Error::Other(e.to_string()))?).map_err(|e| Error::Other(e.to_string()))?;
    let jobs: Vec<crate::download::Job> = ix.objects.values().filter(|o| o.hash.len() == 40).map(|o| {
        crate::download::Job::new(format!("https://resources.download.minecraft.net/{}/{}", &o.hash[..2], o.hash), paths.asset_object(&o.hash)).sha1(Some(o.hash.clone())).size(Some(o.size))
    }).collect();
    crate::download::download_all(http, jobs, 16, None).await?;
    let link = assets.join("objects");
    if !link.exists() {
        let target = paths.assets().join("objects");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&target, &link).map_err(|e| Error::Other(format!("Couldn't link {}: {e}", link.display())))?;
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let ok = std::process::Command::new("cmd").arg("/C").arg("mklink").arg("/J").arg(&link).arg(&target)
                .creation_flags(crate::platform::CREATE_NO_WINDOW).status().is_ok_and(|s| s.success());
            if !ok { return Err(Error::Other(format!("Couldn't link {} to the shared assets.", link.display()))); }
        }
    }
    inputs.assets = assets;
    Ok(())
}

/// A Java's home folder from its `java` program (`<home>/bin/java`).
pub fn java_home(java: &Path) -> PathBuf {
    java.parent().and_then(Path::parent).map(Path::to_path_buf).unwrap_or_else(|| java.to_path_buf())
}

/// Whether the build's prepared resources are complete and current (`--check`).
pub async fn check(paths: &Paths, build: &BuildRecord) -> Result<bool> {
    let out_dir = super::prepared_dir(paths, &build.id);
    if !out_dir.is_dir() { return Ok(false); }
    let exe = build.preparer(paths);
    let out = builds::command(&exe).current_dir(build.dir(paths)).arg("--check").arg("--output").arg(&out_dir).output().await
        .map_err(|e| Error::Other(format!("Horizon's preparer couldn't be started: {e}")))?;
    match out.status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(Error::Other(format!("Horizon's preparer couldn't check its resources: {}", String::from_utf8_lossy(&out.stderr).trim()))),
    }
}

/// One line of `--progress json`.
#[derive(Debug, Default, Deserialize, PartialEq)]
pub struct ProgressLine { #[serde(default)] pub message: Option<String>, #[serde(default)] pub fraction: Option<f64>, #[serde(default)] pub error: Option<String> }

pub fn parse_progress(line: &str) -> Option<ProgressLine> { serde_json::from_str(line.trim()).ok() }

/// The command line of a preparation, with only the options this preparer lists.
pub fn prepare_args(options: &[String], inputs: &Inputs, output: &Path) -> Vec<std::ffi::OsString> {
    let has = |o: &str| options.iter().any(|x| x == o);
    let mut a: Vec<std::ffi::OsString> = vec!["--prepare".into(), "--output".into(), output.into()];
    if has("--complete") { a.push("--complete".into()); }
    if has("--progress") { a.extend(["--progress".into(), "json".into()]); }
    for (opt, path) in [("--version-json", &inputs.version_json), ("--client-jar", &inputs.client_jar), ("--libraries-dir", &inputs.libraries),
                        ("--assets-dir", &inputs.assets), ("--server-jar", &inputs.server_jar), ("--java-home", &inputs.java_home)] {
        if has(opt) { a.push(opt.into()); a.push(path.into()); }
    }
    a
}

/// Prepare the build's resources. `progress(fraction 0..=1)`, `log(line)`.
pub async fn prepare(paths: &Paths, build: &BuildRecord, inputs: &Inputs, progress: impl Fn(f64), log: impl Fn(String)) -> Result<()> {
    let out_dir = super::prepared_dir(paths, &build.id);
    std::fs::create_dir_all(&out_dir).map_err(|e| Error::Other(format!("Couldn't create {}: {e}", out_dir.display())))?;
    let exe = build.preparer(paths);
    let mut cmd = builds::command(&exe);
    cmd.current_dir(build.dir(paths)).args(prepare_args(&build.prepare_options(), inputs, &out_dir))
        .env("JAVA_HOME", &inputs.java_home)
        .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).kill_on_drop(true);
    let mut child = cmd.spawn().map_err(|e| Error::Other(format!("Horizon's preparer couldn't be started: {e}")))?;
    let stderr = child.stderr.take();
    let err_tail = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let tail = err_tail.clone();
    let err_task = tokio::spawn(async move {
        let Some(e) = stderr else { return Vec::new() };
        let mut lines = tokio::io::BufReader::new(e).lines();
        let mut all = vec![];
        while let Ok(Some(l)) = lines.next_line().await {
            let mut t = tail.lock().unwrap();
            t.push(l.clone());
            if t.len() > 40 { t.remove(0); }
            all.push(l);
        }
        all
    });
    let mut failure = None;
    if let Some(out) = child.stdout.take() {
        let mut lines = tokio::io::BufReader::new(out).lines();
        while let Ok(Some(l)) = lines.next_line().await {
            match parse_progress(&l) {
                Some(p) => {
                    if let Some(f) = p.fraction { progress(f.clamp(0.0, 1.0)); }
                    if let Some(m) = p.message { log(m); }
                    if let Some(e) = p.error { failure = Some(e); }
                }
                None if !l.trim().is_empty() => log(l),
                None => {}
            }
        }
    }
    let status = child.wait().await.map_err(|e| Error::Other(e.to_string()))?;
    let stderr_lines = err_task.await.unwrap_or_default();
    for l in &stderr_lines { log(l.clone()); }
    if status.success() { return Ok(()); }
    let why = failure.or_else(|| stderr_lines.iter().rev().find(|l| !l.trim().is_empty()).cloned()).unwrap_or_else(|| format!("exit code {:?}", status.code()));
    Err(Error::Other(format!("Horizon couldn't prepare its resources from Minecraft {}: {why}", build.minecraft)))
}

/// The account a game joins with (docs/api/launch.md, "The session JSON"): written to the
/// game's standard input, never on its command line.
#[derive(Debug, Clone, Serialize)]
pub struct SessionJson<'a> {
    pub name: &'a str,
    pub uuid: &'a str,
    pub access_token: &'a str,
    pub user_type: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub xuid: Option<&'a str>,
}

/// How to start one game.
#[derive(Debug, Clone)]
pub struct ClientOptions {
    pub game_dir: PathBuf,
    pub resolution: Option<(u32, u32)>,
    pub fullscreen: bool,
    pub quick_play: Option<crate::launch::QuickPlay>,
}

/// What the game was asked to do but this build can't (so it isn't passed).
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Skipped(pub Vec<String>);

/// `horizon-client`'s arguments for these options, only ones the build lists in `--launch-api`.
pub fn client_args(options: &[String], resources: &Path, o: &ClientOptions) -> Result<(Vec<std::ffi::OsString>, Skipped)> {
    let has = |x: &str| options.iter().any(|n| n == x);
    for needed in ["--resources", "--game-dir", "--session-stdin"] {
        if !has(needed) { return Err(Error::Other(format!("This Horizon build doesn't take {needed}, which Perfect Launcher needs to start it. Pick a newer build."))); }
    }
    let mut a: Vec<std::ffi::OsString> = vec!["--resources".into(), resources.into(), "--game-dir".into(), o.game_dir.clone().into()];
    let mut skipped = Skipped::default();
    if has("--home") { a.extend(["--home".into(), o.game_dir.clone().into()]); }
    if let Some((w, h)) = o.resolution {
        if has("--width") && has("--height") { a.extend(["--width".into(), w.to_string().into(), "--height".into(), h.to_string().into()]); }
        else { skipped.0.push("window size".into()); }
    }
    if o.fullscreen {
        if has("--fullscreen") { a.push("--fullscreen".into()); } else { skipped.0.push("fullscreen".into()); }
    }
    match &o.quick_play {
        Some(crate::launch::QuickPlay::Singleplayer(w)) if has("--quickPlaySingleplayer") => a.extend(["--quickPlaySingleplayer".into(), w.into()]),
        Some(crate::launch::QuickPlay::Multiplayer(s)) if has("--quickPlayMultiplayer") => a.extend(["--quickPlayMultiplayer".into(), s.into()]),
        Some(_) => skipped.0.push("Quick Play".into()),
        None => {}
    }
    a.push("--session-stdin".into());
    Ok((a, skipped))
}

/// The crash report a failed game names on its last stderr line.
pub fn crash_report_line(line: &str) -> Option<&str> {
    line.trim().strip_prefix("Horizon: crash report saved to ").map(str::trim).filter(|p| !p.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opts(list: &[&str]) -> Vec<String> { list.iter().map(|s| s.to_string()).collect() }

    #[test]
    fn client_args_only_use_listed_options() {
        let all = opts(&["--resources", "--game-dir", "--home", "--width", "--height", "--fullscreen", "--session-stdin", "--quickPlaySingleplayer", "--quickPlayMultiplayer"]);
        let o = ClientOptions { game_dir: "/g".into(), resolution: Some((1280, 720)), fullscreen: false, quick_play: Some(crate::launch::QuickPlay::Multiplayer("mc.example:25565".into())) };
        let (a, s) = client_args(&all, Path::new("/p"), &o).unwrap();
        let a: Vec<String> = a.iter().map(|x| x.to_string_lossy().into_owned()).collect();
        assert_eq!(a, ["--resources", "/p", "--game-dir", "/g", "--home", "/g", "--width", "1280", "--height", "720", "--quickPlayMultiplayer", "mc.example:25565", "--session-stdin"]);
        assert!(s.0.is_empty());
        // A build without quick play or sizes: skipped, not passed (it would refuse with exit code 2).
        let few = opts(&["--resources", "--game-dir", "--session-stdin"]);
        let (a, s) = client_args(&few, Path::new("/p"), &o).unwrap();
        assert_eq!(a.len(), 5);
        assert_eq!(s.0, ["window size", "Quick Play"]);
        assert!(client_args(&opts(&["--resources", "--game-dir"]), Path::new("/p"), &o).is_err());
    }

    #[test]
    fn session_json_has_no_xuid_when_unknown() {
        let s = SessionJson { name: "Alex", uuid: "069a79f444e94726a5befca90e38aaf5", access_token: "t", user_type: "msa", xuid: None };
        assert_eq!(serde_json::to_string(&s).unwrap(), r#"{"name":"Alex","uuid":"069a79f444e94726a5befca90e38aaf5","access_token":"t","user_type":"msa"}"#);
    }

    #[test]
    fn progress_lines() {
        assert_eq!(parse_progress(r#"{"fraction": 0.5}"#).unwrap().fraction, Some(0.5));
        assert_eq!(parse_progress(r#"{"message": "Reading the client jar", "other": 1}"#).unwrap().message.as_deref(), Some("Reading the client jar"));
        assert!(parse_progress("plain text").is_none());
        assert_eq!(crash_report_line("Horizon: crash report saved to /g/crash-reports/crash-1.txt"), Some("/g/crash-reports/crash-1.txt"));
        assert_eq!(crash_report_line("Horizon: --width: bad"), None);
    }

    #[test]
    fn prepare_args_follow_the_options() {
        let i = Inputs { version_json: "/v.json".into(), client_jar: "/c.jar".into(), libraries: "/l".into(), assets: "/a".into(), server_jar: "/s.jar".into(), java_home: "/j".into() };
        let a: Vec<String> = prepare_args(&opts(&["--prepare", "--output", "--complete", "--progress", "--server-jar", "--java-home"]), &i, Path::new("/o"))
            .iter().map(|x| x.to_string_lossy().into_owned()).collect();
        assert_eq!(a, ["--prepare", "--output", "/o", "--complete", "--progress", "json", "--server-jar", "/s.jar", "--java-home", "/j"]);
    }
}
