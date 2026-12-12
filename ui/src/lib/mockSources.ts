// Mock of Settings → Sources, exports by source, and imports that need a source (see mock.ts).
// A private GitHub source "Friends' Mods" is added (with a key); the pack the mock imports also
// uses "Cousin's Server Mods", which isn't, so the add-source / API key flow can be clicked through.
import type { ExportChoice, PackSource, Pending, SourceInfo } from "./api";

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
const hoursAgo = (h: number) => new Date(Date.now() - h * 3600e3).toISOString();

const sources: SourceInfo[] = [
  { id: "modrinth", name: "Modrinth", color: "mint", enabled: true, key: "modrinth", builtin: true, has_key: false, host_label: null, page: null, status: null },
  { id: "curseforge", name: "CurseForge", color: "apricot", enabled: true, key: "curseforge", builtin: true, has_key: true, host_label: null, page: null, status: null },
  { id: "horizon", name: "Horizon Mods", color: "lavender", enabled: true, key: "horizon", builtin: true, has_key: false, host_label: null, page: null, status: null, platforms: ["horizon"] },
  {
    id: "friends-mods", name: "Friends' Mods", color: "lavender", enabled: true, url: "https://github.com/friends/mc-mods", git_ref: null, host: "github",
    key: "custom:friends-mods", builtin: false, has_key: true, host_label: "GitHub", page: "https://github.com/friends/mc-mods",
    status: { description: "Mods we made for our server", refreshed: hoursAgo(2), checked: hoursAgo(2), error: null, projects: 4,
      problems: [{ level: "warning", file: "projects/glow/versions.json", message: "version glow-0.9: no hashes, so the download can't be verified and the file can't be recognised later." }] },
  },
];
/** Keys "typed" this session, by source id (the mock accepts any non-empty key). */
const keys = new Set(["curseforge", "friends-mods"]);
/** Whether the mock has an API key for a source id (Browse's CurseForge pages need one). */
export const mockHasKey = (id: string) => keys.has(id);

const cousin: PackSource = { id: "cousin", name: "Cousin's Server Mods", url: "https://gitlab.com/cousin/server-mods", git_ref: null, host: "gitlab", files: ["mods/secret-sauce-2.0.jar"] };
const norm = (u: string) => u.trim().replace(/\/+$/, "").replace(/\.git$/, "").toLowerCase();
const added = (s: PackSource) => sources.find((x) => x.url && norm(x.url) === norm(s.url) && (x.git_ref ?? "") === (s.git_ref ?? ""));

/** Downloads an import couldn't do, by instance. */
export const mockPending: Record<string, Pending[]> = {
  survival: [
    { path: "mods/secret-sauce-2.0.jar", urls: ["https://gitlab.com/cousin/server-mods/-/releases/2.0/downloads/secret-sauce-2.0.jar"], sha1: null, sha512: null, size: 120000,
      source: cousin, error: "The file from Cousin's Server Mods wasn't found. If the source is private, it needs an API key." },
    { path: "resourcepacks/old-textures.zip", urls: ["https://example.com/gone.zip"], sha1: null, sha512: null, size: 5e6, source: null, error: "The file isn't at its download link any more." },
  ],
};

const exportPrefs: Record<string, { version: string; files: string[]; sections: Record<string, ExportChoice>; items: Record<string, ExportChoice> }> = {};

