//! Crash helper: decide whether a game session crashed, analyse it with
//! `launcher_core::crash`, and the commands the crash panel uses.

use crate::{AppState, Res};
use launcher_core::crash::{self, CrashInfo, CrashKind};
use launcher_core::instance::Instance;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};
use tauri::{Listener, Manager, State};

/// Lines of game output kept per instance for analysis.
const TAIL_LINES: usize = 2000;

#[derive(Default)]
pub struct CrashState {
    /// Instances the user pressed Stop on, so their exit isn't a crash.
    stopping: Mutex<HashSet<String>>,
    /// The end of each instance's output in the current or last session.
    tails: Mutex<HashMap<String, VecDeque<String>>>,
    /// The last crash per instance, while the app runs.
    last: Mutex<HashMap<String, CrashInfo>>,
    /// Access tokens of games started this run, hidden from crash text.
    tokens: Mutex<Vec<String>>,
}

/// Remember a session's access token so crash text never shows it.
pub fn note_token(state: &AppState, token: &str) {
    let mut t = state.crash.tokens.lock().unwrap();
    if !t.iter().any(|x| x == token) { t.push(token.to_string()); }
}

/// Crash text with tokens hidden (see `crash::redact_secrets`).
fn clean(state: &AppState, text: &str) -> String {
    let t = state.crash.tokens.lock().unwrap();
    crash::redact_secrets(text, &t.iter().map(String::as_str).collect::<Vec<_>>())
}
fn clean_info(state: &AppState, info: CrashInfo) -> CrashInfo {
    let t = state.crash.tokens.lock().unwrap();
    info.redacted(&t.iter().map(String::as_str).collect::<Vec<_>>())
}

#[derive(Deserialize)]
struct LogEvent { instance: String, line: String }
#[derive(Deserialize)]
struct ProgressEvent { instance: String, stage: String }

/// Keep the tail of every game's output by listening to the events the
/// launcher already sends, and start a fresh tail when a launch begins.
pub fn listen(app: &tauri::AppHandle) {
    let state = app.state::<Arc<AppState>>().inner().clone();
    let s = state.clone();
    app.listen("game-log", move |ev| {
        let Ok(l) = serde_json::from_str::<LogEvent>(ev.payload()) else { return };
        let mut tails = s.crash.tails.lock().unwrap();
        let t = tails.entry(l.instance).or_default();
        if t.len() >= TAIL_LINES { t.pop_front(); }
        t.push_back(l.line);
    });
    app.listen("launch-progress", move |ev| {
        let Ok(p) = serde_json::from_str::<ProgressEvent>(ev.payload()) else { return };
        if p.stage == "metadata" {
            state.crash.tails.lock().unwrap().remove(&p.instance);
            state.crash.stopping.lock().unwrap().remove(&p.instance);
        }
    });
}

/// The user asked the game to stop: its exit isn't a crash.
pub fn mark_stopping(state: &AppState, id: &str) { state.crash.stopping.lock().unwrap().insert(id.to_string()); }

#[cfg(unix)]
fn signal_of(status: &std::process::ExitStatus) -> Option<i32> { std::os::unix::process::ExitStatusExt::signal(status) }
#[cfg(not(unix))]
fn signal_of(_: &std::process::ExitStatus) -> Option<i32> { None }

