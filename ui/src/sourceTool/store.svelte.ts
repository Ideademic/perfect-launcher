// Perfect Source Tool's state: the token's account, the open source, toasts, and its unsaved changes: edits are
// staged (kept on this computer, replayed on GitHub's source) and saved together as one commit.
import { api, listen, SOURCE_CHANGED, type DraftProject, type Settings, type SourceProblem, type ToolAccount, type ToolDiscarded, type ToolEdit, type ToolSaved, type ToolSource, type ToolStaged } from "../lib/api";
import { setLanguage, t } from "../lib/i18n/index.svelte";

export const tool = $state({
  settings: null as Settings | null,
  ready: false,
  account: null as ToolAccount | null,
  /** The saved token was refused (expired, revoked). */
  accountError: null as string | null,
  source: null as ToolSource | null,
  /** The project shown on the right: an id, "new", or null. */
  selected: null as string | null,
  /** GitHub has commits this view doesn't (another computer, the website). */
  changed: false,
  /** Staging an edit, or committing. */
  saving: false,
  committing: false,
  /** The unsaved changes panel is open. */
  changesOpen: false,
  /** Problems that stopped the last commit (the changes together would break the source). */
  commitBlocked: null as SourceProblem[] | null,
  /** Bumped after every change to the draft, so "Preview in Browse" reloads. */
  revision: 0,
  /** Problems from "Check source", shown above the projects. */
  checked: null as SourceProblem[] | null,
  /** Problems that stopped the last save, by project id ("" for the source). */
  blocked: {} as Record<string, SourceProblem[]>,
  toast: null as { text: string; error: boolean } | null,
  /** Paths dropped on the window, waiting for the version dialog. */
  dropped: null as string[] | null,
});

let toastTimer: ReturnType<typeof setTimeout> | undefined;
export function toast(text: string, error = false) {
  tool.toast = { text, error };
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => (tool.toast = null), error ? 9000 : 4500);
}

export async function init() {
  try { tool.settings = await api.getSettings(); } catch { /* defaults */ }
  await setLanguage(tool.settings?.language ?? null);
  // Changes made in the launcher's Settings while this window is open (shell: set_settings).
  listen<Settings>("settings-changed", (s) => {
    const language = s.language !== tool.settings?.language;
    tool.settings = s;
    if (language) setLanguage(s.language ?? null);
  });
  document.title = "Perfect Source Tool";
  try { tool.account = await api.toolAccount(); } catch (e) { tool.accountError = String(e); }
  tool.ready = true;
}

export const project = (id: string | null): DraftProject | null => tool.source?.draft.projects.find((p) => p.project.id === id) ?? null;

/** Show a freshly loaded source. */
export function opened(s: ToolSource) {
  tool.source = s; tool.changed = false; tool.checked = null; tool.blocked = {}; tool.commitBlocked = null; tool.revision++;
  if (tool.selected !== "new" && !project(tool.selected)) tool.selected = s.draft.projects[0]?.project.id ?? null;
  if (s.conflicts) tool.changesOpen = true;
}

/** The source changed (a change staged, discarded or saved): show it and refresh what depends on it. */
async function update(s: ToolSource) {
  tool.source = s;
  tool.revision++;
  if (tool.checked) tool.checked = await api.toolCheck().catch(() => tool.checked);
}

const keyOf = (edit: ToolEdit) => edit.kind === "version" || edit.kind === "delete_version" ? edit.project_id : edit.kind === "project" ? (edit.is_new ? "new" : edit.project.id) : edit.kind === "delete_project" ? edit.id : "";

/** Set a repository up as a source: committed right away (source.json, index.json and a README). */
export async function setUp(edit: ToolEdit & { kind: "init" }): Promise<ToolSaved | null> {
  if (!tool.source || tool.saving) return null;
  tool.saving = true;
  try {
    const r = await api.toolSave(edit, tool.source.head);
    await update(r.source);
    if (!r.saved) { tool.blocked = { ...tool.blocked, "": r.problems }; toast(t("sourceTool.notSaved"), true); return null; }
    toast(t("sourceTool.committed", { message: r.message }));
    return r;
  } catch (e) {
    if (String(e) === SOURCE_CHANGED) { tool.changed = true; toast(t("sourceTool.changedOnGithub"), true); }
    else toast(String(e), true);
    return null;
  } finally { tool.saving = false; }
}

/** Add one edit to the unsaved changes (nothing goes to GitHub yet). Problems that stop it are kept in `blocked`.
 *  `assets`: release files uploaded for it; `deleteAssets`: release files it stops using (deleted once saved). */
export async function stage(edit: ToolEdit, iconPng: string | null = null, removeIcon = false, assets: string[] = [], deleteAssets: string[] = []): Promise<ToolStaged | null> {
  if (!tool.source || tool.saving) return null;
  tool.saving = true;
  const key = keyOf(edit);
  try {
    const r = await api.toolStage(edit, iconPng, removeIcon, assets, deleteAssets);
    await update(r.source);
    if (!r.staged) { tool.blocked = { ...tool.blocked, [key]: r.problems }; toast(t("sourceTool.notSaved"), true); return null; }
    const { [key]: _, ...rest } = tool.blocked;
    tool.blocked = rest;
    tool.commitBlocked = null;
    toast(t("sourceTool.changes.staged", { message: r.message }));
    return r;
  } catch (e) { toast(String(e), true); return null; }
  finally { tool.saving = false; }
}

