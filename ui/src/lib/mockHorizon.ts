// Mock of Horizon (see mock.ts): builds (one only downloaded, no longer offered), a Horizon instance's
// status, and the native mod build prompt (prerequisites, consent, progress).
/* eslint-disable @typescript-eslint/no-explicit-any */
import type { HorizonBuild, HorizonStatus, HorizonStorage, RustNeed } from "./api";

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
const label_has_mb = (label: string) => / MB$/.test(label);
const BUILDS: HorizonBuild[] = [
  { id: "nightly-2026-12-09-4c1e2aa", title: "Nightly 2026-12-09 · 4c1e2aa", date: "2026-12-09", downloaded: false, online: true },
  { id: "nightly-2026-11-22-f1bb66f", title: "Nightly 2026-11-22 · f1bb66f", date: "2026-11-22", downloaded: true, online: true },
  { id: "nightly-2026-10-30-9a02d71", title: "Nightly 2026-10-30 · 9a02d71", date: "2026-10-30", downloaded: true, online: false },
];

export const horizonInstance = (now: number) => ({
  id: "horizon", name: "Horizon 26.3", minecraft: "26.3", loader: { kind: "horizon", version: "nightly-2026-11-22-f1bb66f" }, memory_mb: null, java_path: null, jvm_args: [],
  icon: "symbol:cookie9:#7a5af5:sunny", created: new Date(now - 86400e3 * 6).toISOString(), last_played: new Date(now - 86400e3).toISOString(), source: null, resolution: null,
  playtime_secs: 2 * 3600, last_session_secs: 1800, pinned: false, symbol_icon: "symbol:cookie9:#7a5af5:sunny", picture_icon: null,
});
/** Its content: a content mod, a native mod, a Horizon shader, a Horizon resource pack and a Java one. */
export const horizonContent = [
  { source: "horizon", project_id: "day_counter", version_id: "day_counter-1.0.0", version_name: "1.0.0", title: "Day Counter", kind: "mod", path: "horizon-mods/day_counter.hmod", dependency: false, locked: false, requires: [] },
  { source: "horizon", project_id: "minimap", version_id: "minimap-0.4.0", version_name: "0.4.0", title: "Minimap (native)", kind: "mod", path: "horizon-native-mods/minimap.hmod", dependency: false, locked: false, requires: [] },
  { source: "horizon", project_id: "alvorada", version_id: "alvorada-1.6.3", version_name: "1.6.3", title: "Alvorada", kind: "shader", path: "shaderpacks/alvorada-1.6.3.hshader", dependency: false, locked: false, requires: [] },
  { source: "horizon", project_id: "gleaming_ores", version_id: "gleaming_ores-1.0.0", version_name: "1.0.0", title: "Gleaming Ores", kind: "resourcepack", path: "resourcepacks/gleaming_ores-1.0.0.zip", dependency: false, locked: false, requires: [] },
  { source: "modrinth", project_id: "faithful", version_id: "v2", version_name: "1.0+26.3", title: "Faithful 32x", kind: "resourcepack", path: "resourcepacks/Faithful 32x.zip", dependency: false, locked: false, requires: [] },
];

