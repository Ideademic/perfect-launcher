// Perfect Source Tool's state: the token's account, the open source, toasts, and saving.
import { api, SOURCE_CHANGED, type DraftProject, type Settings, type SourceProblem, type ToolAccount, type ToolEdit, type ToolSaved, type ToolSource } from "../lib/api";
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
  saving: false,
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
  document.title = "Perfect Source Tool";
  try { tool.account = await api.toolAccount(); } catch (e) { tool.accountError = String(e); }
  tool.ready = true;
}

export const project = (id: string | null): DraftProject | null => tool.source?.draft.projects.find((p) => p.project.id === id) ?? null;

/** Show a freshly loaded source. */
export function opened(s: ToolSource) {
  tool.source = s; tool.changed = false; tool.checked = null; tool.blocked = {};
  if (tool.selected !== "new" && !project(tool.selected)) tool.selected = s.draft.projects[0]?.project.id ?? null;
}

/** Commit one edit. Returns the result when it was saved; problems that stop it are kept in `blocked`. */
export async function save(edit: ToolEdit, iconPng: string | null = null, removeIcon = false): Promise<ToolSaved | null> {
  if (!tool.source || tool.saving) return null;
  tool.saving = true;
  const key = edit.kind === "version" || edit.kind === "delete_version" ? edit.project_id : edit.kind === "project" ? (edit.is_new ? "new" : edit.project.id) : edit.kind === "delete_project" ? edit.id : "";
  try {
    const r = await api.toolSave(edit, tool.source.head, iconPng, removeIcon);
    tool.source = r.source;
    if (!r.saved) { tool.blocked = { ...tool.blocked, [key]: r.problems }; toast(t("sourceTool.notSaved"), true); return null; }
    const { [key]: _, ...rest } = tool.blocked;
    tool.blocked = rest;
    if (tool.checked) tool.checked = await api.toolCheck().catch(() => tool.checked);
    toast(t("sourceTool.committed", { message: r.message }));
    return r;
  } catch (e) {
    if (String(e) === SOURCE_CHANGED) { tool.changed = true; toast(t("sourceTool.changedOnGithub"), true); }
    else toast(String(e), true);
    return null;
  } finally { tool.saving = false; }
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