/// Called when the game exits. Returns the analysis if the session crashed:
/// a non-zero exit, a signal the user didn't cause with Stop, or a crash
/// report / JVM fatal error log written since `started`.
pub async fn on_exit(state: &Arc<AppState>, id: &str, status: Option<std::process::ExitStatus>, started: SystemTime) -> Option<CrashInfo> {
    let stopped = state.crash.stopping.lock().unwrap().remove(id);
    let code = status.and_then(|s| s.code());
    let signal = status.as_ref().and_then(signal_of);
    let inst = Instance::load(&state.paths, id).ok()?;
    // File times can be coarse; a little slack keeps a report written right away.
    let since = started.checked_sub(Duration::from_secs(2)).unwrap_or(started);
    let tail: Vec<String> = state.crash.tails.lock().unwrap().get(id).map(|t| t.iter().cloned().collect()).unwrap_or_default();

    let st = state.clone();
    let info = tauri::async_runtime::spawn_blocking(move || {
        let (report, hs) = crash::crash_files(&inst.game_dir(&st.paths), Some(since));
        let new_files = report.is_some() || hs.is_some();
        let crashed = new_files || (!stopped && (code.is_some_and(|c| c != 0) || signal.is_some()));
        if !crashed { return None; }
        Some(crash::analyze_instance(&st.paths, &inst, Some(since), &tail))
    }).await.ok().flatten()?;

    let mut info = info.unwrap_or_else(|| CrashInfo {
        file: None, kind: CrashKind::Unknown,
        summary: match (code, signal) {
            (Some(c), _) => format!("The game closed unexpectedly (exit code {c})."),
            (None, Some(s)) => format!("The game was ended by signal {s}."),
            _ => "The game closed unexpectedly.".into(),
        },
        suspects: vec![],
        details: vec!["No crash report was written. The game's log may tell more.".into()],
    });
    if let Some(d) = exit_detail(code, signal) { info.details.push(d); }
    let info = clean_info(state, info);
    state.crash.last.lock().unwrap().insert(id.to_string(), info.clone());
    Some(info)
}

/// When a Horizon game exits (docs/api/launch.md, "When it ends"): 0 is a quit, 2 a command
/// line it refused (stderr names the option), 1 and 101 a crash whose report the last stderr
/// line names. A Stop press isn't a crash.
pub fn horizon_exit(state: &Arc<AppState>, id: &str, status: Option<std::process::ExitStatus>, game: &std::path::Path, stderr: &[String]) -> Option<CrashInfo> {
    let stopped = state.crash.stopping.lock().unwrap().remove(id);
    let code = status.and_then(|s| s.code());
    let signal = status.as_ref().and_then(signal_of);
    let last = stderr.iter().rev().find(|l| !l.trim().is_empty()).cloned();
    let info = match code {
        Some(0) => return None,
        _ if stopped => return None,
        Some(2) => CrashInfo {
            file: None, kind: CrashKind::Launch,
            summary: "Horizon refused how Perfect Launcher started it.".into(), suspects: vec![],
            details: vec![last.unwrap_or_default(), "This is a problem in Perfect Launcher, not in your game: try another Horizon build, and please report it.".into()],
        },
        _ => {
            let report = stderr.iter().rev().find_map(|l| launcher_core::horizon::prepare::crash_report_line(l)).map(std::path::PathBuf::from);
            // Shown in the crash panel when it's one of the game folder's crash reports.
            let file = report.as_ref().and_then(|p| p.strip_prefix(game).ok()).map(|r| r.to_string_lossy().replace('\\', "/"))
                .filter(|r| crash::crash_file_path(game, r).is_some());
            let mut details: Vec<String> = stderr.iter().rev().filter(|l| !l.trim().is_empty() && launcher_core::horizon::prepare::crash_report_line(l).is_none()).take(6).cloned().collect();
            details.reverse();
            if let Some(p) = &report && file.is_none() { details.push(format!("Horizon saved a crash report at {}.", p.display())); }
            if let Some(d) = exit_detail(code, signal) { details.push(d); }
            CrashInfo {
                file, kind: CrashKind::Game,
                summary: match code { Some(101) => "Horizon panicked and closed.".into(), Some(c) => format!("Horizon stopped on an error (exit code {c})."), None => "Horizon closed unexpectedly.".into() },
                suspects: vec![], details,
            }
        }
    };
    let info = clean_info(state, info);
    state.crash.last.lock().unwrap().insert(id.to_string(), info.clone());
    Some(info)
}

/// What an exit code or signal says, when it says something.
fn exit_detail(code: Option<i32>, signal: Option<i32>) -> Option<String> {
    match (code, signal) {
        (_, Some(9)) => Some("The system ended the game (SIGKILL). This often happens when the computer runs out of memory.".into()),
        (_, Some(s @ (4 | 6 | 7 | 10 | 11))) => Some(format!("Java itself crashed (signal {s}).")),
        (Some(c), _) if (c as u32) >= 0xC000_0000 => Some(format!("Java crashed with Windows error 0x{:08X}.", c as u32)),
        _ => None,
    }
}

