//! Browse: tags per source, project pages, changelogs, and which instances a
//! project fits (engine in launcher_core::content::browse).

use crate::{content_api, e, AppState, Res};
use launcher_core::content::browse::{CategoryList, Compatibility, ProjectPage, RichText};
use launcher_core::content::pager::{VersionPage, VersionQuery};
use launcher_core::content::{FileRef, Kind, ProjectRef, Source};
use launcher_core::instance::Instance;
use std::sync::Arc;
use tauri::State;

/// Tags each enabled source offers for `kind`.
#[tauri::command]
pub async fn content_categories(s: State<'_, Arc<AppState>>, kind: Kind) -> Res<CategoryList> {
    Ok(content_api(&s).categories(kind).await)
}

/// A project's page: from Modrinth when it's there, else CurseForge, else a custom source.
#[tauri::command]
pub async fn project_details(s: State<'_, Arc<AppState>>, kind: Kind, refs: Vec<ProjectRef>) -> Res<ProjectPage> {
    content_api(&s).project_page(&refs, kind).await.map_err(e)
}

/// A version's changelog (null when it has none).
#[tauri::command]
pub async fn version_changelog(s: State<'_, Arc<AppState>>, source: Source, project: String, version: String) -> Res<Option<RichText>> {
    content_api(&s).changelog(&source, &project, &version).await.map_err(e)
}

/// For every instance, the version of the project it would get and what it
/// has installed; only `version` is considered when given.
#[tauri::command]
pub async fn compatible_instances(s: State<'_, Arc<AppState>>, kind: Kind, refs: Vec<ProjectRef>, version: Option<FileRef>) -> Res<Compatibility> {
    let instances = Instance::list(&s.paths);
    Ok(content_api(&s).compatible(&s.paths, &instances, &refs, kind, version).await)
}

/// One page of a project's versions (Browse's Versions list), with the filters
/// applied; what each source returned is kept for paging and filter changes.
#[tauri::command]
pub async fn content_versions_page(s: State<'_, Arc<AppState>>, query: VersionQuery) -> Res<VersionPage> {
    Ok(content_api(&s).versions_page(&query).await)
}
