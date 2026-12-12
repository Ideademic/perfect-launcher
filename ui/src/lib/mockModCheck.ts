// Browser mock of the pre-launch mod check (launcher_core::content::modcheck): the "Quilt sandbox" instance has
// Sodium twice (one copy added by hand), Sodium and Iris without Fabric API, a minimap made for Minecraft 1.20 that
// also needs a library no source has, and a warning (Mod Menu works better with Cloth Config). Its problems follow
// the mock's content: installing Fabric API or turning files off fixes them, so the dialog's re-check can be seen.
/* eslint-disable @typescript-eslint/no-explicit-any */
import type { FoundMod, ModProblem, ModReport } from "./api";

export const MOD_CHECK_INSTANCE = "quilt";

export const quiltContent = [
  { source: "modrinth", project_id: "AANobbMI", version_id: "v2", version_name: "mc1.21.1-0.6.0", title: "Sodium", kind: "mod", path: "mods/sodium-fabric-0.6.0.jar", dependency: false, locked: false, requires: ["P7dR8mSH"] },
  { source: "modrinth", project_id: "YL57xq9U", version_id: "v2", version_name: "1.8.1", title: "Iris Shaders", kind: "mod", path: "mods/iris-1.8.1.jar", dependency: false, locked: false, requires: ["P7dR8mSH", "AANobbMI"] },
  { source: "modrinth", project_id: "mOgUt4GM", version_id: "v2", version_name: "11.0.3", title: "Mod Menu", kind: "mod", path: "mods/modmenu-11.0.3.jar", dependency: false, locked: false, requires: [] },
];
export const quiltLocal = [
  { name: "sodium-fabric-0.5.11.jar", kind: "mod", path: "mods/sodium-fabric-0.5.11.jar" },
  { name: "old-minimap-1.20.1.jar", kind: "mod", path: "mods/old-minimap-1.20.1.jar" },
];

const KNOWN: Record<string, FoundMod> = {
  "fabric-api": { id: "fabric-api", source: "modrinth", project_id: "P7dR8mSH", title: "Fabric API", icon: null },
  "cloth-config": { id: "cloth-config", source: "modrinth", project_id: "9s6osm5g", title: "Cloth Config API", icon: null },
};

const dismissed = new Set<string>();

const problem = (p: Partial<ModProblem> & Pick<ModProblem, "severity" | "kind" | "mod_id" | "mod_name" | "file" | "key">): ModProblem =>
  ({ other_id: null, other_name: null, other_files: [], want: null, have: null, suggest: null, ...p });

/** The problems of the mock instance, from what's enabled in its content now. */
export function mockModReport(items: any[], local: any[]): ModReport {
  const on = (path: string) => [...items, ...local].some((c) => c.path === path);
  const has = (project: string) => items.some((c) => c.project_id === project && !c.path.endsWith(".disabled"));
  const out: ModProblem[] = [];
  if (on("mods/sodium-fabric-0.6.0.jar") && on("mods/sodium-fabric-0.5.11.jar")) {
    out.push(problem({ severity: "error", kind: "duplicate", mod_id: "sodium", mod_name: "Sodium", file: "mods/sodium-fabric-0.5.11.jar",
      other_files: ["mods/sodium-fabric-0.6.0.jar"], want: "0.6.0", have: "0.5.11", key: "duplicate:sodium" }));
  }
  const api = { source: "modrinth" as const, project_id: "P7dR8mSH", title: "Fabric API" };
  for (const [file, id, name] of [["mods/sodium-fabric-0.6.0.jar", "sodium", "Sodium"], ["mods/iris-1.8.1.jar", "iris", "Iris"]] as const) {
    if (on(file) && !has("P7dR8mSH")) {
      out.push(problem({ severity: "error", kind: "missing", mod_id: id, mod_name: name, file, other_id: "fabric-api", other_name: "Fabric API", want: "any", suggest: api, key: `missing:${id}:P7dR8mSH` }));
    }
  }
  if (on("mods/old-minimap-1.20.1.jar")) {
    out.push(problem({ severity: "error", kind: "minecraft", mod_id: "oldminimap", mod_name: "Old Minimap", file: "mods/old-minimap-1.20.1.jar", other_id: "minecraft",
      other_name: "Minecraft", want: "1.20.x", have: "1.21.1", key: "minecraft:oldminimap:minecraft:1.21.1" }));
    out.push(problem({ severity: "error", kind: "missing", mod_id: "oldminimap", mod_name: "Old Minimap", file: "mods/old-minimap-1.20.1.jar", other_id: "minimap_core",
      want: ">=2.0", key: "missing:oldminimap:minimap_core" }));
  }
  if (on("mods/modmenu-11.0.3.jar") && !has("9s6osm5g")) {
    out.push(problem({ severity: "warning", kind: "recommends", mod_id: "modmenu", mod_name: "Mod Menu", file: "mods/modmenu-11.0.3.jar", other_id: "cloth-config",
      other_name: "Cloth Config API", want: "any", suggest: { source: "modrinth", project_id: "9s6osm5g", title: "Cloth Config API" }, key: "recommends:modmenu:cloth-config" }));
  }
  const keys = out.filter((p) => p.severity === "error").map((p) => p.key).sort();
  return { problems: out, set_key: keys.length ? keys.join("|") : "", checked: [...items, ...local].filter((c) => c.path.endsWith(".jar")).length };
}

export function modCheckHandlers(ctx: { content: Record<string, any[]>; localFiles: Record<string, any[]> }): Record<string, (a: any) => unknown> {
  const report = (id: string) => mockModReport(ctx.content[id] ?? [], ctx.localFiles[id] ?? []);
  return {
    mod_problems: async ({ id }) => {
      await new Promise((r) => setTimeout(r, 350));
      const r = report(id);
      return { ...r, dismissed: dismissed.has(`${id}|${r.set_key}`) };
    },
    dismiss_mod_problems: ({ id, key }) => { dismissed.add(`${id}|${key}`); },
    find_missing_mods: async ({ ids }) => {
      await new Promise((r) => setTimeout(r, 300));
      return (ids as string[]).filter((i) => KNOWN[i]).map((i) => ({ ...KNOWN[i], id: i }));
    },
    /** Used by the mock launch: throws MOD_PROBLEMS like launch_instance. */
    __check_launch: ({ id, skipCheck, enabled }) => {
      if (skipCheck || !enabled) return;
      const r = report(id);
      if (r.problems.some((p) => p.severity === "error") && !dismissed.has(`${id}|${r.set_key}`)) throw `MOD_PROBLEMS:${JSON.stringify(r)}`;
    },
  };
}