/// The last crash seen for an instance while the app has been running.
#[tauri::command]
pub fn last_crash(s: State<'_, Arc<AppState>>, id: String) -> Option<CrashInfo> {
    s.crash.last.lock().unwrap().get(&id).cloned()
}

/// Analyse the newest crash files of an instance again (e.g. a crash from
/// before the app started). None when there's nothing to analyse.
#[tauri::command]
pub async fn analyze_last_crash(s: State<'_, Arc<AppState>>, id: String) -> Res<Option<CrashInfo>> {
    let inst = Instance::load(&s.paths, &id).map_err(|_| "That instance doesn't exist anymore.".to_string())?;
    let tail: Vec<String> = s.crash.tails.lock().unwrap().get(&id).map(|t| t.iter().cloned().collect()).unwrap_or_default();
    let st = s.inner().clone();
    let info = tauri::async_runtime::spawn_blocking(move || {
        let game = inst.game_dir(&st.paths);
        let (report, hs) = crash::crash_files(&game, None);
        // Only the log of a session we saw, or a real crash file, is worth showing.
        if report.is_none() && hs.is_none() && tail.is_empty() { return None; }
        crash::analyze_instance(&st.paths, &inst, None, &tail)
    }).await.map_err(|_| "Couldn't analyse the crash.".to_string())?;
    let info = info.map(|i| clean_info(&s, i));
    if let Some(i) = &info { s.crash.last.lock().unwrap().insert(id, i.clone()); }
    Ok(info)
}

#[derive(Serialize)]
pub struct CrashFile { path: String, text: String }

/// A crash file's full path (to open it) and its text (to copy it).
#[tauri::command]
pub fn crash_file(s: State<'_, Arc<AppState>>, id: String, file: String) -> Res<CrashFile> {
    let inst = Instance::load(&s.paths, &id).map_err(|_| "That instance doesn't exist anymore.".to_string())?;
    let path = crash::crash_file_path(&inst.game_dir(&s.paths), &file).ok_or("That isn't a crash file.")?;
    let bytes = std::fs::read(&path).map_err(|_| "The crash report is gone.".to_string())?;
    let mut text = String::from_utf8_lossy(&bytes).into_owned();
    if text.len() > 2 << 20 {
        let mut cut = text.len() - (2 << 20);
        while !text.is_char_boundary(cut) { cut += 1; }
        text = text.split_off(cut);
    }
    // JVM fatal error logs (hs_err_pid*.log) contain the whole command line, token included.
    Ok(CrashFile { path: path.display().to_string(), text: clean(&s, &text) })
}

/// The game's log from its last session (`logs/latest.log`, the end of it), with tokens hidden.
#[tauri::command]
pub fn previous_log(s: State<'_, Arc<AppState>>, id: String) -> Res<Option<String>> {
    let inst = Instance::load(&s.paths, &id).map_err(|_| "That instance doesn't exist anymore.".to_string())?;
    let Ok(bytes) = std::fs::read(inst.game_dir(&s.paths).join("logs").join("latest.log")) else { return Ok(None) };
    let start = bytes.len().saturating_sub(1 << 20);
    let text = String::from_utf8_lossy(&bytes[start..]).into_owned();
    Ok(Some(clean(&s, &text)))
}

/// The instance's `logs` folder (created if missing), for "Open logs folder".
#[tauri::command]
pub fn logs_folder(s: State<'_, Arc<AppState>>, id: String) -> Res<String> {
    let inst = Instance::load(&s.paths, &id).map_err(|_| "That instance doesn't exist anymore.".to_string())?;
    let dir = inst.game_dir(&s.paths).join("logs");
    std::fs::create_dir_all(&dir).map_err(|err| format!("Couldn't create the logs folder: {err}"))?;
    Ok(dir.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_details() {
        assert!(exit_detail(None, Some(9)).unwrap().contains("out of memory"));
        assert_eq!(exit_detail(Some(-1073741819), None).unwrap(), "Java crashed with Windows error 0xC0000005.");
        assert_eq!(exit_detail(Some(1), None), None);
    }
}
