// Browser-only stand-in for the Rust backend, for UI development and screenshots.
type Cb = (p: unknown) => void;
const listeners = new Map<string, Set<Cb>>();
const emit = (ev: string, p: unknown) => listeners.get(ev)?.forEach((cb) => cb(p));

let settings = {
  accent: "#3d7a4f", scheme: "auto", memory_mb: 4096, concurrency: 24, show_snapshots: false,
  close_on_launch: false, java_path: null, jvm_args: [], resolution: null, client_id: null, curseforge_key: null,
};
const now = Date.now();
let instances: any[] = [
  { id: "survival", name: "Survival", minecraft: "1.21.4", loader: { kind: "fabric", version: "0.16.14" }, memory_mb: null, java_path: null, jvm_args: [], icon: null, created: null, last_played: new Date(now - 3600e3).toISOString(), source: null },
  { id: "create-pack", name: "Create: Above and Beyond", minecraft: "1.20.1", loader: { kind: "forge", version: "47.3.0" }, memory_mb: 6144, java_path: null, jvm_args: [], icon: null, created: null, last_played: new Date(now - 86400e3 * 3).toISOString(), source: "curseforge:542763" },
  { id: "vanilla", name: "Vanilla 1.21.4", minecraft: "1.21.4", loader: { kind: "vanilla", version: null }, memory_mb: null, java_path: null, jvm_args: [], icon: null, created: null, last_played: null, source: null },
  { id: "neo", name: "NeoForge playground", minecraft: "1.21.1", loader: { kind: "neoforge", version: "21.1.77" }, memory_mb: null, java_path: null, jvm_args: [], icon: null, created: null, last_played: null, source: "modrinth:abc" },
];
let accounts = { active: "a1", accounts: [{ uuid: "a1", name: "Steve", skin_url: null }] };
const running = new Set<string>();

const handlers: Record<string, (a: any) => unknown> = {
  get_settings: () => structuredClone(settings),
  set_settings: ({ settings: s }) => { settings = s; },
  data_dir: () => "~/Library/Application Support/Perfect Launcher",
  list_versions: () => ["1.21.4", "1.21.3", "1.21.1", "1.20.6", "1.20.4", "1.20.1", "1.19.4", "1.18.2", "1.16.5", "1.12.2", "1.8.9"]
    .map((id) => ({ id, kind: "release", release_time: "" })).concat([{ id: "25w02a", kind: "snapshot", release_time: "" }]),
  loader_versions: ({ kind }) => kind === "vanilla" ? [] : kind === "fabric" ? ["0.16.14", "0.16.10", "0.15.11"] : kind === "neoforge" ? ["21.1.77", "21.1.70"] : ["47.3.0", "47.2.0"],
  list_instances: () => structuredClone(instances),
  create_instance: ({ name, minecraft, loader }) => {
    const inst = { id: name.toLowerCase().replace(/[^a-z0-9]+/g, "-"), name, minecraft, loader, memory_mb: null, java_path: null, jvm_args: [], icon: null, created: new Date().toISOString(), last_played: null, source: null };
    instances.push(inst); return inst;
  },
  update_instance: ({ instance }) => { instances = instances.map((i) => (i.id === instance.id ? instance : i)); },
  delete_instance: ({ id }) => { instances = instances.filter((i) => i.id !== id); },
  instance_folder: ({ id }) => `/instances/${id}/minecraft`,
  list_accounts: () => structuredClone(accounts),
  begin_sign_in: () => ({ device_code: "x", user_code: "F7QK-2MZP", verification_uri: "https://www.microsoft.com/link", expires_in: 900, interval: 5, message: null }),
  finish_sign_in: async () => { await new Promise((r) => setTimeout(r, 4000)); accounts.accounts.push({ uuid: "a2", name: "Alex", skin_url: null }); accounts.active = "a2"; return structuredClone(accounts); },
  set_active_account: ({ uuid }) => { accounts.active = uuid; return structuredClone(accounts); },
  remove_account: ({ uuid }) => { accounts.accounts = accounts.accounts.filter((a) => a.uuid !== uuid); if (accounts.active === uuid) accounts.active = accounts.accounts[0]?.uuid ?? null; return structuredClone(accounts); },
  running_instances: () => [...running],
  launch_instance: async ({ id }) => {
    const stages = ["metadata", "java", "libraries", "assets", "natives"];
    for (const s of stages) {
      for (let i = 0; i <= 10; i++) { emit("launch-progress", { instance: id, stage: s, done: i * 10, total: 100 }); await new Promise((r) => setTimeout(r, 40)); }
    }
    running.add(id);
    emit("launch-progress", { instance: id, stage: "running", done: 0, total: 0 });
    emit("game-log", { instance: id, line: "[main/INFO]: Setting user: Steve" });
    emit("game-log", { instance: id, line: "[Render thread/INFO]: Backend library: LWJGL version 3.3.3" });
  },
  stop_instance: ({ id }) => { running.delete(id); emit("game-exit", { instance: id, code: 0, crashed: false }); },
};

export const mock = {
  async invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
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
