// Browser mock of Perfect Source Tool's commands: a fake GitHub (account "sam", a few repositories,
// releases, history) with the same edit rules as content/custom/publish.rs, so the tool can be
// clicked through with `pnpm --dir ui dev` at /source-tool.html. Files picked or dropped in the
// browser are real File objects, read here (hashes, fabric.mod.json, mods.toml, pack.mcmeta…).
// Edits are staged as unsaved changes (kept in localStorage per repository and branch, replayed on the repository
// like content/custom/drafts.rs) and committed together. From the console: __mockSourceChanged() pretends someone
// else edited the first project's summary on GitHub (save after it to see the rebase and a conflict).
import type { DraftProject, FileInfo, FileRef, GhCommit, GhRelease, GhRepo, Hit, PendingChange, ProjectPage, SourceMetaDoc, SourceProblem, ToolConflict, ToolEdit, ToolSource, VersionDoc } from "./api";
import { readZip } from "./mockZip";

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
const now = () => new Date().toISOString().replace(/\.\d+Z$/, "Z");
/** The seed's dates are fixed, so unsaved changes kept in localStorage still match it after a reload. */
const SEEDED = Date.parse("2026-12-01T12:00:00Z");
const seedDate = (daysAgo = 0) => new Date(SEEDED - daysAgo * 86400e3).toISOString().replace(/\.\d+Z$/, "Z");
const sha = () => Array.from(crypto.getRandomValues(new Uint8Array(20)), (b) => b.toString(16).padStart(2, "0")).join("");

// ---------- files picked in the browser ----------
const files = new Map<string, File>();
/** Keep browser File objects under fake paths, like the paths Tauri's dialog gives. */
export function registerMockFiles(list: File[]): string[] {
  return list.map((f) => { const p = `/mock/${files.size + 1}/${f.name}`; files.set(p, f); return p; });
}
/** A file input standing in for the native dialog. */
export function pickMockFiles(accept: string): Promise<string[]> {
  return new Promise((resolve) => {
    const input = document.createElement("input");
    input.type = "file"; input.multiple = true; input.accept = accept;
    input.style.display = "none";
    input.onchange = () => { resolve(registerMockFiles([...(input.files ?? [])])); input.remove(); };
    input.oncancel = () => { resolve([]); input.remove(); };
    document.body.append(input);
    input.click();
  });
}

// ---------- the fake GitHub ----------
interface Draft { meta: SourceMetaDoc; projects: DraftProject[]; initialized: boolean }
interface Repo { full: string; private: boolean; branch: string; description: string; head: string; commits: GhCommit[]; draft: Draft; releases: GhRelease[]; admin: boolean }

let token: string | null = null;
const account = { login: "sam", name: "Sam", avatar_url: null, html_url: "https://github.com/sam", scopes: null as string[] | null };
const repos = new Map<string, Repo>();
let assetId = 100;

function commit(r: Repo, message: string) {
  r.head = sha();
  r.commits.unshift({ sha: r.head, message, author: "Sam", date: now(), html_url: `https://github.com/${r.full}/commit/${r.head}` });
}
function repo(full: string, priv: boolean, description = "", admin = true): Repo {
  const r: Repo = { full, private: priv, branch: "main", description, head: "", commits: [], releases: [], admin,
    draft: { meta: { format: 1, name: full.split("/")[1], description }, projects: [], initialized: false } };
  commit(r, "Initial commit");
  repos.set(full.toLowerCase(), r);
  return r;
}
const fileDoc = (url: string, filename: string, size: number) => ({ url, filename, primary: true, size, hashes: { sha1: "a".repeat(40), sha512: "b".repeat(128) } });
function version(p: string, title: string, n: string, mc: string[], loaders: string[], url: string, filename: string, daysAgo: number, deps: VersionDoc["dependencies"] = []): VersionDoc {
  return { id: `${p}-${n}`, project_id: p, name: `${title} ${n}`, version_number: n, changelog: "", game_versions: mc, loaders, version_type: "release",
    date_published: seedDate(daysAgo), dependencies: deps, files: [fileDoc(url, filename, 48213)] };
}
function project(id: string, title: string, type: string, description: string, icon: string | null = null): DraftProject["project"] {
  return { id, slug: id, title, description, body: "", project_type: type, categories: [], loaders: [], game_versions: [], icon_url: icon, downloads: 0, author: "sam",
    source_url: null, wiki_url: null, issues_url: null, published: seedDate(30), updated: seedDate(9) };
}
function seed() {
  const files = repo("sam/mod-files", true, "Jars for Friends' Mods");
  const rel: GhRelease = { id: 1, tag_name: "12-01-2026-update", name: "12-01-2026-update", draft: false, prerelease: false, html_url: "https://github.com/sam/mod-files/releases/tag/12-01-2026-update",
    upload_url: "", created_at: new Date(Date.now() - 9 * 86400e3).toISOString(), assets: [{ id: assetId++, name: "glow-1.1.0.jar", size: 48213, browser_download_url: "https://github.com/sam/mod-files/releases/download/12-01-2026-update/glow-1.1.0.jar" }] };
  files.releases.push(rel);
  const r = repo("sam/friends-mods", true, "Mods we made for our server");
  r.draft = {
    initialized: true, meta: { format: 1, name: "Friends' Mods", description: "Mods we made for our server", color: "lavender", homepage: null },
    projects: [
      { project: { ...project("glow", "Glow", "mod", "Ores that glow in the dark."), categories: ["decoration"], body: "# Glow\n\nOres **glow** in caves. Works with *Sodium*.\n\n- Configurable brightness\n- No lag" },
        versions: [version("glow", "Glow", "1.1.0", ["1.21.4"], ["fabric"], rel.assets[0].browser_download_url, "glow-1.1.0.jar", 9, [{ project_id: "P7dR8mSH", version_id: null, file_name: null, dependency_type: "required", source: "modrinth" }])],
        date_modified: seedDate(9), icon: null, broken: null },
      { project: project("cozy", "Cozy Textures", "resourcepack", "Warmer colors for everything."), versions: [], date_modified: seedDate(9), icon: null, broken: null },
    ],
  };
  for (const p of r.draft.projects) refresh(p);
  commit(r, "Set up Friends' Mods as a Perfect Launcher source");
  commit(r, "Add Glow 1.1.0");
  repo("sam/notes", false, "Notes");
  repo("friends/server-pack", false, "Our server's modpack");
  recent = [{ repo: "sam/friends-mods", files_repo: "sam/mod-files", branch: "main" }];
}
let recent: { repo: string; files_repo: string; branch: string }[] = [];
let open: { repo: Repo; files: Repo; ops: Op[] } | null = null;

