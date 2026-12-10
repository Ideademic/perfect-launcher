// Browser-only stand-in for the Rust backend, for UI development and screenshots.
type Cb = (p: unknown) => void;
const listeners = new Map<string, Set<Cb>>();
const emit = (ev: string, p: unknown) => listeners.get(ev)?.forEach((cb) => cb(p));

let settings = {
  accent: "#3d7a4f", scheme: "auto", memory_mb: 4096, concurrency: 24, show_snapshots: false,
  close_on_launch: false, java_path: null, auto_download_java: false, jvm_args: [], resolution: null, client_id: null, curseforge_key: null,
};
const now = Date.now();
let instances: any[] = [
  { id: "survival", name: "Survival", minecraft: "1.21.4", loader: { kind: "fabric", version: "0.16.14" }, memory_mb: null, java_path: null, jvm_args: [], icon: null, created: null, last_played: new Date(now - 3600e3).toISOString(), source: null },
  { id: "create-pack", name: "Create: Above and Beyond", minecraft: "1.20.1", loader: { kind: "forge", version: "47.3.0" }, memory_mb: 6144, java_path: null, jvm_args: [], icon: "symbol:cookie9:#e0802b:settings", created: null, last_played: new Date(now - 86400e3 * 3).toISOString(), source: "curseforge:542763:cf-pack-2" },
  { id: "vanilla", name: "Vanilla 1.21.4", minecraft: "1.21.4", loader: { kind: "vanilla", version: null }, memory_mb: null, java_path: null, jvm_args: [], icon: null, created: null, last_played: null, source: null },
  { id: "neo", name: "NeoForge playground", minecraft: "1.21.1", loader: { kind: "neoforge", version: "21.1.77" }, memory_mb: null, java_path: null, jvm_args: [], icon: null, created: null, last_played: null, source: "modrinth:abc" },
];
let accounts = { active: "a1", accounts: [{ uuid: "a1", name: "Steve", skin_url: null }] };
const localFiles: Record<string, any[]> = { survival: [{ name: "my-tweaks-1.0.jar", kind: "mod", path: "mods/my-tweaks-1.0.jar" }, { name: "Faithful 32x", kind: "resourcepack", path: "resourcepacks/Faithful 32x" }] };
/** Mock: a newer version for anything whose version_id is still "v". */
const pendingUpdates = (id: string) => (content[id] ?? []).filter((c) => !c.locked && c.project_id && c.version_id === "v")
  .map((c) => ({ source: c.source, project_id: c.project_id, title: c.title, current: c.version_name, latest: `${c.version_name}+1` }));
