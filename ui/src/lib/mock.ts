// Browser-only stand-in for the Rust backend, for UI development and screenshots.
import { mockSkinFor, skinHandlers } from "./mockSkinHandlers";
import { mockPending, sourceHandlers } from "./mockSources";
import { toolHandlers } from "./mockSourceTool";
import { browseHandlers } from "./mockBrowse";
import { sharingHandlers } from "./mockSharing";
import { horizonContent, horizonHandlers, horizonInstance } from "./mockHorizon";
import { MOD_CHECK_INSTANCE, modCheckHandlers, quiltContent, quiltLocal } from "./mockModCheck";
import { inboxHandlers } from "./mockInbox";
type Cb = (p: unknown) => void;
const listeners = new Map<string, Set<Cb>>();
const emit = (ev: string, p: unknown) => listeners.get(ev)?.forEach((cb) => cb(p));

let settings = {
  accent: "#3d7a4f", scheme: "auto", motion: "system", contrast: "system", memory_mb: 4096, concurrency: 24, show_snapshots: false,
  close_on_launch: false, java_path: null, auto_download_java: false, jvm_args: [], resolution: null, client_id: null,
  auto_check_updates: true, language: null as string | null,
  check_mods_before_launch: true, inbox_muted: [] as string[],
  share_relays: ["wss://nos.lol", "wss://relay.primal.net", "wss://relay.snort.social", "wss://offchain.pub", "wss://relay.nostr.net"],
  share_servers: ["https://nostr.download", "https://blossom.yakihonne.com", "https://blossom.ditto.pub", "https://files.sovbit.host", "https://blossom.data.haus"],
};
const now = Date.now();
let instances: any[] = [
  { id: "survival", name: "Survival", minecraft: "1.21.4", loader: { kind: "fabric", version: "0.16.14" }, memory_mb: null, java_path: null, jvm_args: [], icon: null, created: new Date(now - 86400e3 * 40).toISOString(), last_played: new Date(now - 3600e3).toISOString(), source: null, resolution: null, playtime_secs: 43 * 3600 + 1200, last_session_secs: 5400, pinned: true, symbol_icon: null, picture_icon: null },
  { id: "create-pack", name: "Create: Above and Beyond", minecraft: "1.20.1", loader: { kind: "forge", version: "47.3.0" }, memory_mb: 6144, java_path: null, jvm_args: [], icon: "symbol:cookie9:#e0802b:settings", created: new Date(now - 86400e3 * 90).toISOString(), last_played: new Date(now - 86400e3 * 3).toISOString(), source: "curseforge:542763:cf-pack-2", resolution: [1600, 900], playtime_secs: 12 * 3600, last_session_secs: 3600, pinned: false, symbol_icon: "symbol:cookie9:#e0802b:settings", picture_icon: null },
  { id: "vanilla", name: "Vanilla 1.21.4", minecraft: "1.21.4", loader: { kind: "vanilla", version: null }, memory_mb: null, java_path: null, jvm_args: [], icon: null, created: new Date(now - 86400e3 * 10).toISOString(), last_played: null, source: null, resolution: null, playtime_secs: 0, last_session_secs: null, pinned: false, symbol_icon: null, picture_icon: null },
  { id: "neo", name: "NeoForge playground", minecraft: "1.21.1", loader: { kind: "neoforge", version: "21.1.77" }, memory_mb: null, java_path: null, jvm_args: [], icon: null, created: new Date(now - 86400e3 * 2).toISOString(), last_played: null, source: "modrinth:abc", resolution: null, playtime_secs: 900, last_session_secs: 900, pinned: false, symbol_icon: null, picture_icon: null },
  { id: "quilt", name: "Quilt sandbox", minecraft: "1.21.1", loader: { kind: "quilt", version: "0.26.4" }, memory_mb: null, java_path: null, jvm_args: [], icon: null, created: new Date(now - 86400e3 * 2).toISOString(), last_played: null, source: null, resolution: null, playtime_secs: 900, last_session_secs: 900, pinned: false, symbol_icon: null, picture_icon: null },
  { id: "forge-plain", name: "Forge 1.20.1", minecraft: "1.20.1", loader: { kind: "forge", version: "47.3.0" }, memory_mb: null, java_path: null, jvm_args: [], icon: null, created: new Date(now - 86400e3 * 2).toISOString(), last_played: null, source: null, resolution: null, playtime_secs: 900, last_session_secs: 900, pinned: false, symbol_icon: null, picture_icon: null },
];
instances.push(horizonInstance(now));
let accounts = { active: "a1", accounts: [{ uuid: "a1", name: "Steve", skin_url: mockSkinFor("a1") as string | null }] };
const localFiles: Record<string, any[]> = { survival: [{ name: "my-tweaks-1.0.jar", kind: "mod", path: "mods/my-tweaks-1.0.jar" }, { name: "lithium-fabric-0.14.3.jar", kind: "mod", path: "mods/lithium-fabric-0.14.3.jar" }, { name: "Faithful 32x", kind: "resourcepack", path: "resourcepacks/Faithful 32x" }],
  "create-pack": [{ name: "cabab-tweaks.jar", kind: "mod", path: "mods/cabab-tweaks.jar" }, { name: "my-shortcuts.jar", kind: "mod", path: "mods/my-shortcuts.jar" }, { name: "Better Leaves.zip", kind: "resourcepack", path: "resourcepacks/Better Leaves.zip" }] };
/** Mock of pack.json: what the create-pack instance's pack installed (by project, plus one file it didn't identify);
 *  see `modpack::pack_content_paths`. The person's own copy of a pack project (`over_pack`) isn't the pack's. */
const packFiles: Record<string, { projects: string[]; files: string[] }> = {
  "create-pack": { projects: ["328085", "245755", "283644", "238222", "407206", "226447"], files: ["mods/cabab-tweaks.jar"] },
};
function packPaths(id: string): string[] {
  const p = packFiles[id];
  if (!p) return [];
  const strip = (s: string) => s.replace(/\.disabled$/, "");
  return [...(content[id] ?? []).filter((c) => p.projects.includes(c.project_id) && !c.over_pack).map((c) => c.path),
    ...(localFiles[id] ?? []).filter((f) => p.files.includes(strip(f.path))).map((f) => f.path)];
}
const packSet = (id: string) => new Set(packPaths(id));
/** Mock of modpack::check_removable. */
function removeGuard(id: string, paths: string[]) {
  const pack = packSet(id);
  if (paths.some((p) => pack.has(p))) throw "That came with the modpack, so it can't be removed. Disable it instead.";
}
/** Mock: a newer version for anything whose version_id is still "v" (never the pack's own files). */
const pendingUpdates = (id: string) => (content[id] ?? []).filter((c) => !c.locked && !packSet(id).has(c.path) && c.project_id && c.version_id === "v")
  .map((c) => ({ source: c.source, project_id: c.project_id, title: c.title, current: c.version_name, latest: `${c.version_name}+1`, kind: c.kind }));
