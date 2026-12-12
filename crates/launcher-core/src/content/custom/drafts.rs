//! Perfect Source Tool's unsaved changes: edits are staged as an op log
//! ([`DraftOp`]) instead of being committed one by one. The draft the tool
//! shows is the source as it is on GitHub (`Session::base`) with the ops
//! replayed on it, each with the time it was made; "Save" commits them all as
//! one commit ([`Session::commit_all`]).
//!
//! - Ops merge as they're staged: a later edit of a project or version
//!   replaces the earlier one, deleting something drops the earlier ops on it
//!   (and deleting something that only exists in the draft drops the delete
//!   too). New projects and versions keep the id they were given when staged.
//! - Each op remembers what its target looked like on GitHub (a hash). When
//!   GitHub moved on ([`Session::rebase`]), an op whose target changed there
//!   is a [`Conflict`] until the person keeps theirs or takes GitHub's;
//!   ops that can't be applied any more (an id GitHub now uses, a project
//!   that's gone) are conflicts too. Nothing is ever silently renamed.
//! - The log is kept in `<data>/source-tool-drafts/<owner>__<repo>/<branch>.json`
//!   with new icons beside it in `icons/<op id>.png` ([`DraftFile`]).

use super::format::Problem;
use super::github::{GitHub, CHANGED};
use super::publish::{apply, build_index, check, commit, Change, Draft, Edit, IconChange, Session};
use crate::error::IoCtx;
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// A new icon in an op: kept in `icons/<op id>.png` beside the draft file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IconState { #[default] Keep, Set, Remove }

/// One unsaved change.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DraftOp {
    pub id: String,
    /// When it was made (RFC 3339): replays use this as "now".
    pub at: String,
    /// The edit, with the ids a new project or version was given when staged.
    /// A new icon's bytes ride in `Edit::Project.icon` (saved as a file).
    pub edit: Edit,
    /// Whether `edit` sets or removes the icon (its bytes are in the file next to the draft).
    #[serde(default)]
    pub icon: IconState,
    /// What it said when staged (shown while it can't be replayed).
    #[serde(default)]
    pub message: String,
    /// Release files uploaded for this change (unused once it's discarded).
    #[serde(default)]
    pub assets: Vec<String>,
    /// Release files to delete once the change is saved (ones the published source still uses).
    #[serde(default)]
    pub assets_to_delete: Vec<String>,
    /// A hash of what the target looked like on GitHub when this was made.
    #[serde(default)]
    pub base: Option<String>,
}

/// Why an op can't be replayed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Conflict {
    pub reason: String,
    /// GitHub changed the same thing: "Keep mine" applies this on top of it.
    /// False when the change can't apply at all (only discarding helps).
    pub can_keep: bool,
}

/// What an op is about.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Target { Source, Project(String), Version(String, String) }

fn target_before(e: &Edit) -> Target {
    match e {
        Edit::Init { .. } | Edit::Source { .. } => Target::Source,
        Edit::Project { project, .. } => Target::Project(project.project.id.clone()),
        Edit::DeleteProject { id } => Target::Project(id.clone()),
        Edit::Version { project_id, version, original_id } => Target::Version(project_id.clone(), original_id.clone().unwrap_or_else(|| version.version.id.clone())),
        Edit::DeleteVersion { project_id, version_id } => Target::Version(project_id.clone(), version_id.clone()),
    }
}
/// The target after the op (a version can change its id).
fn target_after(e: &Edit) -> Target {
    match e {
        Edit::Version { project_id, version, .. } => Target::Version(project_id.clone(), version.version.id.clone()),
        e => target_before(e),
    }
}
fn project_of(e: &Edit) -> Option<&str> {
    match target_before(e) { Target::Source => None, Target::Project(_) | Target::Version(..) => match e {
        Edit::Project { project, .. } => Some(project.project.id.as_str()),
        Edit::DeleteProject { id } => Some(id.as_str()),
        Edit::Version { project_id, .. } | Edit::DeleteVersion { project_id, .. } => Some(project_id.as_str()),
        _ => None,
    } }
}
fn is_new_project(e: &Edit) -> bool { matches!(e, Edit::Project { is_new: true, .. }) }
fn is_new_version(e: &Edit) -> bool { matches!(e, Edit::Version { original_id: None, .. }) }

