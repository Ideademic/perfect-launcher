// Pure helpers for Browse (no UI): what a "new instance with this" should be.
import { LOADER_ORDER, type FileRef, type Kind, type LoaderKind } from "./api";

/** What "New instance with this" makes: the newest Minecraft release `versions` support and, for mods, the
 *  first loader in LOADER_ORDER they support there; `file` is the newest version for it. `releases` are
 *  Minecraft release ids, newest first. Null when no version names a release (or for shaders and modpacks). */
export function newestTarget(versions: FileRef[], kind: Kind, releases: string[]): { minecraft: string; loader: LoaderKind; file: FileRef } | null {
  if (kind === "modpack" || kind === "shader") return null;
  for (const mc of releases) {
    const here = versions.filter((f) => f.game_versions.includes(mc));
    if (!here.length) continue;
    if (kind !== "mod") return { minecraft: mc, loader: "vanilla", file: here[0] };
    for (const l of LOADER_ORDER) {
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
  if (f.game_versions.length && !f.game_versions.includes(minecraft)) return false;
  if (kind !== "mod") return true;
  if (loader === "vanilla") return false;
  const has = (l: string) => f.loaders.some((x) => x.toLowerCase() === l);
  return !f.loaders.length || has(loader) || (loader === "quilt" && has("fabric"));
}