const running = new Set<string>();
/** Between Play and the game starting; like `starting` in lib.rs. */
const starting = new Set<string>();
const runningSince: Record<string, number> = {};
const busy = (id: string) => running.has(id) || starting.has(id);
/** Mock of AppState::content_unlocked. */
const contentUnlocked = (id: string) => {
  if (busy(id)) throw "Quit Minecraft first: mods and packs can't change while this instance is running or starting.";
};
/** The game of `id` ended: add the session to its play time, like Instance::record_session. */
function endSession(id: string) {
  running.delete(id);
  const inst = instances.find((i) => i.id === id);
  if (inst && runningSince[id]) {
    const secs = Math.round((Date.now() - runningSince[id]) / 1000);
    inst.playtime_secs += secs; inst.last_session_secs = secs;
  }
  delete runningSince[id];
}
const content: Record<string, any[]> = { survival: [
  { source: "modrinth", project_id: "AANobbMI", version_id: "v", version_name: "mc1.21.4-0.6.5", title: "Sodium", kind: "mod", path: "mods/sodium.jar", dependency: false, locked: false, requires: ["P7dR8mSH"] },
  { source: "modrinth", project_id: "YL57xq9U", version_id: "v", version_name: "1.8.8", title: "Iris Shaders", kind: "mod", path: "mods/iris.jar", dependency: false, locked: true, requires: ["P7dR8mSH", "AANobbMI"] },
  { source: "modrinth", project_id: "P7dR8mSH", version_id: "v2", version_name: "0.116.1+1.21.4", title: "Fabric API", kind: "mod", path: "mods/fabric-api.jar", dependency: true, locked: false, requires: [] },
  // Installed for a mod that's gone since: an unused library.
  { source: "modrinth", project_id: "9s6osm5g", version_id: "v2", version_name: "17.0.144", title: "Cloth Config API", kind: "mod", path: "mods/cloth-config.jar", dependency: true, locked: false, requires: ["P7dR8mSH"] },
  { source: "modrinth", project_id: "mOgUt4GM", version_id: "v2", version_name: "13.0.2", title: "Mod Menu", kind: "mod", path: "mods/modmenu.jar", dependency: false, locked: false, requires: ["P7dR8mSH"] },
  { source: "curseforge", project_id: "238222", version_id: "v", version_name: "JEI 19.21", title: "Just Enough Items", kind: "mod", path: "mods/jei.jar", dependency: false, locked: false, requires: [] },
  // From a custom source (Settings → Sources), needing Fabric API from Modrinth.
  { source: "custom:friends-mods", project_id: "glow", version_id: "glow-1", version_name: "1.2.0", title: "Glow Mod", kind: "mod", path: "mods/glow-1.2.0.jar", dependency: false, locked: false, requires: ["modrinth:P7dR8mSH"] },
  { source: "modrinth", project_id: "8oi3bsk5", version_id: "v2", version_name: "2.5.8", title: "Terralith", kind: "datapack", path: "datapacks/Terralith_1.21_v2.5.8.zip", dependency: false, locked: false, requires: [] },
], "create-pack": [
  { source: "curseforge", project_id: "328085", version_id: "v2", version_name: "create-1.20.1-0.5.1.j", title: "Create", kind: "mod", path: "mods/create-1.20.1-0.5.1.j.jar", dependency: false, locked: false, requires: [] },
  { source: "curseforge", project_id: "245755", version_id: "v2", version_name: "waystones-forge-1.20-14.1.6", title: "Waystones", kind: "mod", path: "mods/waystones.jar", dependency: false, locked: true, requires: ["283644"] },
  { source: "curseforge", project_id: "283644", version_id: "v2", version_name: "balm-forge-1.20.1-7.3.9", title: "Balm", kind: "mod", path: "mods/balm.jar", dependency: false, locked: false, requires: [] },
  // The pack's JEI, off since the person installed a newer one themselves (below).
  { source: "curseforge", project_id: "238222", version_id: "v2", version_name: "jei-1.20.1-forge-15.3.0.4", title: "Just Enough Items", kind: "mod", path: "mods/jei-1.20.1-forge-15.3.0.4.jar.disabled", dependency: false, locked: false, requires: [] },
  { source: "curseforge", project_id: "407206", version_id: "v2", version_name: "createaddition-1.20.1-1.2.4", title: "Create Crafts & Additions", kind: "mod", path: "mods/createaddition-1.20.1-1.2.4.jar.disabled", dependency: false, locked: false, requires: ["328085"] },
  { source: "curseforge", project_id: "226447", version_id: "v2", version_name: "Default Dark Mode 1.20", title: "Default Dark Mode", kind: "resourcepack", path: "resourcepacks/DefaultDarkMode.zip", dependency: false, locked: false, requires: [] },
  // The person's own, added after the pack.
  { source: "curseforge", project_id: "238222", version_id: "v", version_name: "jei-1.20.1-forge-15.8.2.24", title: "Just Enough Items", kind: "mod", path: "mods/jei-1.20.1-forge-15.8.2.24.jar", dependency: false, locked: false, requires: [], over_pack: true },
  { source: "curseforge", project_id: "324717", version_id: "v", version_name: "Jade-1.20.1-forge-11.8.0", title: "Jade", kind: "mod", path: "mods/Jade-1.20.1-forge-11.8.0.jar", dependency: false, locked: false, requires: [] },
] };
/** Mock: the pack the create-pack instance came from, and its versions (newest first). */
const packVersions = ["1.4", "1.3", "1.2", "1.1"].map((v, n) => ({
  source: "curseforge", project_id: "542763", version_id: `cf-pack-${4 - n}`, version_name: v, filename: `CABAB-${v}.zip`, url: "#", sha1: null, size: 2e7,
  required_deps: [], page: "#", published: new Date(now - 86400e3 * (n * 40 + 5)).toISOString(), game_versions: ["1.20.1"], loaders: ["forge"],
}));
const enabled = (c: any) => !c.path.endsWith(".disabled");
/** Mock of Manifest::dependents / orphans / orphans_of. */
/** A requirement as "<source>:<id>" (Installed::requires names other sources that way). */
const qual = (src: string, r: string) => (/^(modrinth|curseforge|custom):/.test(r) ? r : `${src}:${r}`);
const needs = (o: any, i: any) => o.path !== i.path && enabled(o) && !!i.project_id && (o.requires ?? []).some((r: string) => qual(o.source, r) === qual(i.source, i.project_id));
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
const loaderNames: Record<string, string> = { vanilla: "Minecraft", fabric: "Fabric", quilt: "Quilt", forge: "Forge", neoforge: "NeoForge" };
const targetLabel = (minecraft: string, kind: string) => `${loaderNames[kind] ?? kind} ${minecraft}`;
/** Mock: what changing an instance's version would do. Every status shows up with the sample content. */
function retargetPlan(id: string, minecraft: string, loader: { kind: string; version: string | null }) {
  const inst = instances.find((i) => i.id === id);
  const label = targetLabel(minecraft, loader.kind);
  const sameFamily = (a: string, b: string) => a === b || (a === "fabric" && b === "quilt") || (a === "quilt" && b === "fabric");
  const items: any[] = (content[id] ?? []).map((c, n) => {
    const base = { title: c.title, source: c.source, project_id: c.project_id, kind: c.kind, path: c.path, current: c.version_name,
      to_version_id: null, to_version: null, locked: c.locked, dependency: c.dependency, disabled: c.path.endsWith(".disabled"), note: null };
    if (c.kind === "mod" && loader.kind === "vanilla") return { ...base, action: "disable", note: "Vanilla Minecraft can't load mods." };
    // The third sample mod never has a version for the target; the rest do unless the loader family changes.
    if (n === 2 || (c.kind === "mod" && !sameFamily(inst.loader.kind, loader.kind) && n !== 0)) return { ...base, action: "disable", note: `No version for ${c.kind === "mod" ? label : `Minecraft ${minecraft}`}.` };
    if (minecraft === inst.minecraft && sameFamily(inst.loader.kind, loader.kind)) return { ...base, action: "keep" };
    return { ...base, action: "update", to_version_id: `${c.project_id}-${minecraft}`, to_version: `${minecraft}-${c.version_name.split("-").pop()}`,
      note: c.locked ? "Locked, but its version has to change. It stays locked afterwards." : null };
  });
  items.push({ title: "Fresh Animations", source: "modrinth", project_id: "50dA9Sha", kind: "resourcepack", path: "resourcepacks/FreshAnimations.zip", current: "1.9.2",
    action: "keep", to_version_id: null, to_version: null, locked: false, dependency: false, disabled: false, note: null });
  items.push({ title: "Cloth Config", source: "modrinth", project_id: "", kind: "mod", path: "mods/cloth-config.jar", current: "cloth-config.jar",
    action: "unknown", to_version_id: null, to_version: null, locked: false, dependency: false, disabled: false, note: "Came with a modpack and couldn't be identified, so it's left as it is." });
  for (const f of localFiles[id] ?? []) items.push({ title: f.name, source: null, project_id: "", kind: f.kind, path: f.path, current: f.name, action: "unknown",
    to_version_id: null, to_version: null, locked: false, dependency: false, disabled: f.path.endsWith(".disabled"), note: "Your own file: the launcher can't tell if it works, so it's left as it is." });
  const warnings: string[] = [];
  if (inst.source) warnings.push("This instance came from a modpack. Changing its version detaches it from the pack, so it won't get the pack's updates.");
  if (minecraft.startsWith("1.21") && inst.minecraft.startsWith("1.20")) warnings.push(`This instance is set to use Java 17 (/Library/Java/JavaVirtualMachines/temurin-17.jdk/Contents/Home/bin/java), but Minecraft ${minecraft} needs Java 21. Change or clear the Java setting before playing.`);
  return { target: { minecraft, loader }, items, warnings };
}
// ---------- worlds, servers, screenshots ----------
const MB = 1024 * 1024;
const worlds: Record<string, any[]> = {
  survival: [
    { folder: "New World", name: "Our Survival World", game_mode: "survival", last_played: now - 3600e3, size: 412 * MB, icon: "https://picsum.photos/seed/world1/64", version: "1.21.4", cheats: false },
    { folder: "Creative build", name: "Castle (creative)", game_mode: "creative", last_played: now - 86400e3 * 2, size: 88 * MB, icon: "https://picsum.photos/seed/world2/64", version: "1.21.4", cheats: true },
    { folder: "Hardcore 2", name: "Hardcore attempt #2", game_mode: "hardcore", last_played: now - 86400e3 * 30, size: 23 * MB, icon: null, version: "1.21.1", cheats: false },
  ],
  vanilla: [{ folder: "Speedrun", name: "Speedrun", game_mode: "survival", last_played: now - 86400e3 * 5, size: 12 * MB, icon: null, version: "1.21.4", cheats: false }],
};
const backups: Record<string, any[]> = {
  "survival/New World": [
    { file: "2026-12-08 20.14.02.zip", created: now - 86400e3, size: 380 * MB },
    { file: "2026-12-01 18.40.55.zip", created: now - 86400e3 * 8, size: 351 * MB },
  ],
};
const instancePacks = ["Terralith.zip", "vanilla-tweaks-graves", "Incendium_1.21.zip"];
const worldPacks: Record<string, string[]> = { "survival/New World": ["vanilla-tweaks-graves", "old-pack-from-a-friend.zip"] };
const ICON = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkaPhfDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";
const servers: Record<string, any[]> = {
  survival: [
    { name: "Friends SMP", ip: "smp.example.net", icon: ICON, accept_textures: null },
    { name: "Hypixel", ip: "mc.hypixel.net", icon: null, accept_textures: true },
    { name: "Local test server", ip: "localhost:25566", icon: null, accept_textures: null },
  ],
};
const screenshots: Record<string, any[]> = {
  survival: Array.from({ length: 9 }, (_, n) => {
    const d = new Date(now - n * 86400e3 * 1.7 - n * 3600e3);
    const name = `${d.toISOString().slice(0, 10)}_${String(d.getHours()).padStart(2, "0")}.${String(d.getMinutes()).padStart(2, "0")}.${String(d.getSeconds()).padStart(2, "0")}.png`;
    return { name, path: `https://picsum.photos/seed/shot${n}/1280/720`, modified: d.getTime(), size: 2.4 * MB + n * 91e3 };
  }),
};
const key = (id: string, world: string) => `${id}/${world}`;
const findWorld = (id: string, world: string) => {
  const w = (worlds[id] ?? []).find((w) => w.folder === world);
  if (!w) throw `The world "${world}" doesn't exist any more.`;
  return w;
};
const notRunning = (id: string, what: string) => {
  if (busy(id)) throw `Quit Minecraft first: ${what} while the game is running could lose your changes or damage the world.`;
};
const stamp = () => new Date().toISOString().slice(0, 19).replace("T", " ").replace(/:/g, ".");
const worldHandlers: Record<string, (a: any) => unknown> = {
  list_worlds: async ({ id }) => { await new Promise((r) => setTimeout(r, 300)); return structuredClone(worlds[id] ?? []).sort((a: any, b: any) => (b.last_played ?? 0) - (a.last_played ?? 0)); },
  world_folder: ({ id, world }) => `/instances/${id}/minecraft/saves/${world}`,
  world_backup: async ({ id, world }) => {
    const w = findWorld(id, world);
    await new Promise((r) => setTimeout(r, 900));
    const b = { file: `${stamp()}.zip`, created: Date.now(), size: Math.round(w.size * 0.9) };
    (backups[key(id, world)] ??= []).unshift(b);
    return b;
  },
  world_backup_all: async ({ id }) => {
    for (const w of worlds[id] ?? []) await worldHandlers.world_backup({ id, world: w.folder });
    return (worlds[id] ?? []).length;
  },
  world_backups: ({ id, world }) => structuredClone(backups[key(id, world)] ?? []),
  world_restore: async ({ id, world, file }) => {
    notRunning(id, "restoring a world");
    const safety = (await worldHandlers.world_backup({ id, world })) as any;
    if (!(backups[key(id, world)] ?? []).some((b) => b.file === file)) throw "That backup doesn't exist any more.";
    findWorld(id, world).last_played = Date.now() - 86400e3;
    return safety;
  },
  world_delete_backup: ({ id, world, file }) => { backups[key(id, world)] = (backups[key(id, world)] ?? []).filter((b) => b.file !== file); },
  world_duplicate: async ({ id, world }) => {
    notRunning(id, "copying a world");
    const w = findWorld(id, world);
    let folder = `${world} (copy)`, n = 2;
    while ((worlds[id] ?? []).some((x) => x.folder === folder)) folder = `${world} (copy) ${n++}`;
    await new Promise((r) => setTimeout(r, 600));
    worlds[id].push({ ...structuredClone(w), folder, name: `${w.name} (copy)` });
    return folder;
  },
  world_rename: ({ id, world, name }) => {
    notRunning(id, "renaming a world");
    if (!name.trim()) throw "Give the world a name.";
    findWorld(id, world).name = name.trim();
  },
  world_delete: ({ id, world }) => { notRunning(id, "deleting a world"); findWorld(id, world); worlds[id] = worlds[id].filter((w) => w.folder !== world); },
  world_datapacks: ({ id, world }) => {
    findWorld(id, world);
    const here = worldPacks[key(id, world)] ?? [];
    return [...instancePacks.map((name) => ({ name, in_instance: true, in_world: here.includes(name) })),
      ...here.filter((n) => !instancePacks.includes(n)).map((name) => ({ name, in_instance: false, in_world: true }))]
      .sort((a, b) => a.name.toLowerCase().localeCompare(b.name.toLowerCase()));
  },
  world_set_datapack: ({ id, world, name, enabled }) => {
    notRunning(id, "changing a world's data packs");
    const here = (worldPacks[key(id, world)] ??= []);
    if (enabled && !here.includes(name)) here.push(name);
    if (!enabled) worldPacks[key(id, world)] = here.filter((n) => n !== name);
  },
  instance_datapacks_folder: ({ id }) => `/instances/${id}/minecraft/datapacks`,
  list_servers: ({ id }) => structuredClone(servers[id] ?? []),
  edit_servers: ({ id, edit }) => {
    notRunning(id, "changing the server list");
    const list = (servers[id] ??= []);
    const check = () => { if (list[edit.index]?.ip !== edit.ip) throw "The server list changed in the meantime. Try again."; };
    const clean = (ip: string) => { if (!ip.trim()) throw "Enter the server's address."; if (/\s/.test(ip.trim())) throw "A server address can't contain spaces."; return ip.trim(); };
    if (edit.op === "add") list.push({ name: edit.name.trim() || "Minecraft Server", ip: clean(edit.ip), icon: null, accept_textures: null });
    else if (edit.op === "edit") { check(); const s = list[edit.index]; s.name = edit.new_name.trim() || "Minecraft Server"; const ip = clean(edit.new_ip); if (ip !== s.ip) { s.ip = ip; s.icon = null; } }
    else if (edit.op === "remove") { check(); list.splice(edit.index, 1); }
    else if (edit.op === "move") { check(); const to = Math.max(0, Math.min(list.length - 1, edit.index + edit.by)); list.splice(to, 0, list.splice(edit.index, 1)[0]); }
    return structuredClone(list);
  },
  list_screenshots: async ({ id }) => { await new Promise((r) => setTimeout(r, 200)); return structuredClone(screenshots[id] ?? []); },
  delete_screenshot: ({ id, name }) => { screenshots[id] = (screenshots[id] ?? []).filter((s) => s.name !== name); },
  // A 1×1 PNG stands in for the real file.
  screenshot_bytes: () => Uint8Array.from(atob(ICON), (c) => c.charCodeAt(0)).buffer,
};
/** Mock: "Survival" crashes a few seconds after it starts unless stopped, so the crash panel can be seen. */
const fakeCrash = () => ({
  file: "crash-reports/crash-2026-12-05_10.57.15-client.txt", kind: "game",
  summary: "java.lang.RuntimeException: Mixin transformation of net.caffeinemc.mods.sodium.client.render.chunk.DefaultChunkRenderer failed",
  suspects: [
    { path: "mods/iris.jar", title: "Iris Shaders", reason: "One of its mixins failed to apply", confidence: "high" },
    { path: "mods/my-tweaks-1.0.jar", title: "My Tweaks", reason: "Its code is at the top of the crash's stack trace", confidence: "medium" },
    { path: "mods/sodium.jar", title: "Sodium", reason: "Its code is in the crash's stack trace", confidence: "low" },
    { path: "", title: "Voxy", reason: "Its mixin is in the stack trace. It isn't an enabled mod in this instance", confidence: "low" },
  ],
  details: [
    "Root cause: org.spongepowered.asm.mixin.injection.throwables.InjectionError: Critical injection failure: Callback method iris$injectRender(…) in mixins.iris.json:MixinDefaultChunkRenderer from mod iris failed injection check",
    "This kind of error usually means a mod was made for a different version of Minecraft, the mod loader or another mod. Updating or removing the suspect usually fixes it.",
  ],
});
const lastCrash: Record<string, unknown> = {};
const crashTimers: Record<string, ReturnType<typeof setTimeout>> = {};

