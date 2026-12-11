//! Commands for changing an instance's Minecraft version and loader (taking
//! its content along), and for duplicating instances.

use crate::{content_api, e, AppState, ManualDownload, Res};
use launcher_core::content::retarget::{self, Changed, Failed, Options, Plan, Target};
use launcher_core::instance::{Instance, Loader};
use serde::Serialize;
use std::sync::Arc;
use tauri::{Emitter, State};

/// What changing the version would do to each content item.
#[tauri::command]
pub async fn retarget_plan(s: State<'_, Arc<AppState>>, id: String, minecraft: String, loader: Loader) -> Res<Plan> {
    let inst = Instance::load(&s.paths, &id).map_err(e)?;
    horizon_switch(&inst, &loader)?;
    let global_java = s.settings.lock().unwrap().java_path.clone();
    Ok(retarget::plan(&content_api(&s), &s.paths, &inst, &Target { minecraft, loader }, global_java.as_deref()).await)
}

/// Horizon and Java are different games: an instance doesn't move between them
/// (and a Horizon instance changes its build in its own settings).
fn horizon_switch(inst: &Instance, loader: &Loader) -> Res<()> {
    use launcher_core::instance::LoaderKind::Horizon;
    match (inst.loader.kind == Horizon, loader.kind == Horizon) {
        (false, true) => Err("A Java instance can't become a Horizon one: Horizon is a different game, and Java mods don't work in it. Make a new Horizon instance instead.".into()),
        (true, false) => Err("A Horizon instance can't become a Java one: Horizon's mods don't work in Minecraft: Java Edition. Make a new instance instead.".into()),
        (true, true) => Err("Change a Horizon instance's build in its settings.".into()),
        _ => Ok(()),
    }
}

#[derive(Clone, Serialize)]
struct RetargetProgress { instance: String, stage: String, done: usize, total: usize }

#[derive(Serialize)]
pub struct RetargetResult {
    instance: Instance,
    updated: Vec<Changed>,
    kept: usize,
    disabled: Vec<String>,
    removed: Vec<String>,
    unknown: usize,
    failed: Vec<Failed>,
    manual: Vec<ManualDownload>,
    notices: Vec<String>,
}

/// Change instance `id` (or a copy of it) to `minecraft` + `loader`. Progress
/// goes out as `retarget-progress` events for `id`.
#[tauri::command]
pub async fn retarget_apply(app: tauri::AppHandle, s: State<'_, Arc<AppState>>, id: String, minecraft: String, loader: Loader, options: Options) -> Res<RetargetResult> {
    if !options.copy { s.not_busy(&id, "changing its version")?; }
    let inst = Instance::load(&s.paths, &id).map_err(e)?;
    horizon_switch(&inst, &loader)?;
    let progress = move |stage: &str, done: usize, total: usize| {
        let _ = app.emit("retarget-progress", RetargetProgress { instance: id.clone(), stage: stage.into(), done, total });
    };
    let global_java = s.settings.lock().unwrap().java_path.clone();
    let o = retarget::apply(&content_api(&s), &s.paths, &inst, &Target { minecraft, loader }, options, global_java.as_deref(), &progress).await.map_err(e)?;
    Ok(RetargetResult {
        instance: o.instance, updated: o.updated, kept: o.kept, disabled: o.disabled, removed: o.removed, unknown: o.unknown, failed: o.failed,
        manual: o.manual.into_iter().map(|(name, url)| ManualDownload { name, url }).collect(), notices: o.notices,
    })
}

/// Copy an instance, with everything in it, as "<name> (copy)".
#[tauri::command]
pub fn duplicate_instance(s: State<'_, Arc<AppState>>, id: String) -> Res<Instance> {
    let inst = Instance::load(&s.paths, &id).map_err(e)?;
    inst.duplicate(&s.paths, &format!("{} (copy)", inst.name)).map_err(|err| format!("Couldn't copy the instance: {err}"))
}