/** Save every unsaved change to GitHub as one commit. When GitHub moved on, the changes are replayed on it first
 *  (and conflicts shown) instead. */
export async function commit(message: string | null = null): Promise<boolean> {
  if (!tool.source || tool.committing) return false;
  tool.committing = true;
  try {
    const r = await api.toolCommit(tool.source.head, message?.trim() || null);
    await update(r.source);
    if (!r.saved) { tool.commitBlocked = r.problems; toast(t("sourceTool.notSaved"), true); return false; }
    tool.commitBlocked = null;
    tool.changed = false;
    toast(t("sourceTool.committed", { message: r.message }));
    if (r.deleted) toast(t("sourceTool.project.assetsDeleted", { count: r.deleted }));
    if (r.delete_error) toast(t("sourceTool.changes.deleteFailed", { error: r.delete_error }), true);
    return true;
  } catch (e) {
    if (String(e) === SOURCE_CHANGED) {
      await rebase();
      toast(tool.source?.conflicts ? t("sourceTool.changes.rebasedConflicts", { count: tool.source.conflicts }) : t("sourceTool.changes.rebased"), !!tool.source?.conflicts);
    } else toast(String(e), true);
    return false;
  } finally { tool.committing = false; }
}

/** Read GitHub again and replay the unsaved changes on it. */
export async function rebase() {
  try { opened(await api.toolRebase()); } catch (e) { toast(String(e), true); }
}

/** Discard an unsaved change. Returns the dependents when it has some and `cascade` is false (nothing discarded). */
export async function discard(id: string, deleteAssets: boolean, cascade = false): Promise<ToolDiscarded | null> {
  if (!tool.source || tool.saving) return null;
  tool.saving = true;
  try {
    const r = await api.toolDiscard(id, deleteAssets, cascade);
    await update(r.source);
    if (r.done) {
      tool.blocked = {}; tool.commitBlocked = null;
      if (tool.selected && tool.selected !== "new" && !project(tool.selected)) tool.selected = tool.source!.draft.projects[0]?.project.id ?? null;
      toast(r.deleted ? t("sourceTool.changes.discardedFiles", { count: r.deleted }) : t("sourceTool.changes.discarded"));
    }
    return r;
  } catch (e) { toast(String(e), true); return null; }
  finally { tool.saving = false; }
}

/** A conflict: keep mine on top of GitHub's, or take GitHub's (discarding mine). */
export async function resolve(id: string, keep: boolean) {
  if (!tool.source || tool.saving) return;
  tool.saving = true;
  try {
    await update(await api.toolResolve(id, keep));
    if (tool.selected && tool.selected !== "new" && !project(tool.selected)) tool.selected = tool.source!.draft.projects[0]?.project.id ?? null;
  } catch (e) { toast(String(e), true); }
  finally { tool.saving = false; }
}

/** How a project differs from GitHub's: "new", "deleted", "modified", or null. */
export function projectState(id: string): "new" | "modified" | "deleted" | null {
  const cs = (tool.source?.changes ?? []).filter((c) => c.project === id && !c.conflict);
  if (cs.some((c) => c.kind === "project" && c.state === "new")) return "new";
  if (cs.some((c) => c.kind === "delete_project")) return "deleted";
  return cs.length ? "modified" : null;
}

export async function reload() {
  try { opened(await api.toolReload()); toast(t("sourceTool.reloaded")); } catch (e) { toast(String(e), true); }
}

/** Today's release tag: MM-DD-YYYY-update. */
export function defaultTag(d = new Date()): string {
  const p = (n: number) => String(n).padStart(2, "0");
  return `${p(d.getMonth() + 1)}-${p(d.getDate())}-${d.getFullYear()}-update`;
}
/** `name`, or name-2, name-3… not in `taken`. */
export function uniqueName(name: string, taken: string[], ext = true): string {
  const has = (c: string) => taken.some((x) => x.toLowerCase() === c.toLowerCase());
  if (!has(name)) return name;
  const i = ext ? name.lastIndexOf(".") : -1;
  const [stem, dot] = i > 0 ? [name.slice(0, i), name.slice(i)] : [name, ""];
  for (let n = 2; ; n++) if (!has(`${stem}-${n}${dot}`)) return `${stem}-${n}${dot}`;
}
/** A release file name GitHub keeps as is (other characters become '.'), like publish::asset_name. */
export const assetName = (f: string) => f.trim().replace(/[^A-Za-z0-9._+-]/g, ".").replace(/^\.+|\.+$/g, "") || "file";
/** `owner/name`, tag and file of a GitHub release download link. */
export function releaseLink(url: string): { repo: string; tag: string; name: string } | null {
  const m = /^https:\/\/github\.com\/([^/]+\/[^/]+)\/releases\/download\/(.+)\/([^/]+)$/.exec(url);
  return m ? { repo: m[1], tag: decodeURIComponent(m[2]), name: decodeURIComponent(m[3]) } : null;
}