const running = new Set<string>();
const content: Record<string, any[]> = { survival: [
  { source: "modrinth", project_id: "AANobbMI", version_id: "v", version_name: "mc1.21.4-0.6.5", title: "Sodium", kind: "mod", path: "mods/sodium.jar", dependency: false, locked: false, requires: ["P7dR8mSH"] },
  { source: "modrinth", project_id: "YL57xq9U", version_id: "v", version_name: "1.8.8", title: "Iris Shaders", kind: "mod", path: "mods/iris.jar", dependency: false, locked: true, requires: ["P7dR8mSH", "AANobbMI"] },
  { source: "modrinth", project_id: "P7dR8mSH", version_id: "v2", version_name: "0.116.1+1.21.4", title: "Fabric API", kind: "mod", path: "mods/fabric-api.jar", dependency: true, locked: false, requires: [] },
  // Installed for a mod that's gone since: an unused library.
  { source: "modrinth", project_id: "9s6osm5g", version_id: "v2", version_name: "17.0.144", title: "Cloth Config API", kind: "mod", path: "mods/cloth-config.jar", dependency: true, locked: false, requires: ["P7dR8mSH"] },
  { source: "modrinth", project_id: "mOgUt4GM", version_id: "v2", version_name: "13.0.2", title: "Mod Menu", kind: "mod", path: "mods/modmenu.jar", dependency: false, locked: false, requires: ["P7dR8mSH"] },
  { source: "curseforge", project_id: "238222", version_id: "v", version_name: "JEI 19.21", title: "Just Enough Items", kind: "mod", path: "mods/jei.jar", dependency: false, locked: false, requires: [] },
  { source: "modrinth", project_id: "8oi3bsk5", version_id: "v2", version_name: "2.5.8", title: "Terralith", kind: "datapack", path: "datapacks/Terralith_1.21_v2.5.8.zip", dependency: false, locked: false, requires: [] },
], "create-pack": [
  { source: "curseforge", project_id: "328085", version_id: "v2", version_name: "create-1.20.1-0.5.1.j", title: "Create", kind: "mod", path: "mods/create-1.20.1-0.5.1.j.jar", dependency: false, locked: false, requires: [] },
  { source: "curseforge", project_id: "245755", version_id: "v2", version_name: "waystones-forge-1.20-14.1.6", title: "Waystones", kind: "mod", path: "mods/waystones.jar", dependency: false, locked: true, requires: ["283644"] },
  { source: "curseforge", project_id: "283644", version_id: "v2", version_name: "balm-forge-1.20.1-7.3.9", title: "Balm", kind: "mod", path: "mods/balm.jar", dependency: false, locked: false, requires: [] },
] };
/** Mock: the pack the create-pack instance came from, and its versions (newest first). */
const packVersions = ["1.4", "1.3", "1.2", "1.1"].map((v, n) => ({
  source: "curseforge", project_id: "542763", version_id: `cf-pack-${4 - n}`, version_name: v, filename: `CABAB-${v}.zip`, url: "#", sha1: null, size: 2e7,
  required_deps: [], page: "#", published: new Date(now - 86400e3 * (n * 40 + 5)).toISOString(), game_versions: ["1.20.1"], loaders: ["forge"],
}));
const enabled = (c: any) => !c.path.endsWith(".disabled");
/** Mock of Manifest::dependents / orphans / orphans_of. */
const needs = (o: any, i: any) => o.path !== i.path && enabled(o) && o.source === i.source && !!i.project_id && (o.requires ?? []).includes(i.project_id);
function orphans(items: any[]) {
  const gone = new Set<string>();
  for (;;) {
    const more = items.filter((i) => i.dependency && !gone.has(i.path) && !items.some((o) => !gone.has(o.path) && needs(o, i)));
    if (!more.length) break;
    more.forEach((i) => gone.add(i.path));
  }
  return items.filter((i) => gone.has(i.path));
}
function orphansOf(items: any[], source: string, requires: string[]) {
  const all = orphans(items);
  const want = new Set(requires), picked = new Set<string>();
  for (;;) {
    const more = all.filter((o) => o.source === source && want.has(o.project_id) && !picked.has(o.path));
    if (!more.length) break;
    for (const o of more) { picked.add(o.path); (o.requires ?? []).forEach((r: string) => want.add(r)); }
  }
  return all.filter((o) => picked.has(o.path));
}
// [source, id, title, author, summary, downloads, the same project on the other platform]
const fakeHits: [string, string, string, string, string, number, { source: string; id: string; downloads: number }?][] = [
  ["modrinth", "AANobbMI", "Sodium", "jellysquid3", "The fastest and most compatible rendering optimization mod for Minecraft.", 98e6, { source: "curseforge", id: "394468", downloads: 41e6 }],
  ["curseforge", "238222", "Just Enough Items (JEI)", "mezz", "View Items and Recipes", 410e6, { source: "modrinth", id: "u6dRKJwZ", downloads: 12e6 }],
  ["modrinth", "YL57xq9U", "Iris Shaders", "coderbot", "A modern shader pack loader for Minecraft intended to be compatible with existing OptiFine shader packs", 61e6],
  ["curseforge", "324717", "Jade 🔍", "Snownee", "Shows information about what you are looking at. (Hwyla/Waila fork)", 220e6],
  ["modrinth", "gvQqBUqZ", "Lithium", "jellysquid3", "No-compromises game logic optimization mod.", 52e6, { source: "curseforge", id: "360438", downloads: 30e6 }],
  ["curseforge", "328085", "Create", "simibubi", "Aesthetic Technology that empowers the Player", 140e6],
  ["modrinth", "mOgUt4GM", "Mod Menu", "Prospector", "Adds a mod menu to view the list of mods you have installed.", 70e6],
  ["curseforge", "245755", "Waystones", "BlayTheNinth", "Teleport back to activated waystones.", 180e6],
];
const fakeDataPacks: typeof fakeHits = [
  ["modrinth", "8oi3bsk5", "Terralith", "Stardust Labs", "Explore almost 100 new biomes consisting of both realism and light fantasy, using just Vanilla blocks.", 9e6, { source: "curseforge", id: "513688", downloads: 6e6 }],
  ["modrinth", "tpehi7ww", "Dungeons and Taverns", "nova", "Adds new structures to the game, while keeping the vanilla style.", 4e6],
  ["curseforge", "561539", "Incendium", "Stardust Labs", "A Nether overhaul that adds new biomes, structures, mobs and items.", 3e6],
];
/** Mock: a few versions per platform, CurseForge ones shifted so the merged list interleaves. */
function fakeVersions(source: string, id: string, minecraft: string, loader: string | null) {
  const count = source === "modrinth" ? 5 : 4;
  return Array.from({ length: count }, (_, n) => {
    const name = `${source === "modrinth" ? "mc" : ""}${minecraft}-0.${6 - n}.${source === "modrinth" ? 2 : 1}`;
    return {
      source, project_id: id, version_id: `${source}-${id}-${n}`, version_name: source === "modrinth" ? name : `${name} (${loader ?? "Any"})`,
      filename: `mod-${name}.jar`, url: n === 2 && source === "curseforge" ? null : "#", sha1: null, size: 1e6, required_deps: [],
      page: "#", published: new Date(now - 86400e3 * (n * 20 + (source === "curseforge" ? 9 : 0))).toISOString(),
      game_versions: [minecraft], loaders: loader ? [loader] : [],
    };
  });
}