pub fn kind_of(e: &Edit) -> &'static str {
    match e {
        Edit::Init { .. } => "init", Edit::Source { .. } => "source", Edit::Project { .. } => "project",
        Edit::DeleteProject { .. } => "delete_project", Edit::Version { .. } => "version", Edit::DeleteVersion { .. } => "delete_version",
    }
}

fn hash<T: Serialize>(v: &T) -> String { crate::skins::sha1_hex(&serde_json::to_vec(v).expect("JSON")) }

/// A hash of what `e`'s target is in `d` ("-" when it isn't there). Fields the
/// tool derives (a project's Minecraft versions, loaders, `updated`) are left
/// out, so a version added on GitHub isn't a conflict for an edit of the project.
fn target_hash(e: &Edit, d: &Draft) -> String {
    let project = |id: &str| d.projects.iter().find(|p| p.id() == id);
    match e {
        Edit::Init { .. } | Edit::Source { .. } => if d.initialized { hash(&d.meta) } else { "-".into() },
        Edit::Project { project: p, .. } => match project(&p.project.id) {
            Some(dp) => {
                let mut doc = dp.project.clone();
                doc.project.game_versions.clear();
                doc.project.loaders.clear();
                doc.project.updated.clear();
                hash(&(doc, &dp.broken))
            }
            None => "-".into(),
        },
        Edit::DeleteProject { id } => project(id).map(|dp| hash(&(&dp.project, &dp.versions, &dp.broken))).unwrap_or_else(|| "-".into()),
        Edit::Version { .. } | Edit::DeleteVersion { .. } => {
            let Target::Version(p, v) = target_before(e) else { unreachable!() };
            project(&p).and_then(|dp| dp.versions.iter().find(|x| x.version.id == v)).map(hash).unwrap_or_else(|| "-".into())
        }
    }
}

/// An op id: time-ordered and unique.
fn new_op_id() -> String {
    let mut b = [0u8; 4];
    let _ = getrandom::fill(&mut b);
    format!("{}-{}", chrono::Utc::now().format("%Y%m%d%H%M%S%3f"), hex::encode(b))
}

