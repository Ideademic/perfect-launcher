// Helpers for Browse (no UI state): what a "new instance with this" should be, a hit's refs and source tabs,
// and the Minecraft version list. Used by the launcher and by Perfect Source Tool's preview.
import { api, JAVA_LOADERS, type FileRef, type Hit, type Kind, type LoaderKind, type ProjectRef, type VersionItem } from "./api";

/** The project on every source it's on: its own entry first, then `others`. */
export const refsOf = (h: Pick<Hit, "source" | "id" | "others">): ProjectRef[] => [{ source: h.source, id: h.id }, ...h.others.map((o) => ({ source: o.source, id: o.id }))];

/** A project page's source tabs: one ref per source, highest priority (lowest `rank`) first, which is the tab
 *  shown first. Tabs show when there are two or more. */
export function sourceTabs(h: Pick<Hit, "source" | "id" | "others">, rank: (source: string) => number): ProjectRef[] {
  const seen = new Set<string>();
  return refsOf(h).filter((r) => !seen.has(r.source) && seen.add(r.source))
    .map((r, i) => ({ r, i })).sort((a, b) => rank(a.r.source) - rank(b.r.source) || a.i - b.i).map((x) => x.r);
}

let versionList: Promise<VersionItem[]> | null = null;
/** Minecraft versions, newest first (fetched once). */
export function minecraftVersions(): Promise<VersionItem[]> {
  versionList ??= api.listVersions().catch((e) => { versionList = null; throw e; });
  return versionList;
}

/** Horizon content lists the loader "horizon" (Rust's `fits` reads it the same way). */
export const isHorizonFile = (f: FileRef) => f.loaders.some((l) => l.toLowerCase() === "horizon");

/** What "New instance with this" makes: the newest Minecraft release `versions` support and, for mods, the
 *  first loader in LOADER_ORDER they support there; `file` is the newest version for it. `releases` are
 *  Minecraft release ids, newest first. Null when no version names a release (or for shaders and modpacks). */
export function newestTarget(versions: FileRef[], kind: Kind, releases: string[]): { minecraft: string; loader: LoaderKind; file: FileRef } | null {
  if (kind === "modpack") return null;
  // Horizon content makes a Horizon instance for the Minecraft version it names.
  const horizon = versions.find(isHorizonFile);
  if (horizon) return { minecraft: horizon.game_versions[0] ?? releases[0], loader: "horizon", file: horizon };
  if (kind === "shader") return null;
  for (const mc of releases) {
    const here = versions.filter((f) => f.game_versions.includes(mc));
    if (!here.length) continue;
    if (kind !== "mod") return { minecraft: mc, loader: "vanilla", file: here[0] };
    for (const l of JAVA_LOADERS) {
      if (l === "vanilla") continue;
      const f = here.find((f) => f.loaders.some((x) => x.toLowerCase() === l));
      if (f) return { minecraft: mc, loader: l, file: f };
    }
  }
  return null;
}

/** Whether `f` works in an instance (mirrors Rust's `browse::fits`): its Minecraft version is listed (or none
 *  are) and, for mods, its loader (Quilt runs Fabric mods; vanilla runs none). */
export function fitsInstance(f: FileRef, minecraft: string, loader: LoaderKind, kind: Kind): boolean {
  if (kind === "modpack") return false;
  // Java and Horizon content don't mix, except Java resource packs in Horizon.
  const horizonFile = isHorizonFile(f);
  if (horizonFile !== (loader === "horizon") && !(loader === "horizon" && kind === "resourcepack")) return false;
  if (f.game_versions.length && !f.game_versions.includes(minecraft)) return false;
  if (kind !== "mod") return true;
  if (loader === "vanilla") return false;
  const has = (l: string) => f.loaders.some((x) => x.toLowerCase() === l);
  return !f.loaders.length || has(loader) || (loader === "quilt" && has("fabric"));
}