const ghRepo = (r: Repo): GhRepo => ({ full_name: r.full, name: r.full.split("/")[1], private: r.private, description: r.description, default_branch: r.branch,
  html_url: `https://github.com/${r.full}`, permissions: { admin: r.admin, push: true, pull: true }, pushed_at: r.commits[0]?.date ?? null });
const find = (full: string) => { const r = repos.get(full.trim().toLowerCase()); if (!r) throw `The repository ${full.trim()} wasn't found on GitHub, or the token can't see it.`; return r; };
const parseRepo = (s: string) => {
  const m = /^(?:https?:\/\/(?:www\.)?github\.com\/)?([\w.-]+)\/([\w.-]+?)(?:\.git)?(?:\/.*)?$/.exec(s.trim());
  if (!m) throw `“${s.trim()}” isn't a GitHub repository. Write it as owner/name, or paste its github.com address.`;
  return `${m[1]}/${m[2]}`;
};
function view(): ToolSource {
  const o = open!;
  const { draft, changes } = replay(o.repo.draft, o.ops);
  return structuredClone({ repo: o.repo.full, branch: o.repo.branch, head: o.repo.head, private: o.repo.private, page: `https://github.com/${o.repo.full}`,
    files_repo: o.files.full, draft, problems: [], changes, conflicts: changes.filter((c) => c.conflict).length });
}
const needToken = () => { if (!token) throw "Paste a GitHub token first."; };