/// `ops` with `new` merged in (see the module docs). Returns false when
/// `new` cancelled out (it deleted something that only the draft had).
pub fn merge(ops: &mut Vec<DraftOp>, mut new: DraftOp) -> bool {
    match &new.edit {
        Edit::Source { .. } | Edit::Init { .. } => {
            if let Some(i) = ops.iter().position(|o| matches!(o.edit, Edit::Source { .. })) && matches!(new.edit, Edit::Source { .. }) {
                new.base = ops[i].base.clone();
                new.assets = union(&ops[i].assets, &new.assets);
                ops[i] = new;
                return true;
            }
        }
        Edit::Project { project, is_new, .. } => {
            let id = project.project.id.clone();
            if !is_new && let Some(i) = ops.iter().position(|o| matches!(&o.edit, Edit::Project { project, .. } if project.project.id == id)) {
                let old = &ops[i];
                let was_new = is_new_project(&old.edit);
                // A later edit without a new icon keeps the earlier op's icon change.
                if let (Edit::Project { icon, is_new, .. }, Edit::Project { icon: old_icon, .. }) = (&mut new.edit, &old.edit) {
                    *is_new = was_new;
                    if **icon == IconChange::Keep { *icon = old_icon.clone(); new.icon = old.icon; }
                }
                new.base = old.base.clone();
                new.assets = union(&old.assets, &new.assets);
                new.assets_to_delete = union(&old.assets_to_delete, &new.assets_to_delete);
                ops[i] = new;
                return true;
            }
        }
        Edit::DeleteProject { id } => {
            let id = id.clone();
            let draft_only = ops.iter().any(|o| is_new_project(&o.edit) && project_of(&o.edit) == Some(id.as_str()));
            let dropped: Vec<DraftOp> = ops.iter().filter(|o| project_of(&o.edit) == Some(id.as_str())).cloned().collect();
            ops.retain(|o| project_of(&o.edit) != Some(id.as_str()));
            if draft_only { return false; }
            if let Some(first) = dropped.iter().find(|o| matches!(o.edit, Edit::Project { .. })) { new.base = first.base.clone(); }
            for d in &dropped { new.assets = union(&new.assets, &d.assets); new.assets_to_delete = union(&new.assets_to_delete, &d.assets_to_delete); }
        }
        Edit::Version { original_id: Some(orig), project_id, .. } => {
            let orig = orig.clone();
            let key = Target::Version(project_id.clone(), orig.clone());
            if let Some(i) = ops.iter().position(|o| matches!(o.edit, Edit::Version { .. }) && target_after(&o.edit) == key) {
                let old = &ops[i];
                if let (Edit::Version { original_id, version, .. }, Edit::Version { original_id: first, .. }) = (&mut new.edit, &old.edit) {
                    if version.version.id.trim().is_empty() { version.version.id = orig.clone(); }
                    *original_id = first.clone();
                }
                new.base = old.base.clone();
                new.assets = union(&old.assets, &new.assets);
                new.assets_to_delete = union(&old.assets_to_delete, &new.assets_to_delete);
                ops[i] = new;
                return true;
            }
        }
        Edit::DeleteVersion { project_id, version_id } => {
            let key = Target::Version(project_id.clone(), version_id.clone());
            let earlier: Vec<DraftOp> = ops.iter().filter(|o| matches!(o.edit, Edit::Version { .. }) && target_after(&o.edit) == key).cloned().collect();
            ops.retain(|o| !(matches!(o.edit, Edit::Version { .. }) && target_after(&o.edit) == key));
            if earlier.iter().any(|o| is_new_version(&o.edit)) { return false; }
            if let Some(first) = earlier.first() { new.base = first.base.clone(); }
            for d in &earlier { new.assets = union(&new.assets, &d.assets); new.assets_to_delete = union(&new.assets_to_delete, &d.assets_to_delete); }
        }
        Edit::Version { .. } => {}
    }
    ops.push(new);
    true
}

fn union(a: &[String], b: &[String]) -> Vec<String> {
    let mut v = a.to_vec();
    for x in b { if !v.contains(x) { v.push(x.clone()); } }
    v
}

/// `ops` replayed on `base`, each as of its own time: the draft, and per op
/// what it wrote or why it couldn't be applied.
pub fn replay(base: &Draft, ops: &[DraftOp], repo: &str) -> (Draft, Vec<std::result::Result<Change, Conflict>>) {
    let mut d = base.clone();
    let mut out = Vec::with_capacity(ops.len());
    // New projects that couldn't be added: what was staged for them can't apply either.
    let mut blocked: HashSet<String> = HashSet::new();
    for op in ops {
        let r = (|| {
            if let Some(p) = project_of(&op.edit) && blocked.contains(p) && !is_new_project(&op.edit) {
                return Err(Conflict { reason: "It belongs to a new project that can't be added.".into(), can_keep: false });
            }
            match &op.edit {
                Edit::Project { project, is_new: true, .. } if d.projects.iter().any(|p| p.id() == project.project.id) => {
                    return Err(Conflict { reason: format!("GitHub already has a project with the id “{}”.", project.project.id), can_keep: false });
                }
                Edit::Version { project_id, version, original_id: None } if !version.version.id.is_empty()
                    && d.projects.iter().any(|p| p.id() == project_id && p.versions.iter().any(|v| v.version.id == version.version.id)) => {
                    return Err(Conflict { reason: format!("GitHub already has a version with the id “{}”.", version.version.id), can_keep: false });
                }
                _ => {}
            }
            if let Some(b) = &op.base && *b != target_hash(&op.edit, base) {
                let gone = target_hash(&op.edit, base) == "-";
                return Err(Conflict { reason: if gone { "Deleted on GitHub since you made this change.".into() } else { "Changed on GitHub since you made this change.".into() }, can_keep: true });
            }
            let mut t = d.clone();
            let c = apply(&mut t, op.edit.clone(), &op.at, "", repo).map_err(|e| Conflict { reason: e.to_string(), can_keep: false })?;
            d = t;
            Ok(c)
        })();
        if r.is_err() && is_new_project(&op.edit) && let Some(p) = project_of(&op.edit) { blocked.insert(p.to_string()); }
        out.push(r);
    }
    (d, out)
}