export function horizonHandlers(ctx: { instances: () => any[]; content: Record<string, any[]>; emit: (e: string, p: unknown) => void }): Record<string, (a: any) => unknown> {
  let consented = false;
  let tools = false;
  let rustConsented = false;
  // What a Mac with Homebrew's newer Rust is asked before the first build.
  const rustNeed: RustNeed = { version: "1.99.1", target: "aarch64-apple-darwin", download_bytes: 146_893_695, disk_bytes: 464_816_517, mingw: false,
    found: [{ version: "1.100.1", origin: "homebrew", path: "/opt/homebrew/Cellar/rust/1.100.1" }] };
  const storage = (): HorizonStorage => {
    const s = tools ? { tool: 64_463_270, rust: 608_425_995, caches: 316_597_423, builds: built.size * 246_427_665 } : { tool: 0, rust: 0, caches: 0, builds: 0 };
    return { ...s, rust_version: tools ? "1.99.1" : null, rust_from: null, total: s.tool + s.rust + s.caches + s.builds };
  };
  const built = new Map<string, number>();
  const building = new Set<string>();
  const stopped = new Set<string>();
  const nativeOn = (id: string) => (ctx.content[id] ?? []).filter((c) => c.project_id === "minimap" && !c.path.endsWith(".disabled"));
  const status = (id: string): HorizonStatus => {
    const inst = ctx.instances().find((i) => i.id === id);
    if (!inst || inst.loader.kind !== "horizon") throw "This isn't a Horizon instance.";
    const build = inst.loader.version as string;
    const mods = nativeOn(id).map((c) => ({ id: c.project_id, title: c.title, path: c.path, horizon: "f1bb66f", mixins: "2b81c0e", sha256: "ab".repeat(32) }));
    return {
      build, title: BUILDS.find((b) => b.id === build)?.title ?? build, downloaded: true,
      newer: BUILDS[0].id !== build ? BUILDS[0] : null,
      native: {
        mods, built: mods.length > 0 && built.has(build), left_out: [], consented,
        prerequisites: { ok: true, missing: [], advice: "", action: null, sandboxed: false },
        disk: storage().total, estimate_secs: tools ? 30 : 120, last_secs: built.get(build) ?? null,
        tools, rust: tools, building: building.has(id),
      },
    };
  };
  // The steps of a real first build (macro_keys on Nightly 2026-11-22), as Horizon's build tools say them.
  const steps: [string, string, number][] = [
    ["tools", "Getting Horizon's build tools", 0.02], ["tools", "Checking 1 mod", 0.04],
    ["tools", "Getting the mod tools for the Nov 22 update: 0 of 66 MB", 0.45], ["tools", "Getting the mod tools for the Nov 22 update: 33 of 66 MB", 0.55],
    ["tools", "Getting the mod tools for the Nov 22 update: 65 of 66 MB", 0.65], ["rust", "Downloading Rust 1.99.1 (once): 0%", 0.05],
    ["rust", "Downloading Rust 1.99.1 (once): 100%", 0.45], ["compile", "Compiling minimap (1 of 1)", 0.65], ["install", "Installing the build", 0.96],
    ["done", "Your mods are built (took 24 s).", 1],
  ];
  return {
    horizon_builds: async () => { await wait(400); return { minecraft: "26.3", builds: structuredClone(BUILDS), platform_supported: true, notices: [] }; },
    horizon_status: async ({ id }) => { await wait(200); return status(id); },
    horizon_set_build: ({ id, build }) => {
      const inst = ctx.instances().find((i) => i.id === id);
      inst.loader = { kind: "horizon", version: build };
      return structuredClone(inst);
    },
    native_consent: ({ yes }) => { consented = yes; },
    install_build_tools: () => {},
    native_build: async ({ id, force }) => {
      const build = ctx.instances().find((i) => i.id === id).loader.version;
      if (built.has(build) && !force) return { key: "k", base: build, tag: "native-f1bb66f-b7f1a99a4755", mods: ["minimap"], left_out: [], secs: built.get(build), tool: "0.2.109", built: new Date().toISOString() };
      if (!consented) throw "NEEDS_NATIVE_CONSENT";
      if (!tools && !rustConsented) throw `NEEDS_RUST:${JSON.stringify(rustNeed)}`;
      building.add(id);
      stopped.delete(id);
      try {
        for (const [step, label, fraction] of tools ? steps.filter(([s, l]) => s !== "rust" && !label_has_mb(l)) : steps) {
          if (stopped.has(id)) throw "The build was stopped.";
          ctx.emit("native-progress", { instance: id, step, label, fraction });
          ctx.emit("launch-progress", { instance: id, stage: "native", done: Math.round(fraction * 1000), total: 1000 });
          ctx.emit("game-log", { instance: id, line: `[Native build] ${label}` });
          await wait(tools ? 300 : 700);
        }
      } finally { building.delete(id); ctx.emit("launch-progress", { instance: id, stage: "native-done", done: 0, total: 0 }); }
      tools = true;
      built.set(build, 24);
      return { key: "k", base: build, tag: "native-f1bb66f-b7f1a99a4755", mods: ["minimap"], left_out: [], secs: 24, tool: "0.2.109", built: new Date().toISOString() };
    },
    native_stop: ({ id }) => { stopped.add(id); },
    rust_consent: ({ yes }) => { rustConsented = yes; },
    horizon_storage: async () => { await wait(150); return storage(); },
    horizon_storage_remove: async () => {
      if (building.size) throw "Wait for the native build to finish (or stop it) before removing Horizon's build tools.";
      await wait(600);
      tools = false; rustConsented = false; built.clear();
      return storage();
    },
    /** For launch_instance: a Horizon instance with native mods turned on needs its build first. */
    __needs_build: ({ id }) => {
      const inst = ctx.instances().find((i) => i.id === id);
      return inst?.loader.kind === "horizon" && nativeOn(id).length > 0 && !built.has(inst.loader.version);
    },
  };
}
