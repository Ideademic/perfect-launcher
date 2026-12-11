// Mock of Horizon (see mock.ts): builds (one only downloaded, no longer offered), a Horizon instance's
// status, and the native mod build prompt (prerequisites, consent, progress).
/* eslint-disable @typescript-eslint/no-explicit-any */
import type { HorizonBuild, HorizonStatus } from "./api";

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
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
  { source: "horizon", project_id: "minimap", version_id: "minimap-0.4.0", version_name: "0.4.0", title: "Minimap (native)", kind: "mod", path: "horizon-mods/minimap.hmod", dependency: false, locked: false, requires: [] },
  { source: "horizon", project_id: "alvorada", version_id: "alvorada-1.6.3", version_name: "1.6.3", title: "Alvorada", kind: "shader", path: "shaderpacks/alvorada-1.6.3.hshader", dependency: false, locked: false, requires: [] },
  { source: "horizon", project_id: "gleaming_ores", version_id: "gleaming_ores-1.0.0", version_name: "1.0.0", title: "Gleaming Ores", kind: "resourcepack", path: "resourcepacks/gleaming_ores-1.0.0.zip", dependency: false, locked: false, requires: [] },
  { source: "modrinth", project_id: "faithful", version_id: "v2", version_name: "1.0+26.3", title: "Faithful 32x", kind: "resourcepack", path: "resourcepacks/Faithful 32x.zip", dependency: false, locked: false, requires: [] },
];

export function horizonHandlers(ctx: { instances: () => any[]; content: Record<string, any[]>; emit: (e: string, p: unknown) => void }): Record<string, (a: any) => unknown> {
  let consented = false;
  const built = new Set<string>();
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
        mods, built: mods.length > 0 && built.has(build), refusal: null, consented,
        prerequisites: { ok: true, missing: [], advice: "", action: null, sandboxed: false },
        disk: built.size ? 1.7e9 : 0,
      },
    };
  };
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
    native_build: async ({ id }) => {
      if (!consented) throw "NEEDS_NATIVE_CONSENT";
      const build = ctx.instances().find((i) => i.id === id).loader.version;
      for (let i = 0; i <= 20; i++) { ctx.emit("launch-progress", { instance: id, stage: "native", done: i, total: 20 }); await wait(150); }
      built.add(build);
    },
    /** For launch_instance: a Horizon instance with native mods turned on needs its build first. */
    __needs_build: ({ id }) => {
      const inst = ctx.instances().find((i) => i.id === id);
      return inst?.loader.kind === "horizon" && nativeOn(id).length > 0 && !built.has(inst.loader.version);
    },
  };
}