/// An unsaved change, as the tool lists it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PendingChange {
    pub id: String,
    pub at: String,
    pub message: String,
    /// "init", "source", "project", "delete_project", "version" or "delete_version".
    pub kind: String,
    pub project: Option<String>,
    pub version: Option<String>,
    /// "new", "modified" or "deleted".
    pub state: String,
    pub assets: Vec<String>,
    pub assets_to_delete: Vec<String>,
    pub conflict: Option<Conflict>,
}

/// What staging an edit did.
#[derive(Debug, Clone, Serialize)]
pub struct Staged {
    /// False when the edit would add errors (listed in `problems`); nothing was staged.
    pub staged: bool,
    /// The new errors (not staged), or the warnings left (staged).
    pub problems: Vec<Problem>,
    pub message: String,
    pub project: Option<String>,
    /// Release files to delete now: they were only in the draft and nothing uses them any more.
    #[serde(skip)]
    pub delete_now: Vec<String>,
}

/// What discarding a change did, or would take with it.
#[derive(Debug, Clone)]
pub struct Discarded {
    /// False when other changes depend on it and `cascade` wasn't given: nothing was discarded.
    pub done: bool,
    /// The changes that can't apply without it.
    pub dependents: Vec<PendingChange>,
    /// The ops that were discarded.
    pub removed: Vec<DraftOp>,
}

/// What a commit of every unsaved change did.
#[derive(Debug, Clone, Serialize)]
pub struct Committed {
    /// False when the changes together add errors (listed in `problems`); nothing was written.
    pub saved: bool,
    pub problems: Vec<Problem>,
    pub message: String,
    /// Release files to delete now that the changes are saved (nothing uses them any more).
    #[serde(skip)]
    pub delete_after: Vec<String>,
}

fn errors(d: &Draft) -> HashSet<(String, String)> {
    check(d).into_iter().filter(Problem::is_error).map(|p| (p.file, p.message)).collect()
}

/// Every file URL a draft's versions use.
pub fn used_urls(d: &Draft) -> HashSet<String> {
    d.projects.iter().flat_map(|p| p.versions.iter()).flat_map(|v| v.version.files.iter()).map(|f| f.url.clone()).collect()
}

/// `title`, then "and N more" and a list of every change, as a commit message.
pub fn commit_message(messages: &[String], title: Option<&str>) -> String {
    let first = messages.first().cloned().unwrap_or_default();
    let title = match title.map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) => t.to_string(),
        None if messages.len() > 1 => format!("{first} and {} more", messages.len() - 1),
        None => first,
    };
    if messages.len() < 2 { return title; }
    format!("{title}\n\n{}", messages.iter().map(|m| format!("- {m}")).collect::<Vec<_>>().join("\n"))
}