// eslint-disable-next-line @typescript-eslint/no-explicit-any
export function sourceHandlers(ctx: { instances: any[]; content: Record<string, any[]> }): Record<string, (a: any) => unknown> {
  const list = () => structuredClone(sources).map((s) => ({ ...s, has_key: keys.has(s.id) }));
  const find = (id: string) => { const s = sources.find((x) => x.id === id); if (!s) throw "That source isn't in the list any more."; return s; };

  async function importPack(name: string) {
    await wait(1200);
    const inst = { ...structuredClone(ctx.instances[0]), id: `imported-${Date.now()}`, name, last_played: null, created: new Date().toISOString(), source: null };
    ctx.instances.push(inst);
    ctx.content[inst.id] = structuredClone(ctx.content.survival ?? []).filter((c) => c.source !== "custom:friends-mods");
    const pending = structuredClone(mockPending.survival);
    mockPending[inst.id] = pending;
    return { instance: inst, manual: [], pending, missing_sources: added(cousin) ? [] : [cousin], notes: [] };
  }

  return {
    list_sources: () => list(),
    add_source: async ({ url, gitRef, host, name, color, apiKey }) => {
      await wait(900);
      if (!/^https:\/\//.test(url)) throw `“${url}” isn't a repository address Perfect Launcher can read: it has to use https://`;
      if (sources.some((s) => s.url && norm(s.url) === norm(url))) throw `${sources.find((s) => s.url && norm(s.url) === norm(url))!.name} is already in your sources.`;
      // Mock: GitLab repositories are private here and need a key.
      if (/gitlab/.test(url) && !apiKey) throw "Cousin's Server Mods needs an API key: the repository is private.";
      if (/missing|nope/.test(url)) throw "source.json wasn't found in the source. Check the address and the branch; if the repository is private, add an API key.";
      const n = name || (/cousin/.test(url) ? "Cousin's Server Mods" : url.split("/").filter(Boolean).pop() ?? "Source");
      const id = n.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "") || "source";
      const used = new Set(sources.map((s) => s.color));
      const s: SourceInfo = {
        id, name: n, color: color ?? ["teal", "peach", "sky", "rose", "lime"].find((c) => !used.has(c)) ?? "slate", enabled: true, url, git_ref: gitRef, host: host ?? (/gitlab/.test(url) ? "gitlab" : "github"),
        key: `custom:${id}`, builtin: false, has_key: !!apiKey, host_label: /gitlab/.test(url) ? "GitLab" : "GitHub", page: url,
        status: { description: "", refreshed: new Date().toISOString(), checked: new Date().toISOString(), error: null, projects: 2, problems: [] },
      };
      sources.push(s);
      if (apiKey) keys.add(id);
      return structuredClone(s);
    },
    update_source: ({ id, name, color, enabled }) => {
      const s = find(id);
      if (name && !s.builtin) s.name = name;
      if (color) s.color = color;
      if (enabled !== null && enabled !== undefined) s.enabled = enabled;
      return list();
    },
    reorder_sources: ({ ids }) => {
      sources.sort((a, b) => ids.indexOf(a.id) - ids.indexOf(b.id));
      return list();
    },
    set_source_key: ({ id, apiKey }) => { find(id); if (apiKey) keys.add(id); else keys.delete(id); return list(); },
    refresh_source: async ({ id }) => {
      await wait(800);
      const s = find(id);
      if (s.status) { s.status.refreshed = s.status.checked = new Date().toISOString(); s.status.error = null; }
      return structuredClone({ ...s, has_key: keys.has(id) });
    },
    remove_source: ({ id }) => {
      const s = find(id);
      if (s.builtin) throw `${s.name} is built in: it can be turned off, not removed.`;
      sources.splice(sources.indexOf(s), 1);
      keys.delete(id);
      // What came from it stays as local files (the mock just forgets the entries).
      for (const k of Object.keys(ctx.content)) ctx.content[k] = ctx.content[k].filter((c) => c.source !== s.key);
      return list();
    },
    has_pack_source: ({ source }) => added(source)?.key ?? null,
    retry_pending: async ({ id, paths }) => {
      await wait(900);
      const left: Pending[] = [];
      for (const p of mockPending[id] ?? []) {
        const s = p.source ? added(p.source) : null;
        const ok = (!paths || paths.includes(p.path)) && !!s && keys.has(s.id);
        if (!ok) { left.push(p); continue; }
        (ctx.content[id] ??= []).push({ source: s!.key, project_id: "secret-sauce", version_id: "2.0", version_name: "2.0", title: "Secret Sauce", kind: "mod",
          path: p.path, dependency: false, locked: false, requires: [] });
      }
      mockPending[id] = left;
      return structuredClone(left);
    },
    remove_pending: ({ id, path }) => { mockPending[id] = (mockPending[id] ?? []).filter((p) => p.path !== path); return structuredClone(mockPending[id]); },

    install_modpack: async ({ source }) => { await wait(2000); return { instance: ctx.instances[0], manual: [], pending: [], missing_sources: [], notes: [], source }; },
    import_modpack_file: () => importPack("Server Pack (imported)"),

    export_options: ({ id }) => {
      const prefs = exportPrefs[id];
      const items = [
        ...(ctx.content[id] ?? []).map((c) => ({ path: c.path, title: c.title, kind: c.kind, section: c.source as string })),
        ...(id === "survival" ? [{ path: "mods/my-tweaks-1.0.jar", title: "my-tweaks-1.0.jar", kind: "mod", section: "local" }, { path: "resourcepacks/Faithful 32x", title: "Faithful 32x", kind: "resourcepack", section: "local" }] : []),
      ];
      const order = [...sources.map((s) => s.key as string), "local"];
      const keysUsed = [...new Set(items.map((i) => i.section))].sort((a, b) => order.indexOf(a) - order.indexOf(b));
      const sections = keysUsed.map((key) => {
        const choices: ExportChoice[] = key === "local" ? ["file", "skip"] : key.startsWith("custom:") ? ["reference", "file", "skip"] : ["reference", "skip"];
        const choice = prefs?.sections[key] ?? choices[0];
        return { key, name: key === "local" ? "Your own files" : sources.find((s) => s.key === key)?.name ?? key, choice, choices };
      });
      return {
        name: ctx.instances.find((i) => i.id === id)?.name ?? id, version: prefs?.version ?? "1.0.0",
        files: ["config/sodium-options.json", "config/iris.properties", "config/jei/jei-client.ini", "config/jei/blacklist.cfg", "config/modmenu.json", "kubejs/server_scripts/recipes.js", "options.txt", "servers.dat"]
          .map((path, n) => ({ path, size: 200 + n * 731, selected: prefs?.files.includes(path) ?? !/^(options|servers)/.test(path) })),
        sections,
        items: items.map((i) => ({ ...i, choice: prefs?.items[i.path] ?? sections.find((s) => s.key === i.section)!.choice })),
      };
    },
    export_hpack: async ({ path }) => {
      await wait(900);
      return { path, size: 48 * 1024, skipped: [
        { title: "Alvorada", reason: "Horizon modpacks can't hold shader packs", url: null },
        { title: "my-tweaks.hmod", reason: "Horizon modpacks only list mods from Horizon's registry", url: null },
      ] };
    },
    export_mrpack: async ({ id, selection, path }) => {
      exportPrefs[id] = { version: selection.version, files: selection.files, sections: selection.sections, items: selection.items };
      await wait(900);
      const skipped = (ctx.content[id] ?? []).some((c) => c.source === "curseforge" && selection.items[c.path] !== "skip")
        ? [{ title: "Just Enough Items", reason: "The author only allows downloads from CurseForge's website", url: "https://www.curseforge.com/projects/238222" }] : [];
      return { path, size: 6 * 1024 * 1024, skipped };
    },
  };
}