let javaInstalled = false;
const images: Record<string, string> = {};
const browse = browseHandlers({ instances: () => instances, content });
content.horizon = structuredClone(horizonContent);
// The Quilt sandbox has mod problems (lib/mockModCheck.ts): Play opens the problems dialog.
content[MOD_CHECK_INSTANCE] = structuredClone(quiltContent);
localFiles[MOD_CHECK_INSTANCE] = structuredClone(quiltLocal);
const modCheck = modCheckHandlers({ content, localFiles });
const horizon = horizonHandlers({ instances: () => instances, content, emit });
const handlers: Record<string, (a: any) => unknown> = {
  ...browse,
  get_settings: () => structuredClone(settings),
  list_system_javas: () => [
    { path: "/Library/Java/JavaVirtualMachines/temurin-25.jdk/Contents/Home/bin/java", home: "/Library/Java/JavaVirtualMachines/temurin-25.jdk/Contents/Home", major: 25, version: "25.0.5", vendor: "Eclipse Adoptium", arch: "aarch64", source: "/Library/Java/JavaVirtualMachines" },
    { path: "/Library/Java/JavaVirtualMachines/temurin-21.jdk/Contents/Home/bin/java", home: "/Library/Java/JavaVirtualMachines/temurin-21.jdk/Contents/Home", major: 21, version: "21.0.13", vendor: "Eclipse Adoptium", arch: "aarch64", source: "/Library/Java/JavaVirtualMachines" },
  ],
  check_java: ({ path }) => {
    if (!/java/i.test(path)) throw "That isn't a Java installation Perfect Launcher can use. Pick the java program in its bin folder, or the Java folder itself.";
    return { path, home: path.replace(/\/bin\/java$/, ""), major: 17, version: "17.0.13", vendor: "Azul Systems, Inc.", arch: "aarch64", source: "Chosen by you" };
  },
  install_java: () => { javaInstalled = true; },
  set_settings: ({ settings: s }) => { settings = s; },
  data_dir: () => "~/Library/Application Support/Perfect Launcher",
  system_locales: () => [...navigator.languages],
  list_versions: () => ["1.21.4", "1.21.3", "1.21.1", "1.20.6", "1.20.4", "1.20.1", "1.19.4", "1.18.2", "1.16.5", "1.12.2", "1.8.9"]
    .map((id) => ({ id, kind: "release", release_time: "" })).concat([{ id: "25w02a", kind: "snapshot", release_time: "" }]),
  self_update_mode: () => "auto",
  loader_versions: ({ kind }) => (kind === "vanilla" ? [] : kind === "fabric" ? ["0.16.14", "0.16.10", "0.15.11"] : kind === "quilt" ? ["0.27.0-beta.1", "0.26.4"]
    : kind === "neoforge" ? ["21.1.80-beta", "21.1.77", "21.1.70"] : ["47.3.0", "47.2.0"]).map((version) => ({ version, pre: /beta|alpha|-rc|-pre/.test(version) })),
  list_instances: () => structuredClone(instances),
  create_instance: ({ name, minecraft, loader, icon }) => {
    const inst = { id: name.toLowerCase().replace(/[^a-z0-9]+/g, "-"), name, minecraft, loader, memory_mb: null, java_path: null, jvm_args: [], icon: icon ?? null, created: new Date().toISOString(), last_played: null, source: null, resolution: null, playtime_secs: 0, last_session_secs: null, pinned: false, symbol_icon: icon?.startsWith("symbol:") ? icon : null, picture_icon: null };
    instances.push(inst); return inst;
  },
  update_instance: ({ instance }) => {
    // Like lib.rs: fields the launcher keeps up to date win over the UI's copy; the icon shown is remembered.
    instances = instances.map((i) => (i.id === instance.id ? { ...instance, created: i.created, last_played: i.last_played, playtime_secs: i.playtime_secs,
      last_session_secs: i.last_session_secs, source: i.source, minecraft: i.minecraft, loader: i.loader,
      symbol_icon: instance.icon?.startsWith("symbol:") ? instance.icon : i.symbol_icon,
      picture_icon: instance.icon?.startsWith("image:") ? instance.icon : i.picture_icon } : i));
  },
  delete_instance: ({ id }) => {
    if (busy(id)) throw "Quit Minecraft first: deleting it isn't possible while this instance is running or starting.";
    instances = instances.filter((i) => i.id !== id);
  },
  instance_backups: ({ id }) => {
    const list = Object.entries(backups).filter(([k]) => k.startsWith(`${id}/`)).flatMap(([, v]) => v);
    return { count: list.length, size: list.reduce((n, b) => n + b.size, 0) };
  },
  system_memory: () => 16384,
  instance_folder: ({ id }) => `/instances/${id}/minecraft`,
  set_instance_image: ({ id, pngBase64 }) => {
    const inst = instances.find((i) => i.id === id); images[id] = `data:image/png;base64,${pngBase64}`;
    inst.icon = `image:icon-${Date.now()}.png`; inst.picture_icon = inst.icon; images[`${id}|${inst.icon}`] = images[id]; return structuredClone(inst);
  },
  instance_image: ({ id, icon }) => (icon ? images[`${id}|${icon}`] : null) ?? images[id] ?? null,
  list_accounts: () => structuredClone(accounts),
  begin_sign_in: () => ({ device_code: "x", user_code: "F7QK-2MZP", verification_uri: "https://www.microsoft.com/link", expires_in: 900, interval: 5, message: null }),
  finish_sign_in: async () => { await new Promise((r) => setTimeout(r, 4000)); accounts.accounts.push({ uuid: "a2", name: "Alex", skin_url: null }); accounts.active = "a2"; return structuredClone(accounts); },
  set_active_account: ({ uuid }) => { accounts.active = uuid; return structuredClone(accounts); },
  remove_account: ({ uuid }) => { accounts.accounts = accounts.accounts.filter((a) => a.uuid !== uuid); if (accounts.active === uuid) accounts.active = accounts.accounts[0]?.uuid ?? null; return structuredClone(accounts); },
  running_instances: () => [...running],
  launch_instance: async ({ id, quickPlay, skipCheck }) => {
    if (running.has(id)) throw "This instance is already running.";
    if (starting.has(id)) throw "This instance is already starting.";
    // Mods the loader would refuse (the Quilt sandbox): the problems dialog.
    emit("launch-progress", { instance: id, stage: "mods", done: 0, total: 0 });
    await new Promise((r) => setTimeout(r, 300));
    modCheck.__check_launch({ id, skipCheck, enabled: settings.check_mods_before_launch });
    // Forge 1.20.1 needs Java 17, which the mock system doesn't have.
    if (id === "create-pack" && !javaInstalled) throw "NEEDS_JAVA:17:java-runtime-gamma:false:1.20.1";
    // Horizon with its native mod on: build first (NativeBuildDialog).
    if (horizon.__needs_build({ id })) throw `NEEDS_NATIVE_BUILD:${id}`;
    starting.add(id);
    try {
      const stages = instances.find((i) => i.id === id)?.loader.kind === "horizon" ? ["horizon", "prepare"] : ["metadata", "java", "libraries", "assets", "natives"];
      for (const s of stages) {
        for (let i = 0; i <= 10; i++) { emit("launch-progress", { instance: id, stage: s, done: i * 10, total: 100 }); await new Promise((r) => setTimeout(r, 40)); }
      }
    } finally { starting.delete(id); }
    running.add(id);
    runningSince[id] = Date.now();
    const inst = instances.find((i) => i.id === id);
    if (inst) inst.last_played = new Date().toISOString();
    emit("launch-progress", { instance: id, stage: "running", done: 0, total: 0 });
    emit("game-log", { instance: id, line: "[main/INFO]: Setting user: Steve" });
    emit("game-log", { instance: id, line: "[main/WARN]: Ambiguity between arguments [teleport, destination] and [teleport, targets]" });
    emit("game-log", { instance: id, line: "[Render thread/INFO]: Backend library: LWJGL version 3.3.3" });
    emit("game-log", { instance: id, line: "[Render thread/ERROR]: Failed to load shader pack 'missing.zip'" });
    for (let n = 0; n < 60; n++) emit("game-log", { instance: id, line: `[Server thread/INFO]: Preparing spawn area: ${Math.min(100, n * 2)}%` });
    if (quickPlay) emit("game-log", { instance: id, line: `[Perfect Launcher] Quick Play: ${quickPlay.kind} ${quickPlay.target}` });
    if (id === "survival") crashTimers[id] = setTimeout(() => {
      endSession(id);
      for (const line of ["[Render thread/ERROR]: Reported exception thrown!", "java.lang.RuntimeException: Mixin transformation of net.caffeinemc.mods.sodium.client.render.chunk.DefaultChunkRenderer failed", "\tat net.fabricmc.loader.impl.launch.knot.KnotClassDelegate.getPostMixinClassByteArray(KnotClassDelegate.java:441)"])
        emit("game-log", { instance: id, line });
      lastCrash[id] = fakeCrash();
      emit("game-exit", { instance: id, code: -1, crashed: true, crash: fakeCrash() });
    }, 4000);
  },
  ...worldHandlers,
  last_crash: ({ id }) => structuredClone(lastCrash[id] ?? null),
  analyze_last_crash: async ({ id }) => { await new Promise((r) => setTimeout(r, 400)); return id === "survival" ? (lastCrash[id] = fakeCrash()) : null; },
  crash_file: ({ id, file }) => ({
    path: `/instances/${id}/minecraft/${file}`,
    text: "---- Minecraft Crash Report ----\n// Mock crash report\n\nDescription: Unexpected error\n\njava.lang.RuntimeException: Mixin transformation failed\n\tat net.fabricmc.loader.impl.launch.knot.KnotClassDelegate.getPostMixinClassByteArray(KnotClassDelegate.java:441)\n",
  }),
  content_versions: async (args) => {
    // The create-pack instance's pack has its own fixed versions (see packVersions).
    if (args.kind === "modpack" && args.refs[0]?.id === "542763") { await new Promise((r) => setTimeout(r, 400)); return { versions: structuredClone(packVersions), notices: [] }; }
    return browse.content_versions(args);
  },
  content_versions_page: async (args) => {
    const q = args.query;
    if (q.kind === "modpack" && q.refs[0]?.id === "542763") {
      await new Promise((r) => setTimeout(r, 300));
      const all = packVersions.filter((f) => !q.minecraft || f.game_versions.includes(q.minecraft));
      return { versions: structuredClone(all.slice(q.page * q.per_page, (q.page + 1) * q.per_page)), page: q.page, per_page: q.per_page, total: all.length, total_exact: true,
        has_more: (q.page + 1) * q.per_page < all.length, notices: [], game_versions: [...new Set(packVersions.flatMap((f) => f.game_versions))], loaders: [], options_complete: true };
    }
    return browse.content_versions_page(args);
  },
  list_content: ({ id }) => ({ items: structuredClone(content[id] ?? []), local: structuredClone(localFiles[id] ?? []), pending: structuredClone(mockPending[id] ?? []) }),
  check_updates: async ({ id }) => { await new Promise((r) => setTimeout(r, 600)); return { updates: pendingUpdates(id), notices: [] }; },
  update_content: async ({ id, source, project }) => { contentUnlocked(id);
    await new Promise((r) => setTimeout(r, 1000));
    const updated = pendingUpdates(id).filter((u) => !project || (u.source === source && u.project_id === project));
    const pack = packSet(id);
    for (const u of updated) { const c = content[id].find((c) => c.source === u.source && c.project_id === u.project_id && !pack.has(c.path)); c.version_id = "v2"; c.version_name = u.latest; }
    return { updated, notices: [], manual: [] };
  },
  set_content_locked: ({ id, source, project, locked }) => {
    // Like Manifest::set_locked: beside a pack's file, only the person's own copy.
    const same = (content[id] ?? []).filter((c) => c.source === source && c.project_id === project);
    const ownOnly = same.some((c) => c.over_pack);
    for (const c of same) if (!ownOnly || c.over_pack) c.locked = locked;
  },
  install_content: async ({ id, source, project, title, kind, version, others }) => { contentUnlocked(id);
    // Replace this project (as this kind, like Manifest::find_installed: a data pack never
    // replaces the same project's mod), and the same project from the other platform.
    const sameKind = (c: any) => c.kind === kind || (kind !== "datapack" && c.kind !== "datapack");
    const gone = [{ source, id: project }, ...(others ?? [])];
    const hit = (c: any) => sameKind(c) && gone.some((g) => g.source === c.source && g.id === c.project_id);
    // The modpack's own files stay (disabled); the version picked becomes the person's own beside them (`over_pack`).
    const pack = new Set((content[id] ?? []).filter((c) => packSet(id).has(c.path)));
    const theirs = [...pack].find((c) => hit(c) && c.source === source && c.project_id === project);
    if (theirs && version && theirs.version_id === version) throw `That's the version of ${title} the modpack already has.`;
    await new Promise((r) => setTimeout(r, 1200));
    const before = (content[id] ?? []).find((c) => hit(c) && !pack.has(c));
    for (const c of pack) if (hit(c) && !c.path.endsWith(".disabled")) c.path += ".disabled";
    content[id] = (content[id] ?? []).filter((c) => !hit(c) || pack.has(c));
    const folder = ({ mod: "mods", resourcepack: "resourcepacks", shader: "shaderpacks", datapack: "datapacks" } as Record<string, string>)[kind] ?? "mods";
    content[id].push({ source, project_id: project, version_id: version ?? "v", version_name: version ?? "latest", title, kind,
      path: `${folder}/${project}-${version ?? "latest"}.${kind === "mod" ? "jar" : "zip"}`, dependency: false, locked: !!before?.locked, requires: [],
      ...(theirs || before?.over_pack ? { over_pack: true } : {}) });
    return [];
  },
  content_deps: ({ id }) => {
    const items = content[id] ?? [];
    const required_by: Record<string, string[]> = {};
    for (const i of items) { const by = items.filter((o) => needs(o, i)).map((o) => o.title); if (by.length) required_by[i.path] = by; }
    const pack = packSet(id);
    return { required_by, orphans: structuredClone(orphans(items).filter((o) => !pack.has(o.path))) };
  },
  content_orphans: ({ id, source, requires }) => { const pack = packSet(id); return structuredClone(orphansOf(content[id] ?? [], source, requires).filter((o) => !pack.has(o.path))); },
  remove_content_files: ({ id, paths }) => { contentUnlocked(id); removeGuard(id, paths);
    content[id] = (content[id] ?? []).filter((c) => !paths.includes(c.path));
    localFiles[id] = (localFiles[id] ?? []).filter((f) => !paths.includes(f.path));
  },
  identify_content: async ({ id }) => {
    await new Promise((r) => setTimeout(r, 500));
    // Mock: "my-tweaks" is unknown; anything with "sodium" in its name would be Sodium.
    const found = (localFiles[id] ?? []).filter((f) => /sodium|lithium/i.test(f.name));
    const items = found.map((f) => ({ source: "modrinth", project_id: /sodium/i.test(f.name) ? "AANobbMI" : "gvQqBUqZ", version_id: "v", version_name: "identified",
      title: /sodium/i.test(f.name) ? "Sodium" : "Lithium", kind: f.kind, path: f.path, dependency: false, locked: false, requires: [] }));
    localFiles[id] = (localFiles[id] ?? []).filter((f) => !found.includes(f));
    (content[id] ??= []).push(...items);
    return { items: structuredClone(items), notices: [] };
  },
  classify_dropped: ({ paths }) => paths.map((path: string) => {
    const name = path.split("/").pop()!;
    const kind = /\.mrpack$/i.test(name) ? "modpack" : /\.jar$/i.test(name) ? "mod" : /shader/i.test(name) ? "shader" : /datapack|dp/i.test(name) ? "datapack" : /pack/i.test(name) ? "resourcepack" : null;
    return { path, name, kind, could_be: kind ? [] : ["mod", "resourcepack", "shader", "datapack"] };
  }),
  add_content_files: ({ id, files }) => {
    contentUnlocked(id);
    const folder: Record<string, string> = { mod: "mods", resourcepack: "resourcepacks", shader: "shaderpacks", datapack: "datapacks" };
    const added: string[] = [], problems: string[] = [];
    for (const f of files) {
      const name = f.path.split("/").pop();
      const path = `${folder[f.kind]}/${name}`;
      if ((localFiles[id] ?? []).some((x) => x.path === path) || (content[id] ?? []).some((x) => x.path === path)) { problems.push(`${name} is already in ${folder[f.kind]}.`); continue; }
      (localFiles[id] ??= []).push({ name, kind: f.kind, path });
      added.push(path);
    }
    return { added, problems };
  },
  update_counts: async () => {
    await new Promise((r) => setTimeout(r, 800));
    return Object.fromEntries(Object.keys(content).map((id) => [id, pendingUpdates(id).length]).filter(([, n]) => n));
  },
  previous_log: ({ id }) => id === "vanilla" ? "[12:00:01] [main/INFO]: Loading Minecraft 1.21.4 with Fabric Loader 0.16.14\n[12:00:03] [Render thread/WARN]: Missing sound for event: minecraft:item.goat_horn.play\n[12:00:09] [Render thread/ERROR]: Failed to load texture\n[12:41:52] [Render thread/INFO]: Stopping!" : null,
  logs_folder: ({ id }) => `/instances/${id}/minecraft/logs`,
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
  pack_content: async ({ id }) => ({ paths: packPaths(id), recorded: !!packFiles[id] }),
  update_pack: async ({ id, version }) => { contentUnlocked(id);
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
  set_content_enabled: ({ id, path, enabled }) => { contentUnlocked(id);
    const np = enabled ? path.replace(/\.disabled$/, "") : `${path}.disabled`;
    const item = (content[id] ?? []).find((c) => c.path === path);
    for (const c of content[id] ?? []) if (c.path === path) c.path = np;
    // Like Manifest::set_enabled: turning on one of a pair (the pack's file, the person's version) turns the other off.
    if (enabled && item?.project_id) for (const o of content[id]) {
      if (o !== item && o.source === item.source && o.project_id === item.project_id && o.kind === item.kind && !o.path.endsWith(".disabled")) o.path += ".disabled";
    }
    for (const f of localFiles[id] ?? []) if (f.path === path) { f.path = np; f.name = np.split("/").pop()!; }
    return np;
  },
  remove_content_file: ({ id, path }) => { contentUnlocked(id); removeGuard(id, [path]);
    content[id] = (content[id] ?? []).filter((c) => c.path !== path);
    localFiles[id] = (localFiles[id] ?? []).filter((f) => f.path !== path);
  },
  content_icons: ({ id }) => Object.fromEntries((content[id] ?? []).filter((c) => c.project_id).map((c) => [c.path, `https://picsum.photos/seed/${c.project_id}/64`])),
  remove_content: ({ id, source, project }) => { contentUnlocked(id);
    // Like Content::remove: the person's own copy; the modpack's file can't be removed.
    const pack = packSet(id);
    const same = (c: any) => c.source === source && c.project_id === project;
    const own = (content[id] ?? []).find((c) => same(c) && !pack.has(c.path));
    if (!own && (content[id] ?? []).some(same)) removeGuard(id, (content[id] ?? []).filter(same).map((c) => c.path));
    content[id] = (content[id] ?? []).filter((c) => c !== own);
  },
  // Fake pack bytes: a recognisable header, then filler, so P2P can be tried between two tabs.
  retarget_plan: async ({ id, minecraft, loader }) => { await new Promise((r) => setTimeout(r, 900)); return retargetPlan(id, minecraft, loader); },
  retarget_apply: async ({ id, minecraft, loader, options }) => {
    const plan = retargetPlan(id, minecraft, loader);
    const src = instances.find((i) => i.id === id);
    const step = async (stage: string, total: number) => {
      for (let d = 0; d <= total; d++) { emit("retarget-progress", { instance: id, stage, done: d, total }); await new Promise((r) => setTimeout(r, total ? 250 : 400)); }
    };
    let inst = src;
    if (options.copy) {
      await step("copy", 0);
      inst = { ...structuredClone(src), id: `${src.id}-${Date.now()}`, name: `${src.name} (${targetLabel(minecraft, loader.kind)})`, last_played: null };
      instances.push(inst);
      content[inst.id] = structuredClone(content[id] ?? []);
      localFiles[inst.id] = structuredClone(localFiles[id] ?? []);
    }
    await step("check", 0);
    const ups = plan.items.filter((p) => p.action === "update");
    await step("update", ups.length);
    const gone = plan.items.filter((p) => p.action === "disable");
    await step("disable", gone.length);
    await step("save", 0);
    for (const p of ups) { const c = (content[inst.id] ?? []).find((c) => c.project_id === p.project_id); if (c) { c.version_id = p.to_version_id; c.version_name = p.to_version; } }
    for (const p of gone) {
      if (options.remove_incompatible) content[inst.id] = (content[inst.id] ?? []).filter((c) => c.project_id !== p.project_id);
      else for (const c of content[inst.id] ?? []) if (c.project_id === p.project_id && !c.path.endsWith(".disabled")) c.path += ".disabled";
    }
    Object.assign(inst, { minecraft, loader: { ...loader, version: loader.kind === "vanilla" ? null : loader.version }, source: null });
    const cf = ups.find((p) => p.source === "curseforge");
    return {
      instance: structuredClone(inst), updated: ups.map((p) => ({ title: p.title, from: p.current, to: p.to_version })),
      kept: plan.items.filter((p) => p.action === "keep").length,
      disabled: options.remove_incompatible ? [] : gone.map((p) => p.title), removed: options.remove_incompatible ? gone.map((p) => p.title) : [],
      unknown: plan.items.filter((p) => p.action === "unknown").length,
      failed: ups.length > 2 ? [{ title: ups[ups.length - 1].title, error: "Network problem while contacting cdn.modrinth.com: connection reset" }] : [],
      manual: cf ? [{ name: cf.title, url: "https://www.curseforge.com/projects/238222" }] : [],
      notices: plan.warnings.filter((w) => !w.startsWith("This instance came from a modpack")),
    };
  },
  duplicate_instance: ({ id }) => {
    const src = instances.find((i) => i.id === id);
    const inst = { ...structuredClone(src), id: `${src.id}-copy-${Date.now()}`, name: `${src.name} (copy)`, last_played: null, created: new Date().toISOString() };
    instances.push(inst);
    content[inst.id] = structuredClone(content[id] ?? []);
    localFiles[inst.id] = structuredClone(localFiles[id] ?? []);
    return structuredClone(inst);
  },
  take_launch_requests: () => {
    // Try a shortcut in the browser with ?launch=<instance id>.
    const id = new URLSearchParams(location.search).get("launch");
    if (id) history.replaceState(null, "", location.pathname);
    return id ? [id] : [];
  },
  shortcut_options: () => ({ destinations: [{ id: "applications", label: "Applications folder" }, { id: "desktop", label: "Desktop" }], icon_size: 1024 }),
  create_shortcut: ({ id, destination }) => {
    const name = instances.find((i) => i.id === id)?.name;
    if (!name) throw "That instance no longer exists.";
    return destination === "desktop" ? `~/Desktop/${name}.app` : `~/Applications/${name}.app`;
  },
  reveal_shortcut: () => {},
  ...sourceHandlers({ instances, content }),
  ...sharingHandlers({ instances, content, emit }),
  ...modCheck,
  ...inboxHandlers(emit),
  ...horizon,
  ...toolHandlers(emit),
  ...skinHandlers(
    (uuid) => accounts.accounts.find((a) => a.uuid === uuid)?.name ?? "Player",
    (uuid, url) => { const a = accounts.accounts.find((a) => a.uuid === uuid); if (a) a.skin_url = url; },
  ),
  stop_instance: ({ id, force }) => {
    if (!running.has(id)) throw "The game isn't running.";
    clearTimeout(crashTimers[id]);
    // "neo" pretends to hang: only a forced stop ends it.
    if (id === "neo" && !force) return;
    endSession(id);
    emit("game-exit", { instance: id, code: 0, crashed: false, crash: null });
  },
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

/** Mock of tauri-plugin-updater: always offers a newer version so the update UI can be seen. */
export const mockUpdate = {
  version: "1.0.1",
  date: new Date(now - 86400e3).toISOString(),
  body: "## What's new\n- Shortcuts that play an instance through Perfect Launcher\n- Perfect Launcher updates itself\n\n## Fixes\n- Faster library loading",
  async download(onProgress: (done: number, total: number) => void) {
    const total = 18e6;
    for (let d = 0; d <= total; d += 1.5e6) { onProgress(Math.min(d, total), total); await new Promise((r) => setTimeout(r, 120)); }
  },
};