impl Session {
    /// Replay the unsaved changes on the source as it is on GitHub.
    pub fn replay(&mut self) {
        let (d, rs) = replay(&self.base, &self.ops, &self.repo);
        self.draft = d;
        self.conflicts = rs.into_iter().map(|r| r.err()).collect();
    }

    /// Use `ops` (read from disk) as the unsaved changes.
    pub fn set_ops(&mut self, ops: Vec<DraftOp>) {
        self.ops = ops;
        self.replay();
    }

    /// The unsaved changes, oldest first.
    pub fn changes(&self) -> Vec<PendingChange> {
        let (_, rs) = replay(&self.base, &self.ops, &self.repo);
        self.ops.iter().zip(rs).map(|(o, r)| pending(o, r)).collect()
    }

    /// Stage `edit` as an unsaved change, if it adds no errors. Errors in the
    /// edit itself (a taken slug, a missing title…) are sentences.
    /// `assets`: release files uploaded for it; `delete`: release files to
    /// delete (now when only the draft used them, else after the commit).
    pub fn stage(&mut self, mut edit: Edit, author: &str, assets: Vec<String>, delete: Vec<String>) -> Result<Staged> {
        let now = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
        let before = errors(&self.draft);
        let mut d = self.draft.clone();
        let change = apply(&mut d, edit.clone(), &now, author, &self.repo)?;
        let after = check(&d);
        let fresh: Vec<Problem> = after.iter().filter(|p| p.is_error() && !before.contains(&(p.file.clone(), p.message.clone()))).cloned().collect();
        if !fresh.is_empty() {
            return Ok(Staged { staged: false, problems: fresh, message: change.message, project: change.project, delete_now: vec![] });
        }
        // Replays keep the ids (and author) given now.
        match &mut edit {
            Edit::Project { project, is_new: true, .. } => {
                if let Some(id) = &change.project { project.project.id = id.clone(); }
                if project.project.author.trim().is_empty() { project.project.author = author.to_string(); }
            }
            Edit::Version { version, original_id: None, .. } => { if let Some(id) = &change.version { version.version.id = id.clone(); } }
            _ => {}
        }
        let icon = match &edit { Edit::Project { icon, .. } => match **icon { IconChange::Keep => IconState::Keep, IconChange::Set(_) => IconState::Set, IconChange::Remove => IconState::Remove }, _ => IconState::Keep };
        let base = Some(target_hash(&edit, &self.base));
        let target = target_after(&edit);
        let op = DraftOp { id: new_op_id(), at: now, edit, icon, message: change.message.clone(), assets, assets_to_delete: vec![], base };
        let kept = merge(&mut self.ops, op);
        self.replay();
        // Files to delete: after the commit when the published source uses them, else now (if nothing in the draft does).
        let (published, drafted) = (used_urls(&self.base), used_urls(&self.draft));
        let mut delete_now = vec![];
        let mut later = vec![];
        for u in delete {
            if published.contains(&u) { later.push(u); } else if !drafted.contains(&u) { delete_now.push(u); }
        }
        if kept && let Some(o) = self.ops.iter_mut().rev().find(|o| target_after(&o.edit) == target) {
            o.assets_to_delete = union(&o.assets_to_delete, &later);
        }
        let warnings = check(&self.draft).into_iter().filter(|p| !p.is_error()).collect();
        Ok(Staged { staged: true, problems: warnings, message: change.message, project: change.project, delete_now })
    }