let javaInstalled = false;
const MOCK_PACK_SIZE = 6 * 1024 * 1024;
const exportPrefs: Record<string, { version: string; files: string[]; excludedLocal: string[] }> = {};
const images: Record<string, string> = {};
const handlers: Record<string, (a: any) => unknown> = {
  get_settings: () => structuredClone(settings),
  list_system_javas: () => [
    { path: "/Library/Java/JavaVirtualMachines/temurin-25.jdk/Contents/Home/bin/java", home: "/Library/Java/JavaVirtualMachines/temurin-25.jdk/Contents/Home", major: 25, version: "25.0.5", vendor: "Eclipse Adoptium", arch: "aarch64", source: "/Library/Java/JavaVirtualMachines" },
    { path: "/Library/Java/JavaVirtualMachines/temurin-21.jdk/Contents/Home/bin/java", home: "/Library/Java/JavaVirtualMachines/temurin-21.jdk/Contents/Home", major: 21, version: "21.0.13", vendor: "Eclipse Adoptium", arch: "aarch64", source: "/Library/Java/JavaVirtualMachines" },
  ],
  install_java: () => { javaInstalled = true; },
  set_settings: ({ settings: s }) => { settings = s; },
  data_dir: () => "~/Library/Application Support/Perfect Launcher",
  list_versions: () => ["1.21.4", "1.21.3", "1.21.1", "1.20.6", "1.20.4", "1.20.1", "1.19.4", "1.18.2", "1.16.5", "1.12.2", "1.8.9"]
    .map((id) => ({ id, kind: "release", release_time: "" })).concat([{ id: "25w02a", kind: "snapshot", release_time: "" }]),
  loader_versions: ({ kind }) => kind === "vanilla" ? [] : kind === "fabric" ? ["0.16.14", "0.16.10", "0.15.11"] : kind === "neoforge" ? ["21.1.77", "21.1.70"] : ["47.3.0", "47.2.0"],
  list_instances: () => structuredClone(instances),
  create_instance: ({ name, minecraft, loader, icon }) => {
    const inst = { id: name.toLowerCase().replace(/[^a-z0-9]+/g, "-"), name, minecraft, loader, memory_mb: null, java_path: null, jvm_args: [], icon: icon ?? null, created: new Date().toISOString(), last_played: null, source: null };
    instances.push(inst); return inst;
  },
  update_instance: ({ instance }) => { instances = instances.map((i) => (i.id === instance.id ? instance : i)); },
  delete_instance: ({ id }) => { instances = instances.filter((i) => i.id !== id); },
  instance_folder: ({ id }) => `/instances/${id}/minecraft`,
  set_instance_image: ({ id, pngBase64 }) => {
    const inst = instances.find((i) => i.id === id); images[id] = `data:image/png;base64,${pngBase64}`;
    inst.icon = `image:icon-${Date.now()}.png`; return structuredClone(inst);
  },
  instance_image: ({ id }) => images[id] ?? null,
  list_accounts: () => structuredClone(accounts),
  begin_sign_in: () => ({ device_code: "x", user_code: "F7QK-2MZP", verification_uri: "https://www.microsoft.com/link", expires_in: 900, interval: 5, message: null }),
  finish_sign_in: async () => { await new Promise((r) => setTimeout(r, 4000)); accounts.accounts.push({ uuid: "a2", name: "Alex", skin_url: null }); accounts.active = "a2"; return structuredClone(accounts); },
  set_active_account: ({ uuid }) => { accounts.active = uuid; return structuredClone(accounts); },
  remove_account: ({ uuid }) => { accounts.accounts = accounts.accounts.filter((a) => a.uuid !== uuid); if (accounts.active === uuid) accounts.active = accounts.accounts[0]?.uuid ?? null; return structuredClone(accounts); },
  running_instances: () => [...running],
  launch_instance: async ({ id }) => {
    // Forge 1.20.1 needs Java 17, which the mock system doesn't have.
    if (id === "create-pack" && !javaInstalled) throw "NEEDS_JAVA:17:java-runtime-gamma:false:1.20.1";
    const stages = ["metadata", "java", "libraries", "assets", "natives"];
    for (const s of stages) {
      for (let i = 0; i <= 10; i++) { emit("launch-progress", { instance: id, stage: s, done: i * 10, total: 100 }); await new Promise((r) => setTimeout(r, 40)); }
    }
    running.add(id);
    emit("launch-progress", { instance: id, stage: "running", done: 0, total: 0 });
    emit("game-log", { instance: id, line: "[main/INFO]: Setting user: Steve" });
    emit("game-log", { instance: id, line: "[Render thread/INFO]: Backend library: LWJGL version 3.3.3" });
  },
  search_content: ({ query }) => ({
    hits: (query.kind === "datapack" ? fakeDataPacks : fakeHits).filter(([, , t]) => t.toLowerCase().includes(query.text.toLowerCase()))
      .map(([source, id, title, author, summary, downloads, other]) => ({
        source, id, slug: id, title, author, summary, downloads: downloads + (other?.downloads ?? 0), icon: null, url: "#",
        others: other ? [{ ...other, slug: other.id, url: "#" }] : [],
      })),
    total: 8, notices: [],
  }),
  content_versions: async ({ id, kind, refs }) => {
    await new Promise((r) => setTimeout(r, 500));
    if (kind === "modpack" && refs[0]?.id === "542763") return { versions: structuredClone(packVersions), notices: [] };
    const inst = id ? instances.find((i) => i.id === id) : null;
    const loader = kind === "mod" && inst && inst.loader.kind !== "vanilla" ? inst.loader.kind : null;
    const versions = refs.flatMap((r: any) => fakeVersions(r.source, r.id, inst?.minecraft ?? "1.21.4", loader))
      .sort((a: any, b: any) => b.published.localeCompare(a.published));
    return { versions, notices: [] };
  },
  list_content: ({ id }) => ({ items: structuredClone(content[id] ?? []), local: structuredClone(localFiles[id] ?? []) }),
  check_updates: async ({ id }) => { await new Promise((r) => setTimeout(r, 600)); return { updates: pendingUpdates(id), notices: [] }; },
  update_content: async ({ id, source, project }) => {
    await new Promise((r) => setTimeout(r, 1000));
    const updated = pendingUpdates(id).filter((u) => !project || (u.source === source && u.project_id === project));
    for (const u of updated) { const c = content[id].find((c) => c.source === u.source && c.project_id === u.project_id); c.version_id = "v2"; c.version_name = u.latest; }
    return { updated, notices: [], manual: [] };
  },
  set_content_locked: ({ id, source, project, locked }) => { const c = (content[id] ?? []).find((c) => c.source === source && c.project_id === project); if (c) c.locked = locked; },
  install_content: async ({ id, source, project, title, kind, version, others }) => {
    await new Promise((r) => setTimeout(r, 1200));
    // Replace this project, and the same project from the other platform.
    const gone = [{ source, id: project }, ...(others ?? [])];
    content[id] = (content[id] ?? []).filter((c) => !gone.some((g) => g.source === c.source && g.id === c.project_id));
    const folder = ({ mod: "mods", resourcepack: "resourcepacks", shader: "shaderpacks", datapack: "datapacks" } as Record<string, string>)[kind] ?? "mods";
    content[id].push({ source, project_id: project, version_id: version ?? "v", version_name: version ?? "latest", title, kind, path: `${folder}/${project}.${kind === "mod" ? "jar" : "zip"}`, dependency: false, locked: false, requires: [] });
    return [];
  },
  content_deps: ({ id }) => {
    const items = content[id] ?? [];
    const required_by: Record<string, string[]> = {};
    for (const i of items) { const by = items.filter((o) => needs(o, i)).map((o) => o.title); if (by.length) required_by[i.path] = by; }
    return { required_by, orphans: structuredClone(orphans(items)) };
  },
  content_orphans: ({ id, source, requires }) => structuredClone(orphansOf(content[id] ?? [], source, requires)),
  remove_content_files: ({ id, paths }) => {
    content[id] = (content[id] ?? []).filter((c) => !paths.includes(c.path));
    localFiles[id] = (localFiles[id] ?? []).filter((f) => !paths.includes(f.path));
  },
  pack_status: async ({ id }) => {
    const inst = instances.find((i) => i.id === id);
    const m = /^curseforge:542763:(.+)$/.exec(inst?.source ?? "");
    if (!m) return null;
    await new Promise((r) => setTimeout(r, 400));
    const cur = packVersions.findIndex((v) => v.version_id === m[1]);
    return {
      source: "curseforge", project: "542763", title: "Create: Above and Beyond", icon: "https://picsum.photos/seed/cabab/64",
      url: "https://www.curseforge.com/minecraft/modpacks/create-above-and-beyond", current_id: m[1], current: packVersions[cur]?.version_name ?? "",
      latest: cur > 0 ? structuredClone(packVersions[0]) : null, recorded: true,
    };
  },
  update_pack: async ({ id, version }) => {
    await new Promise((r) => setTimeout(r, 1500));
    const inst = instances.find((i) => i.id === id);
    const from = packVersions.find((v) => inst.source.endsWith(`:${v.version_id}`))?.version_name ?? "an unknown version";
    const to = packVersions.find((v) => v.version_id === (version ?? packVersions[0].version_id))!;
    inst.source = `curseforge:542763:${to.version_id}`;
    return {
      instance: structuredClone(inst), from, to: to.version_name, changed: 14, removed: ["createaddition-1.20.1-1.2.1.jar", "farsight-1.20.1-3.6.jar"],
      kept_changes: ["config/create-client.toml", "options.txt"], locked: ["Waystones"], notes: [], manual: [],
    };
  },
  set_content_enabled: ({ id, path, enabled }) => {
    const np = enabled ? path.replace(/\.disabled$/, "") : `${path}.disabled`;
    for (const c of content[id] ?? []) if (c.path === path) c.path = np;
    for (const f of localFiles[id] ?? []) if (f.path === path) { f.path = np; f.name = np.split("/").pop()!; }
    return np;
  },
  remove_content_file: ({ id, path }) => {
    content[id] = (content[id] ?? []).filter((c) => c.path !== path);
    localFiles[id] = (localFiles[id] ?? []).filter((f) => f.path !== path);
  },
  content_icons: ({ id }) => Object.fromEntries((content[id] ?? []).filter((c) => c.project_id).map((c) => [c.path, `https://picsum.photos/seed/${c.project_id}/64`])),
  remove_content: ({ id, source, project }) => { content[id] = (content[id] ?? []).filter((c) => !(c.source === source && c.project_id === project)); },
  install_modpack: async () => { await new Promise((r) => setTimeout(r, 2000)); return { instance: instances[0], manual: [] }; },
  import_modpack_file: async () => ({ instance: instances[0], manual: [] }),
  export_options: ({ id }) => ({
    name: instances.find((i) => i.id === id)?.name ?? id, version: exportPrefs[id]?.version ?? "1.0.0",
    files: ["config/sodium-options.json", "config/iris.properties", "config/jei/jei-client.ini", "config/jei/blacklist.cfg", "config/modmenu.json", "kubejs/server_scripts/recipes.js", "options.txt", "servers.dat"]
      .map((path, n) => ({ path, size: 200 + n * 731, selected: exportPrefs[id]?.files.includes(path) ?? !/^(options|servers)/.test(path) })),
    local: (localFiles[id] ?? []).map((f) => ({ ...f, selected: !exportPrefs[id]?.excludedLocal.includes(f.path) })),
  }),
  export_mrpack: async ({ id, selection, path }) => {
    const local = (localFiles[id] ?? []).map((f) => f.path);
    exportPrefs[id] = { version: selection.version, files: selection.files, excludedLocal: local.filter((p) => !selection.local.includes(p)) };
    await new Promise((r) => setTimeout(r, 900));
    const skipped = (content[id] ?? []).some((c) => c.source === "curseforge")
      ? [{ title: "Just Enough Items", reason: "The author only allows downloads from CurseForge's website", url: "https://www.curseforge.com/projects/238222" }] : [];
    return { path: path ?? `/cache/exports/${id}.mrpack`, size: MOCK_PACK_SIZE, skipped };
  },
  // Fake pack bytes: a recognisable header, then filler, so P2P can be tried between two tabs.
  export_bytes: () => {
    const b = new Uint8Array(MOCK_PACK_SIZE);
    b.set(new TextEncoder().encode("PK-mock-mrpack"));
    for (let i = 14; i < b.length; i++) b[i] = i % 251;
    return b.buffer;
  },
  import_modpack_bytes: async (bytes: Uint8Array) => {
    if (!(bytes instanceof Uint8Array) || bytes.length === 0) throw "The received pack is empty.";
    if (new TextDecoder().decode(bytes.slice(0, 14)) !== "PK-mock-mrpack") throw "That file isn't a Modrinth (.mrpack) or CurseForge modpack.";
    await new Promise((r) => setTimeout(r, 1200));
    const inst = { ...structuredClone(instances[0]), id: `received-${Date.now()}`, name: "Received pack", last_played: null, created: new Date().toISOString() };
    instances.push(inst);
    return { instance: inst, manual: [] };
  },
  stop_instance: ({ id }) => { running.delete(id); emit("game-exit", { instance: id, code: 0, crashed: false }); },
};

export const mock = {
  async invoke<T>(cmd: string, args?: unknown): Promise<T> {
    await new Promise((r) => setTimeout(r, 60));
    const h = handlers[cmd];
    if (!h) throw `mock: unknown command ${cmd}`;
    return (await h(args ?? {})) as T;
  },
  async listen(event: string, cb: Cb) {
    if (!listeners.has(event)) listeners.set(event, new Set());
    listeners.get(event)!.add(cb);
    return () => listeners.get(event)!.delete(cb);
  },
};