// ---------- the edit rules (as publish.rs) ----------
export const slugify = (s: string, dots = false) => s.toLowerCase().replace(dots ? /[^a-z0-9._]+/g : /[^a-z0-9]+/g, "-").replace(/-+/g, "-").replace(/^[-.]+|[-.]+$/g, "").slice(0, 64);
const uniqueId = (base: string, taken: (c: string) => boolean) => { base ||= "project"; if (!taken(base)) return base; for (let n = 2; ; n++) if (!taken(`${base}-${n}`)) return `${base}-${n}`; };
const num = (s: string) => /^\d+(\.\d+)*$/.test(s);
const cmpMc = (a: string, b: string) => { const x = a.split(".").map(Number), y = b.split(".").map(Number); for (let i = 0; i < Math.max(x.length, y.length); i++) { const d = (x[i] ?? 0) - (y[i] ?? 0); if (d) return d; } return 0; };
const sortMc = (v: string[]) => [...new Set(v)].sort((a, b) => (num(a) && num(b) ? cmpMc(a, b) : num(a) ? -1 : num(b) ? 1 : 0));
function refresh(p: DraftProject) {
  if (!p.versions.length) return;
  p.project.game_versions = sortMc(p.versions.flatMap((v) => v.game_versions));
  p.project.loaders = [...new Set(p.versions.flatMap((v) => v.loaders))];
}
const P = (level: "error" | "warning", file: string, message: string): SourceProblem => ({ level, file, message });
function check(d: Draft): SourceProblem[] {
  const out: SourceProblem[] = [];
  if (!d.meta.name.trim()) out.push(P("error", "source.json", "\"name\" is empty."));
  const ids = new Set(d.projects.map((p) => p.project.id));
  const slugs = new Set<string>();
  for (const { project: p, versions } of d.projects) {
    if (slugs.has(p.slug.toLowerCase())) out.push(P("error", "index.json", `slug "${p.slug}" is used twice.`));
    slugs.add(p.slug.toLowerCase());
    const vf = `projects/${p.id}/versions.json`;
    if (!versions.length) out.push(P("warning", vf, "No versions: nothing can be installed."));
    for (const v of versions) {
      const at = (m: string) => `version ${v.id}: ${m}`;
      if (!v.files.length) out.push(P("error", vf, at("no files.")));
      if (!v.game_versions.length && p.project_type !== "modpack") out.push(P("warning", vf, at("no game_versions: it shows for every Minecraft version.")));
      if (p.project_type === "mod" && !v.loaders.length) out.push(P("warning", vf, at("no loaders: it shows for every mod loader.")));
      for (const f of v.files) {
        if (!/^https:\/\//.test(f.url)) out.push(P("error", vf, at(`file url "${f.url}" must be an absolute https:// address.`)));
        if (!f.hashes.sha1 && !f.hashes.sha512) out.push(P("warning", vf, at(`${f.filename}: no hashes, so the download can't be verified and the file can't be recognised later.`)));
      }
      for (const dep of v.dependencies) if (!dep.source && dep.project_id && !ids.has(dep.project_id)) {
        out.push(P(dep.dependency_type === "required" ? "error" : "warning", vf, at(`depends on "${dep.project_id}", which isn't in this source (for Modrinth or CurseForge add "source": "modrinth" or "curseforge").`)));
      }
    }
  }
  return out;
}
function apply(d: Draft, e: ToolEdit, at: string, author: string): { message: string; project: string | null; version?: string } {
  if (!d.initialized && e.kind !== "init") throw "Set this repository up as a source first.";
  const title = (p: DraftProject) => p.project.title || p.project.id;
  const proj = (id: string) => { const p = d.projects.find((x) => x.project.id === id); if (!p) throw "That project isn't in this source any more. Reload it."; return p; };
  switch (e.kind) {
    case "init": case "source": {
      if (!e.meta.name.trim()) throw "Give the source a name.";
      d.meta = { ...e.meta, format: 1, name: e.meta.name.trim() }; d.initialized = true;
      return { message: e.kind === "init" ? `Set up ${d.meta.name} as a Perfect Launcher source` : "Edit source details", project: null };
    }
    case "project": {
      const p = structuredClone(e.project);
      p.title = p.title.trim();
      if (!p.title) throw "Give the project a title.";
      if (e.is_new) {
        p.id = uniqueId(p.id.trim() || slugify(p.slug.trim() || p.title), (c) => d.projects.some((x) => x.project.id === c));
        p.published = at; p.author ||= author;
      } else proj(p.id);
      p.slug = slugify(p.slug.trim() || p.id) || p.id;
      const other = d.projects.find((x) => x.project.id !== p.id && x.project.slug.toLowerCase() === p.slug.toLowerCase());
      if (other) throw `${title(other)} already uses the slug “${p.slug}”. Pick another one.`;
      p.updated = at;
      const old = d.projects.find((x) => x.project.id === p.id);
      const dp: DraftProject = old ? { ...old, project: { ...p, downloads: old.project.downloads, published: old.project.published }, date_modified: at } : { project: p, versions: [], date_modified: at, icon: null, broken: null };
      refresh(dp);
      if (old) d.projects[d.projects.indexOf(old)] = dp; else d.projects.push(dp);
      return { message: e.is_new ? `Add project ${title(dp)}` : `Edit ${title(dp)}`, project: p.id };
    }
    case "delete_project": {
      const p = proj(e.id);
      d.projects.splice(d.projects.indexOf(p), 1);
      return { message: `Delete project ${title(p)}`, project: null };
    }
    case "version": {
      const p = proj(e.project_id);
      const v = structuredClone(e.version);
      v.project_id = e.project_id; v.version_number = v.version_number.trim();
      if (!v.version_number) throw "Give the version a version number.";
      if (!v.files.length) throw "Add at least one file to the version.";
      v.name ||= `${title(p)} ${v.version_number}`; v.date_published ||= at; v.game_versions = sortMc(v.game_versions);
      if (v.files.filter((f) => f.primary).length !== 1) v.files.forEach((f, i) => (f.primary = i === 0));
      let message: string;
      if (e.original_id) {
        const i = p.versions.findIndex((x) => x.id === e.original_id);
        if (i < 0) throw "That version isn't in this project any more. Reload it.";
        v.id ||= e.original_id; p.versions[i] = v; message = `Edit ${title(p)} ${v.version_number}`;
      } else {
        v.id = uniqueId(v.id.trim() || slugify(`${e.project_id}-${v.version_number}`, true), (c) => p.versions.some((x) => x.id === c));
        p.versions.push(v); message = `Add ${title(p)} ${v.version_number}`;
      }
      p.versions.sort((a, b) => b.date_published.localeCompare(a.date_published));
      p.date_modified = at; p.project.updated = at; refresh(p);
      return { message, project: p.project.id, version: v.id };
    }
    case "delete_version": {
      const p = proj(e.project_id);
      const i = p.versions.findIndex((x) => x.id === e.version_id);
      if (i < 0) throw "That version isn't in this project any more. Reload it.";
      const [v] = p.versions.splice(i, 1);
      p.date_modified = at; refresh(p);
      return { message: `Delete ${title(p)} ${v.version_number}`, project: p.project.id, version: v.id };
    }
  }
}

seed();

// ---------- unsaved changes (as content/custom/drafts.rs) ----------
interface Op { id: string; at: string; edit: ToolEdit; iconPng: string | null; removeIcon: boolean; message: string; assets: string[]; assets_to_delete: string[]; base: string }
const STORE = "pl-mock-source-drafts:";
const storeKey = (r: Repo) => `${STORE}${r.full.toLowerCase()}|${r.branch}`;
function loadOps(r: Repo): Op[] { try { return JSON.parse(localStorage.getItem(storeKey(r)) ?? "[]"); } catch { return []; } }
function saveOps() {
  if (!open) return;
  if (open.ops.length) localStorage.setItem(storeKey(open.repo), JSON.stringify(open.ops)); else localStorage.removeItem(storeKey(open.repo));
}
const projectOf = (e: ToolEdit) => (e.kind === "project" ? e.project.id : e.kind === "delete_project" ? e.id : e.kind === "version" || e.kind === "delete_version" ? e.project_id : null);
const versionOf = (e: ToolEdit) => (e.kind === "version" ? e.version.id : e.kind === "delete_version" ? e.version_id : null);
const before = (e: ToolEdit) => (e.kind === "version" ? e.original_id ?? e.version.id : versionOf(e));
/** What the op's target looks like in `d` (derived fields left out), to notice GitHub changing it. */
function targetHash(e: ToolEdit, d: Draft): string {
  if (e.kind === "init" || e.kind === "source") return d.initialized ? JSON.stringify(d.meta) : "-";
  const p = d.projects.find((x) => x.project.id === projectOf(e));
  if (!p) return "-";
  if (e.kind === "project") return JSON.stringify({ ...p.project, game_versions: [], loaders: [], updated: "" });
  if (e.kind === "delete_project") return JSON.stringify(p);
  const v = p.versions.find((x) => x.id === before(e));
  return v ? JSON.stringify(v) : "-";
}
function applyOp(d: Draft, o: Op) {
  const r = apply(d, o.edit, o.at, "sam");
  if (o.edit.kind === "project" && r.project) {
    const p = d.projects.find((x) => x.project.id === r.project)!;
    if (o.iconPng) { p.icon = `data:image/png;base64,${o.iconPng}`; p.project.icon_url = `icons/${p.project.id}.png`; }
    else if (o.removeIcon) { p.icon = null; p.project.icon_url = null; }
  }
  return r;
}
function replay(base: Draft, ops: Op[]): { draft: Draft; changes: PendingChange[] } {
  let d = structuredClone(base);
  const blocked = new Set<string>();
  const changes = ops.map((o): PendingChange => {
    const e = o.edit;
    const newProject = e.kind === "project" && e.is_new;
    let conflict: ToolConflict | null = null;
    let message = o.message;
    const pid = projectOf(e);
    if (pid && blocked.has(pid) && !newProject) conflict = { reason: "It belongs to a new project that can't be added.", can_keep: false };
    else if (newProject && d.projects.some((x) => x.project.id === e.project.id)) conflict = { reason: `GitHub already has a project with the id “${e.project.id}”.`, can_keep: false };
    else if (e.kind === "version" && !e.original_id && d.projects.find((x) => x.project.id === e.project_id)?.versions.some((v) => v.id === e.version.id)) conflict = { reason: `GitHub already has a version with the id “${e.version.id}”.`, can_keep: false };
    else if (o.base !== targetHash(e, base)) conflict = { reason: targetHash(e, base) === "-" ? "Deleted on GitHub since you made this change." : "Changed on GitHub since you made this change.", can_keep: true };
    else {
      const t = structuredClone(d);
      try { message = applyOp(t, o).message; d = t; } catch (err) { conflict = { reason: String(err), can_keep: false }; }
    }
    if (conflict && newProject) blocked.add(e.project.id);
    const state = newProject || (e.kind === "version" && !e.original_id) || e.kind === "init" ? "new" : e.kind.startsWith("delete") ? "deleted" : "modified";
    return { id: o.id, at: o.at, message, kind: e.kind, project: pid, version: versionOf(e), state, assets: o.assets, assets_to_delete: o.assets_to_delete, conflict };
  });
  return { draft: d, changes };
}
const sameVersion = (o: Op, p: string, v: string) => o.edit.kind === "version" && o.edit.project_id === p && o.edit.version.id === v;
/** Merge `n` into the ops (a later edit replaces an earlier one; deleting drops what was staged for it). False: it cancelled out. */
function merge(ops: Op[], n: Op): boolean {
  const e = n.edit;
  const take = (i: number) => { const o = ops[i]; n.base = o.base; n.assets = [...new Set([...o.assets, ...n.assets])]; n.assets_to_delete = [...new Set([...o.assets_to_delete, ...n.assets_to_delete])]; };
  if (e.kind === "source") {
    const i = ops.findIndex((o) => o.edit.kind === "source");
    if (i >= 0) { take(i); ops[i] = n; return true; }
  } else if (e.kind === "project" && !e.is_new) {
    const i = ops.findIndex((o) => o.edit.kind === "project" && o.edit.project.id === e.project.id);
    if (i >= 0) {
      const o = ops[i];
      if (o.edit.kind === "project") e.is_new = o.edit.is_new;
      if (!n.iconPng && !n.removeIcon) { n.iconPng = o.iconPng; n.removeIcon = o.removeIcon; }
      take(i); ops[i] = n; return true;
    }
  } else if (e.kind === "delete_project") {
    const mine = ops.filter((o) => projectOf(o.edit) === e.id);
    ops.splice(0, ops.length, ...ops.filter((o) => projectOf(o.edit) !== e.id));
    if (mine.some((o) => o.edit.kind === "project" && o.edit.is_new)) return false;
    const first = mine.find((o) => o.edit.kind === "project");
    if (first) n.base = first.base;
  } else if (e.kind === "version" && e.original_id) {
    const i = ops.findIndex((o) => sameVersion(o, e.project_id, e.original_id!));
    if (i >= 0) { const o = ops[i]; if (o.edit.kind === "version") e.original_id = o.edit.original_id; take(i); ops[i] = n; return true; }
  } else if (e.kind === "delete_version") {
    const earlier = ops.filter((o) => sameVersion(o, e.project_id, e.version_id));
    ops.splice(0, ops.length, ...ops.filter((o) => !sameVersion(o, e.project_id, e.version_id)));
    if (earlier.some((o) => o.edit.kind === "version" && !o.edit.original_id)) return false;
    if (earlier[0]) n.base = earlier[0].base;
  }
  ops.push(n);
  return true;
}
const urlsOf = (d: Draft) => new Set(d.projects.flatMap((p) => p.versions.flatMap((v) => v.files.map((f) => f.url))));
function deleteAssets(urls: string[]): number {
  let n = 0;
  for (const r of [...repos.values()]) for (const rel of r.releases) {
    const keep = rel.assets.filter((a) => !urls.includes(a.browser_download_url));
    n += rel.assets.length - keep.length; rel.assets = keep;
  }
  return n;
}

// ---------- "Preview in Browse" (the launcher's Browse reading the draft) ----------
const PREVIEW = "custom:preview";
const kindOf = (t: string) => (t === "resourcepack" || t === "shader" || t === "modpack" || t === "datapack" ? t : "mod");
function previewProjects(): DraftProject[] {
  const { draft } = replay(open!.repo.draft, open!.ops);
  // Projects with errors are left out, as the launcher does.
  const bad = new Set(check(draft).filter((p) => p.level === "error").map((p) => p.file.replace(/^projects\//, "").split(/[/.]/)[0]));
  return draft.projects.filter((p) => !p.broken && !bad.has(p.project.id));
}
const previewHit = (p: DraftProject): Hit => ({
  source: PREVIEW, id: p.project.id, slug: p.project.slug, title: p.project.title, summary: p.project.description, author: p.project.author, icon: p.icon,
  downloads: p.project.downloads, url: open!.repo.full ? `https://github.com/${open!.repo.full}` : "", others: [],
  platform: p.project.platform === "horizon" ? "horizon" : "java", native: p.versions.some((v) => !!v.native),
});
const previewFile = (p: DraftProject, v: VersionDoc): FileRef => {
  const f = v.files.find((x) => x.primary) ?? v.files[0];
  return { source: PREVIEW, project_id: p.project.id, version_id: v.id, version_name: v.version_number || v.name, filename: f?.filename ?? "", url: f?.url ?? null,
    sha1: f?.hashes.sha1 ?? null, size: f?.size ?? null, required_deps: [], page: "", published: v.date_published, game_versions: v.game_versions, loaders: v.loaders };
};

// ---------- reading files ----------
const MC = ["1.21.10", "1.21.9", "1.21.8", "1.21.7", "1.21.6", "1.21.5", "1.21.4", "1.21.3", "1.21.2", "1.21.1", "1.21", "1.20.6", "1.20.5", "1.20.4", "1.20.3", "1.20.2", "1.20.1", "1.20", "1.19.4", "1.19.3", "1.19.2", "1.19.1", "1.19"];
function fabricMatch(pred: string, v: string): boolean {
  pred = pred.trim();
  if (!pred || pred === "*") return true;
  if (pred === v) return true;
  return pred.split(/\s+/).every((term) => {
    const m = /^(>=|<=|>|<|=|~|\^)?(.+)$/.exec(term);
    if (!m) return false;
    const [, op = "", raw] = m;
    const ver = raw.split(/[-+]/)[0];
    if (/[xX*]/.test(ver)) { const pre = ver.split(".").filter((x) => !/^[xX*]$/.test(x)); return pre.every((x, i) => v.split(".")[i] === x); }
    if (!num(ver)) return false;
    const c = cmpMc(v, ver), n = ver.split(".").map(Number);
    switch (op) {
      case "": case "=": return c === 0;
      case ">=": return c >= 0; case ">": return c > 0; case "<=": return c <= 0; case "<": return c < 0;
      case "~": case "^": return c >= 0 && cmpMc(v, n.length > 1 ? `${n[0]}.${n[1] + 1}` : `${n[0] + 1}`) < 0;
    }
    return false;
  });
}
function mavenMatch(range: string, v: string): boolean {
  const parts = range.replace(/\s/g, "").match(/[[(][^\])]*[\])]/g);
  if (!parts) return cmpMc(v, range) === 0;
  return parts.some((p) => {
    const inner = p.slice(1, -1);
    if (!inner.includes(",")) return cmpMc(v, inner) === 0;
    const [lo, hi] = inner.split(",");
    return (!lo || (p[0] === "[" ? cmpMc(v, lo) >= 0 : cmpMc(v, lo) > 0)) && (!hi || (p.endsWith("]") ? cmpMc(v, hi) <= 0 : cmpMc(v, hi) < 0));
  });
}
async function hex(algo: string, buf: ArrayBuffer) { return Array.from(new Uint8Array(await crypto.subtle.digest(algo, buf)), (b) => b.toString(16).padStart(2, "0")).join(""); }
const KNOWN: Record<string, [string, string]> = { "fabric-api": ["P7dR8mSH", "Fabric API"], fabric: ["P7dR8mSH", "Fabric API"], modmenu: ["mOgUt4GM", "Mod Menu"], "cloth-config": ["9s6osm5g", "Cloth Config API"], geckolib: ["8BmcQJ2H", "GeckoLib"], architectury: ["lhGA9TYQ", "Architectury API"] };
const BUILTIN = new Set(["minecraft", "java", "fabricloader", "fabric-loader", "quilt_loader", "forge", "neoforge"]);

async function inspect(path: string): Promise<FileInfo> {
  const file = files.get(path);
  const name = path.split("/").pop() ?? path;
  if (!file) throw `Couldn't read or write ${path}: No such file`;
  const buf = await file.arrayBuffer();
  const info: FileInfo = { path, filename: name, size: file.size, sha1: await hex("SHA-1", buf), sha512: await hex("SHA-512", buf), project_type: null, mod_id: null, name: null,
    version_number: null, description: null, loaders: [], game_versions: [], requirement: null, depends: [], suggested: [], pack_files: null, icon: null, notes: [] };
  info.sha256 = await hex("SHA-256", buf);
  // Horizon: an .hshader is a shader; an .hmod's horizon-mod.toml says the rest (like fileinfo.rs).
  if (/\.hshader$/i.test(name)) {
    Object.assign(info, { project_type: "shader", platform: "horizon", loaders: ["horizon"], game_versions: ["26.3"] });
    info.notes.push("A Horizon shader: check the Minecraft version it's for.");
    return info;
  }
  const zip = await readZip(buf);
  if (!zip) { info.notes.push(`${name} isn't a zip or jar file, so nothing could be read from inside it.`); return info; }
  const hmod = zip.get("horizon-mod.toml");
  if (hmod) {
    const toml = new TextDecoder().decode(await hmod());
    const get = (k: string) => new RegExp(`^\\s*${k}\\s*=\\s*"([^"]*)"`, "m").exec(toml)?.[1] ?? null;
    const native = /^\s*\[native\]/m.test(toml);
    Object.assign(info, { project_type: "mod", platform: "horizon", native, loaders: ["horizon"], mod_id: get("id"), name: get("name"), version_number: get("version"), game_versions: ["26.3"] });
    if (native) info.notes.push("A native mod: Horizon is built with it on each player's computer the first time.");
    return info;
  }
  const text = async (n: string) => { const r = zip.get(n); return r ? new TextDecoder().decode(await r()) : null; };
  const json = async (n: string) => { const t = await text(n); if (t == null) return null; try { return JSON.parse(t); } catch { try { return JSON.parse(t.replace(/[\n\r\t]/g, " ")); } catch { return null; } } };
  let match: ((v: string) => boolean) | null = null;
  const deps: string[] = [];
  const mr = await json("modrinth.index.json"), fab = await json("fabric.mod.json"), toml = (await text("META-INF/neoforge.mods.toml")) ?? (await text("META-INF/mods.toml")), mcmeta = await json("pack.mcmeta");
  if (mr) {
    info.project_type = "modpack"; info.name = mr.name ?? null; info.version_number = mr.versionId ?? null; info.pack_files = mr.files?.length ?? 0;
    const d = mr.dependencies ?? {};
    if (d.minecraft) { info.requirement = d.minecraft; match = (v) => v === d.minecraft; }
    for (const [k, l] of [["fabric-loader", "fabric"], ["quilt-loader", "quilt"], ["forge", "forge"], ["neoforge", "neoforge"]]) if (d[k]) info.loaders.push(l);
  } else if (fab) {
    info.project_type = "mod"; info.loaders = ["fabric"]; info.mod_id = fab.id ?? null; info.name = fab.name ?? null; info.version_number = fab.version ?? null; info.description = fab.description ?? null;
    for (const [k, v] of Object.entries(fab.depends ?? {})) {
      if (k === "minecraft") { const preds = ([] as string[]).concat(v as string); info.requirement = preds.join(" || "); match = (x) => preds.some((p) => fabricMatch(p, x)); }
      else deps.push(k);
    }
  } else if (toml) {
    info.project_type = "mod";
    const get = (k: string) => new RegExp(`^\\s*${k}\\s*=\\s*["']([^"']*)["']`, "m").exec(toml)?.[1] ?? null;
    info.mod_id = get("modId"); info.name = get("displayName"); info.version_number = get("version");
    if (info.version_number?.includes("${")) info.version_number = /Implementation-Version:\s*(\S+)/.exec((await text("META-INF/MANIFEST.MF")) ?? "")?.[1] ?? null;
    info.loaders = [/neoforge/.test(toml) ? "neoforge" : "forge"];
    const mc = /modId\s*=\s*["']minecraft["'][\s\S]*?versionRange\s*=\s*["']([^"']+)["']/.exec(toml)?.[1];
    if (mc) { info.requirement = mc; match = (v) => mavenMatch(mc, v); }
  } else if (mcmeta || [...zip.keys()].some((k) => k.startsWith("shaders/"))) {
    const dp = [...zip.keys()].some((k) => k.startsWith("data/")) && ![...zip.keys()].some((k) => k.startsWith("assets/"));
    info.project_type = !mcmeta ? "shader" : dp ? "datapack" : "resourcepack";
    info.loaders = info.project_type === "shader" ? ["iris", "optifine"] : dp ? ["datapack"] : ["minecraft"];
    if (typeof mcmeta?.pack?.description === "string") info.description = mcmeta.pack.description;
    const fmt = mcmeta?.pack?.pack_format;
    if (fmt) { info.requirement = `pack_format ${fmt}`; const table: Record<number, string[]> = { 34: ["1.21", "1.21.1"], 42: ["1.21.2", "1.21.3"], 46: ["1.21.4"], 55: ["1.21.5"] }; match = (v) => (table[fmt] ?? []).includes(v); }
  } else if (/\.jar$/i.test(name)) { info.project_type = "mod"; info.notes.push("No fabric.mod.json, quilt.mod.json or mods.toml inside: check the loaders and Minecraft versions."); }
  if (match) { info.game_versions = MC.filter(match).reverse(); if (!info.game_versions.length) info.notes.push(`No Minecraft version matched “${info.requirement}”: pick them by hand.`); }
  for (const d of deps) {
    if (BUILTIN.has(d) || d === info.mod_id) continue;
    const k = KNOWN[d];
    if (k) { if (!info.suggested.some((s) => s.project_id === k[0])) info.suggested.push({ source: "modrinth", project_id: k[0], title: k[1], dependency_type: "required" }); }
    else info.depends.push(d);
  }
  return info;
}

// ---------- the commands ----------
// eslint-disable-next-line @typescript-eslint/no-explicit-any
export function toolHandlers(emit: (ev: string, p: unknown) => void): Record<string, (a: any) => unknown> {
  // Someone else edits the first project's summary on GitHub: an unsaved edit of it conflicts after the rebase.
  (window as unknown as { __mockSourceChanged: () => void }).__mockSourceChanged = () => {
    if (!open) return;
    const p = open.repo.draft.projects[0];
    if (p) { p.project.description = `${p.project.description} (edited on GitHub)`; p.date_modified = now(); }
    commit(open.repo, p ? `Edit ${p.project.title}` : "Edit from another computer");
  };
  return {
    open_source_tool: () => { window.open(`${location.origin}/source-tool.html`, "source-tool", "width=1180,height=780"); },
    tool_account: () => (token ? structuredClone(account) : null),
    tool_set_token: async ({ token: t }) => {
      await wait(500);
      if (!t.trim()) throw "Paste a GitHub token.";
      if (/bad|wrong/.test(t)) throw "GitHub didn't accept the token. It may have expired or been revoked: paste a new one.";
      token = t.trim();
      account.scopes = /^ghp_/.test(t) ? ["repo"] : null;
      return structuredClone(account);
    },
    tool_forget_token: () => { token = null; open = null; },
    tool_repos: async () => { needToken(); await wait(400); return [...repos.values()].map(ghRepo); },
    tool_orgs: () => ["friends"],
    tool_recent: () => structuredClone(recent),
    tool_open: async ({ repo: full, filesRepo }) => {
      needToken(); await wait(500);
      const r = find(parseRepo(full));
      const f = filesRepo ? find(parseRepo(filesRepo)) : r;
      open = { repo: r, files: f, ops: loadOps(r) };
      recent = [{ repo: r.full, files_repo: f.full, branch: r.branch }, ...recent.filter((x) => x.repo !== r.full)].slice(0, 8);
      return view();
    },
    tool_reload: async () => { await wait(400); if (!open) throw "No source is open."; return view(); },
    tool_rebase: async () => { await wait(400); if (!open) throw "No source is open."; return view(); },
    tool_drafts: () => Object.keys(localStorage).filter((k) => k.startsWith(STORE)).map((k) => {
      const [repo, branch] = k.slice(STORE.length).split("|");
      const r = repos.get(repo);
      return { repo: r?.full ?? repo, branch, changes: (JSON.parse(localStorage.getItem(k) ?? "[]") as Op[]).length };
    }).filter((d) => d.changes > 0),
    tool_changes: () => (open ? replay(open.repo.draft, open.ops).changes : []),
    tool_stage: async ({ edit, iconPng, removeIcon, assets, deleteAssets: del }) => {
      await wait(250);
      if (!open) throw "No source is open.";
      const { draft: cur } = replay(open.repo.draft, open.ops);
      const before = new Set(check(cur).filter((p) => p.level === "error").map((p) => p.file + p.message));
      const d = structuredClone(cur);
      const e = structuredClone(edit) as ToolEdit;
      const r = applyOp(d, { id: "", at: now(), edit: e, iconPng, removeIcon, message: "", assets: [], assets_to_delete: [], base: "" });
      const fresh = check(d).filter((p) => p.level === "error" && !before.has(p.file + p.message));
      if (fresh.length) return { staged: false, problems: fresh, message: r.message, project: r.project, source: view(), deleted: 0 };
      if (e.kind === "project" && e.is_new && r.project) { e.project.id = r.project; e.project.author ||= "sam"; }
      if (e.kind === "version" && !e.original_id && r.version) e.version.id = r.version;
      const op: Op = { id: `${Date.now()}-${sha().slice(0, 8)}`, at: now(), edit: e, iconPng: iconPng ?? null, removeIcon: !!removeIcon, message: r.message,
        assets: assets ?? [], assets_to_delete: [], base: targetHash(e, open.repo.draft) };
      const kept = merge(open.ops, op);
      const after = replay(open.repo.draft, open.ops).draft;
      const published = urlsOf(open.repo.draft), drafted = urlsOf(after);
      const later = (del ?? []).filter((u: string) => published.has(u));
      const now_ = (del ?? []).filter((u: string) => !published.has(u) && !drafted.has(u));
      if (kept && later.length) { const o = open.ops[open.ops.length - 1]; o.assets_to_delete = [...new Set([...o.assets_to_delete, ...later])]; }
      saveOps();
      return { staged: true, problems: check(after).filter((p) => p.level === "warning"), message: r.message, project: r.project, source: view(), deleted: deleteAssets(now_) };
    },
    tool_discard: async ({ id, deleteAssets: del, cascade }) => {
      await wait(250);
      if (!open) throw "No source is open.";
      if (!open.ops.some((o) => o.id === id)) throw "That change isn't there any more.";
      const failing = (ops: Op[]) => new Set(replay(open!.repo.draft, ops).changes.filter((c) => c.conflict).map((c) => c.id));
      const already = failing(open.ops);
      const gone = new Set([id]);
      for (;;) {
        const rest = open.ops.filter((o) => !gone.has(o.id));
        const more = [...failing(rest)].filter((x) => !already.has(x));
        if (!more.length) break;
        more.forEach((x) => gone.add(x));
      }
      const dependents = replay(open.repo.draft, open.ops).changes.filter((c) => c.id !== id && gone.has(c.id));
      if (dependents.length && !cascade) return { done: false, dependents, source: view(), deleted: 0 };
      const removed = open.ops.filter((o) => gone.has(o.id));
      open.ops = open.ops.filter((o) => !gone.has(o.id));
      saveOps();
      const used = new Set([...urlsOf(open.repo.draft), ...urlsOf(replay(open.repo.draft, open.ops).draft)]);
      const deleted = del ? deleteAssets(removed.flatMap((o) => o.assets).filter((u) => !used.has(u))) : 0;
      return { done: true, dependents, source: view(), deleted };
    },
    tool_resolve: async ({ id, keep }) => {
      await wait(250);
      if (!open) throw "No source is open.";
      const o = open.ops.find((x) => x.id === id);
      if (!o) throw "That change isn't there any more.";
      if (keep) o.base = targetHash(o.edit, open.repo.draft);
      else open.ops = open.ops.filter((x) => x.id !== id);
      saveOps();
      return view();
    },
    tool_commit: async ({ head, message }) => {
      await wait(800);
      if (!open) throw "No source is open.";
      if (head !== open.repo.head) throw "SOURCE_CHANGED";
      if (!open.ops.length) throw "There are no changes to save.";
      const { draft, changes } = replay(open.repo.draft, open.ops);
      if (changes.some((c) => c.conflict)) throw "Some changes conflict with what's on GitHub now. Keep yours or take GitHub's for each of them first.";
      const beforeErr = new Set(check(open.repo.draft).filter((p) => p.level === "error").map((p) => p.file + p.message));
      const fresh = check(draft).filter((p) => p.level === "error" && !beforeErr.has(p.file + p.message));
      const title = message?.trim() || (changes.length > 1 ? `${changes[0].message} and ${changes.length - 1} more` : changes[0].message);
      if (fresh.length) return { saved: false, problems: fresh, message: title, source: view(), deleted: 0, delete_error: null };
      const used = urlsOf(draft);
      const toDelete = [...new Set(open.ops.flatMap((o) => o.assets_to_delete))].filter((u) => !used.has(u));
      const stamp = now();
      for (const p of draft.projects) if (changes.some((c) => c.project === p.project.id)) p.date_modified = stamp;
      open.repo.draft = draft;
      commit(open.repo, changes.length > 1 ? `${title}\n\n${changes.map((c) => `- ${c.message}`).join("\n")}` : title);
      open.ops = [];
      saveOps();
      return { saved: true, problems: check(draft).filter((p) => p.level === "warning"), message: title, source: view(), deleted: deleteAssets(toDelete), delete_error: null };
    },
    tool_preview_search: async ({ query }) => {
      await wait(200);
      if (!open) throw "No source is open.";
      const words = String(query.text ?? "").toLowerCase().split(/\s+/).filter(Boolean);
      const hits = previewProjects().filter((p) => kindOf(p.project.project_type) === query.kind && (p.project.platform === "horizon" ? "horizon" : "java") === (query.platform ?? "java"))
        .filter((p) => words.every((w) => `${p.project.title} ${p.project.slug} ${p.project.description} ${p.project.author}`.toLowerCase().includes(w)))
        .map(previewHit);
      return { hits: hits.slice(query.offset, query.offset + query.limit), total: hits.length, has_more: query.offset + query.limit < hits.length, notices: [] };
    },
    tool_preview_page: async ({ id }): Promise<ProjectPage> => {
      await wait(200);
      if (!open) throw "No source is open.";
      const p = previewProjects().find((x) => x.project.id === id);
      const name = open.repo.draft.meta.name;
      if (!p) throw `${name} doesn't have this project any more.`;
      const d = p.project;
      const links = ([["source", d.source_url], ["issues", d.issues_url], ["wiki", d.wiki_url], ["discord", d.discord_url]] as const)
        .filter(([, u]) => u && /^https:\/\//.test(u)).map(([kind, url]) => ({ kind, url: url! }));
      return {
        source: PREVIEW, id: d.id, slug: d.slug, title: d.title, summary: d.description, author: d.author, icon: p.icon, body: d.body, body_format: "markdown",
        gallery: [], links, categories: d.categories.map((c) => c[0].toUpperCase() + c.slice(1).replace(/[-_]/g, " ")), downloads: d.downloads, followers: null,
        published: d.published, updated: p.versions.map((v) => v.date_published).sort().pop() ?? d.updated,
        license: d.license && (d.license.id || d.license.name) ? d.license : null, client_side: d.client_side ?? null, server_side: d.server_side ?? null, notices: [],
      };
    },
    tool_preview_versions: async ({ query }) => {
      await wait(200);
      if (!open) throw "No source is open.";
      const p = previewProjects().find((x) => x.project.id === query.refs[0]?.id);
      const every = (p?.versions ?? []).map((v) => previewFile(p!, v)).sort((a, b) => b.published.localeCompare(a.published));
      const l = query.loader;
      const matching = every.filter((f) => (!query.minecraft || f.game_versions.includes(query.minecraft)) && (!l || !f.loaders.length || f.loaders.includes(l) || (l === "quilt" && f.loaders.includes("fabric"))));
      const { page, per_page } = query;
      return { versions: matching.slice(page * per_page, (page + 1) * per_page), page, per_page, total: matching.length, total_exact: true,
        has_more: (page + 1) * per_page < matching.length, notices: p ? [] : [`${open.repo.draft.meta.name}: This project isn't in the source.`],
        game_versions: [...new Set(every.flatMap((f) => f.game_versions))], loaders: [...new Set(every.flatMap((f) => f.loaders))], options_complete: true };
    },
    tool_preview_changelog: async ({ project: pid, version }) => {
      await wait(150);
      const v = previewProjects().find((x) => x.project.id === pid)?.versions.find((x) => x.id === version);
      return v?.changelog.trim() ? { text: v.changelog, format: "markdown" } : null;
    },
    tool_set_files_repo: async ({ filesRepo }) => { if (!open) throw "No source is open."; open.files = filesRepo ? find(parseRepo(filesRepo)) : open.repo; recent[0] = { ...recent[0], files_repo: open.files.full }; return view(); },
    tool_create_repo: async ({ owner, name, private: priv, meta }) => {
      needToken(); await wait(900);
      if (!/^[\w.-]+$/.test(name)) throw "Repository names use letters, digits, '-', '_' and '.'.";
      const full = `${owner || "sam"}/${name}`;
      if (repos.has(full.toLowerCase())) throw "That name is already taken on GitHub. Repository creation failed. (name already exists on this account)";
      const r = repo(full, priv, meta.description);
      apply(r.draft, { kind: "init", meta }, now(), "sam");
      commit(r, `Set up ${r.draft.meta.name} as a Perfect Launcher source`);
      open = { repo: r, files: r, ops: [] };
      recent.unshift({ repo: full, files_repo: full, branch: "main" });
      return view();
    },
    // One edit committed right away (setting a repository up).
    tool_save: async ({ edit, head, iconPng, removeIcon }) => {
      await wait(700);
      if (!open) throw "No source is open.";
      if (head !== open.repo.head) throw "SOURCE_CHANGED";
      const before = new Set(check(open.repo.draft).filter((p) => p.level === "error").map((p) => p.file + p.message));
      const d = structuredClone(open.repo.draft);
      const r = applyOp(d, { id: "", at: now(), edit, iconPng, removeIcon, message: "", assets: [], assets_to_delete: [], base: "" });
      const after = check(d);
      const fresh = after.filter((p) => p.level === "error" && !before.has(p.file + p.message));
      if (fresh.length) return { saved: false, problems: fresh, message: r.message, project: r.project, source: view() };
      open.repo.draft = d;
      commit(open.repo, r.message);
      return { saved: true, problems: after.filter((p) => p.level === "warning"), message: r.message, project: r.project, source: view() };
    },
    tool_check: async () => { await wait(300); if (!open) throw "No source is open."; return check(open.repo.draft); },
    tool_history: async () => { await wait(300); return structuredClone(open?.repo.commits ?? []); },
    tool_releases: async () => { await wait(300); return structuredClone([...(open?.files.releases ?? [])].reverse()); },
    tool_create_release: async ({ tag, name }) => {
      await wait(500);
      const f = open!.files;
      if (!tag.trim() || /\s/.test(tag)) throw "Release tags can't be empty or have spaces.";
      if (f.releases.some((r) => r.tag_name === tag)) throw "GitHub answered 422: Validation Failed (already_exists)";
      const rel: GhRelease = { id: assetId++, tag_name: tag, name: name ?? tag, draft: false, prerelease: false, html_url: `https://github.com/${f.full}/releases/tag/${tag}`, upload_url: "", created_at: new Date().toISOString(), assets: [] };
      f.releases.push(rel);
      return structuredClone(rel);
    },
    tool_upload: async ({ releaseId, files: list }) => {
      const f = open!.files;
      const rel = f.releases.find((r) => r.id === releaseId);
      if (!rel) throw "That release isn't there any more.";
      const out = [];
      for (const { path, name } of list as { path: string; name: string }[]) {
        const total = files.get(path)?.size ?? 50000;
        for (let done = 0; done < total; done += Math.ceil(total / 8)) { emit("source-tool-upload", { name, done, total }); await wait(120); }
        emit("source-tool-upload", { name, done: total, total });
        if (rel.assets.some((a) => a.name === name)) throw `${name}: GitHub answered 422: Validation Failed (already_exists)`;
        const a = { id: assetId++, name, size: total, browser_download_url: `https://github.com/${f.full}/releases/download/${rel.tag_name}/${name}` };
        rel.assets.push(a); out.push(structuredClone(a));
      }
      return out;
    },
    tool_delete_assets: async ({ urls }) => { await wait(300); return deleteAssets(urls); },
    tool_inspect_files: async ({ paths }) => Promise.all((paths as string[]).map(inspect)),
    tool_preview: async ({ readKey }) => {
      await wait(900);
      const r = open!.repo;
      if (r.private && !readKey) return { name: "", description: "", projects: 0, versions: 0, problems: [], error: "The source needs an API key: the repository is private.", files: [] };
      if (readKey && /bad|wrong/.test(readKey)) return { name: "", description: "", projects: 0, versions: 0, problems: [], error: "The source refused the API key. Check that it's right and can read the repository.", files: [] };
      const d = r.draft;
      return { name: d.meta.name, description: d.meta.description, projects: d.projects.length, versions: d.projects.reduce((n, p) => n + p.versions.length, 0), problems: check(d), error: null,
        files: d.projects.filter((p) => p.versions.length).slice(0, 6).map((p) => {
          const f = p.versions[0].files.find((x) => x.primary) ?? p.versions[0].files[0];
          const filesPrivate = repos.get(f.url.split("/").slice(3, 5).join("/").toLowerCase())?.private;
          const ok = /^https:/.test(f.url) && !(filesPrivate && !readKey);
          return { project: p.project.title, filename: f.filename, ok, error: ok ? null : "Refused: it needs the API key." };
        }) };
    },
  };
}