    /// Discard the change `id`. Changes that can't apply without it are
    /// returned first (`done` false) unless `cascade`, which discards them too.
    pub fn discard(&mut self, id: &str, cascade: bool) -> Result<Discarded> {
        if !self.ops.iter().any(|o| o.id == id) { return Err(Error::Other("That change isn't there any more.".into())); }
        let failing = |ops: &[DraftOp]| -> HashSet<String> {
            let (_, rs) = replay(&self.base, ops, &self.repo);
            ops.iter().zip(rs).filter(|(_, r)| r.is_err()).map(|(o, _)| o.id.clone()).collect()
        };
        let already = failing(&self.ops);
        let mut gone: HashSet<String> = HashSet::from([id.to_string()]);
        loop {
            let rest: Vec<DraftOp> = self.ops.iter().filter(|o| !gone.contains(&o.id)).cloned().collect();
            let newly: Vec<String> = failing(&rest).into_iter().filter(|x| !already.contains(x)).collect();
            if newly.is_empty() { break; }
            gone.extend(newly);
        }
        let current = self.changes();
        let dependents: Vec<PendingChange> = current.into_iter().filter(|c| c.id != id && gone.contains(&c.id)).collect();
        if !dependents.is_empty() && !cascade { return Ok(Discarded { done: false, dependents, removed: vec![] }); }
        let removed: Vec<DraftOp> = self.ops.iter().filter(|o| gone.contains(&o.id)).cloned().collect();
        self.ops.retain(|o| !gone.contains(&o.id));
        self.replay();
        Ok(Discarded { done: true, dependents, removed })
    }

    /// A conflict: keep this change on top of what's on GitHub now (`keep`),
    /// or discard it and take GitHub's.
    pub fn resolve(&mut self, id: &str, keep: bool) -> Result<Vec<DraftOp>> {
        let i = self.ops.iter().position(|o| o.id == id).ok_or_else(|| Error::Other("That change isn't there any more.".into()))?;
        if keep {
            self.ops[i].base = Some(target_hash(&self.ops[i].edit, &self.base));
            self.replay();
            Ok(vec![])
        } else {
            Ok(self.discard(id, true)?.removed)
        }
    }

    /// Read the branch again and replay the unsaved changes on it. Changes
    /// whose target changed on GitHub become conflicts.
    pub async fn rebase(&mut self, gh: &GitHub) -> Result<()> {
        let mut fresh = Session::load(gh, &self.repo, Some(&self.branch)).await?;
        fresh.ops = std::mem::take(&mut self.ops);
        *self = fresh;
        self.replay();
        Ok(())
    }

    /// Commit every unsaved change as one commit, if the branch is still at
    /// `expected`, nothing conflicts and together they add no errors.
    /// `message`: the commit's title (default: the first change's, "and N more").
    pub async fn commit_all(&mut self, gh: &GitHub, expected: &str, message: Option<&str>) -> Result<Committed> {
        if expected != self.head { return Err(Error::Other(CHANGED.into())); }
        if self.ops.is_empty() { return Err(Error::Other("There are no changes to save.".into())); }
        let (mut draft, rs) = replay(&self.base, &self.ops, &self.repo);
        if rs.iter().any(|r| r.is_err()) {
            return Err(Error::Other("Some changes conflict with what's on GitHub now. Keep yours or take GitHub's for each of them first.".into()));
        }
        let changes: Vec<Change> = rs.into_iter().map(|r| r.expect("checked")).collect();
        // Every path once, as the last change left it.
        let mut writes: Vec<(String, Option<Vec<u8>>)> = vec![];
        for c in &changes {
            for (path, bytes) in &c.writes {
                match writes.iter().position(|(p, _)| p == path) { Some(i) => writes[i].1 = bytes.clone(), None => writes.push((path.clone(), bytes.clone())) }
            }
        }
        // Changed projects are as of this commit, so launchers notice them.
        let now = chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string();
        let touched: HashSet<&str> = changes.iter().filter_map(|c| c.project.as_deref()).collect();
        for p in draft.projects.iter_mut() { if touched.contains(p.id()) && p.broken.is_none() { p.date_modified = now.clone(); } }
        let mut index = serde_json::to_vec_pretty(&build_index(&draft)).expect("JSON");
        index.push(b'\n');
        writes.retain(|(p, _)| p != "index.json");
        writes.push(("index.json".into(), Some(index)));
        // Deleting a file that isn't there makes GitHub refuse the whole tree.
        writes.retain(|(p, b)| b.is_some() || self.files.contains(p));

        let before = errors(&self.base);
        let after = check(&draft);
        let fresh: Vec<Problem> = after.iter().filter(|p| p.is_error() && !before.contains(&(p.file.clone(), p.message.clone()))).cloned().collect();
        let messages: Vec<String> = changes.iter().map(|c| c.message.clone()).collect();
        let full = commit_message(&messages, message);
        let title = full.lines().next().unwrap_or_default().to_string();
        if !fresh.is_empty() { return Ok(Committed { saved: false, problems: fresh, message: title, delete_after: vec![] }); }

        let head = commit(gh, &self.repo, &self.branch, &self.head, &full, &writes).await?;
        for (p, b) in &writes { if b.is_some() { self.files.insert(p.clone()); } else { self.files.remove(p); } }
        let used = used_urls(&draft);
        let mut delete_after: Vec<String> = vec![];
        for o in &self.ops { for u in &o.assets_to_delete { if !used.contains(u) && !delete_after.contains(u) { delete_after.push(u.clone()); } } }
        self.head = head;
        self.base = draft.clone();
        self.draft = draft;
        self.ops.clear();
        self.conflicts.clear();
        Ok(Committed { saved: true, problems: after.into_iter().filter(|p| !p.is_error()).collect(), message: title, delete_after })
    }
}

fn pending(o: &DraftOp, r: std::result::Result<Change, Conflict>) -> PendingChange {
    let state = match &o.edit {
        Edit::Project { is_new: true, .. } | Edit::Version { original_id: None, .. } | Edit::Init { .. } => "new",
        Edit::DeleteProject { .. } | Edit::DeleteVersion { .. } => "deleted",
        _ => "modified",
    };
    let version = match target_after(&o.edit) { Target::Version(_, v) => Some(v), _ => None };
    let (message, conflict) = match r { Ok(c) => (c.message, None), Err(c) => (o.message.clone(), Some(c)) };
    PendingChange {
        id: o.id.clone(), at: o.at.clone(), message, kind: kind_of(&o.edit).into(), project: project_of(&o.edit).map(String::from), version,
        state: state.into(), assets: o.assets.clone(), assets_to_delete: o.assets_to_delete.clone(), conflict,
    }
}

// ---------- on disk ----------

/// The unsaved changes of one repository's branch.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DraftFile {
    /// "owner/name".
    pub repo: String,
    pub branch: String,
    /// Where release files go.
    #[serde(default)]
    pub files_repo: String,
    /// The commit the changes were made on.
    #[serde(default)]
    pub base_head: String,
    pub ops: Vec<DraftOp>,
}

/// A repository's branch with unsaved changes (the repository list's badges).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DraftSummary { pub repo: String, pub branch: String, pub changes: usize }

/// Branch names as file names: letters, digits, '-' and '_' stay, the rest is %XX (a leading '.' too).
fn encode_branch(b: &str) -> String {
    let mut out = String::new();
    for (i, c) in b.bytes().enumerate() {
        if c.is_ascii_alphanumeric() || c == b'-' || c == b'_' || (c == b'.' && i > 0) { out.push(c as char); } else { out.push_str(&format!("%{c:02X}")); }
    }
    out
}

/// `<dir>/<owner>__<repo>` (lowercased: GitHub's names aren't case-sensitive).
pub fn repo_dir(dir: &Path, repo: &str) -> PathBuf {
    let r = repo.to_lowercase();
    let (owner, name) = r.split_once('/').unwrap_or(("", r.as_str()));
    dir.join(format!("{}__{}", encode_branch(owner), encode_branch(name)))
}

/// Where a branch's unsaved changes are kept.
pub fn draft_path(dir: &Path, repo: &str, branch: &str) -> PathBuf {
    repo_dir(dir, repo).join(format!("{}.json", encode_branch(branch)))
}

fn icon_path(dir: &Path, repo: &str, op: &str) -> PathBuf { repo_dir(dir, repo).join("icons").join(format!("{op}.png")) }

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    crate::paths::ensure_parent(path).at(path)?;
    let tmp = path.with_extension(format!("{}.part", std::process::id()));
    std::fs::write(&tmp, bytes).at(&tmp)?;
    std::fs::rename(&tmp, path).at(path).inspect_err(|_| { let _ = std::fs::remove_file(&tmp); })
}

/// Read a branch's unsaved changes (icons included). None when there are none.
pub fn load_draft(dir: &Path, repo: &str, branch: &str) -> Option<DraftFile> {
    let mut f: DraftFile = serde_json::from_slice(&std::fs::read(draft_path(dir, repo, branch)).ok()?).ok()?;
    for op in &mut f.ops {
        if let Edit::Project { icon, .. } = &mut op.edit {
            **icon = match op.icon {
                IconState::Keep => IconChange::Keep,
                IconState::Remove => IconChange::Remove,
                // A missing icon file: the change keeps the old icon rather than failing.
                IconState::Set => match std::fs::read(icon_path(dir, repo, &op.id)) { Ok(b) => IconChange::Set(b), Err(_) => { op.icon = IconState::Keep; IconChange::Keep } },
            };
        }
    }
    Some(f)
}

/// Save a branch's unsaved changes (removing the file when there are none),
/// with each new icon in `icons/<op id>.png`; icons of ops that are gone are deleted.
pub fn save_draft(dir: &Path, f: &DraftFile) -> Result<()> {
    let path = draft_path(dir, &f.repo, &f.branch);
    let old: HashSet<String> = load_draft(dir, &f.repo, &f.branch).map(|o| o.ops.into_iter().map(|o| o.id).collect()).unwrap_or_default();
    let mut keep: HashSet<String> = HashSet::new();
    let mut file = f.clone();
    for op in &mut file.ops {
        if let Edit::Project { icon, .. } = &op.edit {
            op.icon = match &**icon { IconChange::Keep => IconState::Keep, IconChange::Remove => IconState::Remove, IconChange::Set(_) => IconState::Set };
            if let IconChange::Set(b) = &**icon { write_atomic(&icon_path(dir, &f.repo, &op.id), b)?; keep.insert(op.id.clone()); }
        }
    }
    for gone in old.difference(&keep) { let _ = std::fs::remove_file(icon_path(dir, &f.repo, gone)); }
    if file.ops.is_empty() {
        match std::fs::remove_file(&path) { Ok(()) => {}, Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}, Err(e) => return Err(e).at(&path) }
        return Ok(());
    }
    write_atomic(&path, &serde_json::to_vec_pretty(&file).expect("JSON"))
}

/// Every branch with unsaved changes.
pub fn list_drafts(dir: &Path) -> Vec<DraftSummary> {
    let mut out = vec![];
    for repo in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        for f in std::fs::read_dir(repo.path()).into_iter().flatten().flatten() {
            if f.path().extension().is_none_or(|e| e != "json") { continue; }
            let Ok(d) = std::fs::read(f.path()).map_err(|_| ()).and_then(|b| serde_json::from_slice::<DraftFile>(&b).map_err(|_| ())) else { continue };
            if !d.ops.is_empty() { out.push(DraftSummary { repo: d.repo, branch: d.branch, changes: d.ops.len() }); }
        }
    }
    out.sort_by(|a, b| (a.repo.to_lowercase(), &a.branch).cmp(&(b.repo.to_lowercase(), &b.branch)));
    out
}

/// The draft file for a session (its ops, as they are now).
pub fn draft_file(s: &Session, files_repo: &str) -> DraftFile {
    DraftFile { repo: s.repo.clone(), branch: s.branch.clone(), files_repo: files_repo.into(), base_head: s.head.clone(), ops: s.ops.clone() }
}
