// Content sources (Settings → Sources): names, colors and priority order for badges,
// grouping and "install from" choices everywhere. Loaded once at start and after changes.
import { api, type ImportResult, type PackSource, type Pending, type Platform, type Source, type SourceInfo } from "./api";
import { toast } from "./state.svelte";
import { BUILTIN, PALETTE, type SourceLook } from "./sourceLook";

export const sources = $state({
  list: [] as SourceInfo[],
  /** After an import (or "Try again" on a waiting file): sources to add and downloads that failed. App.svelte shows it. */
  review: null as { instance: string; name: string; pending: Pending[]; missing: PackSource[] } | null,
});

/** After importing a pack: ask about custom sources it uses that aren't added, and failed downloads. */
export function reviewImport(r: ImportResult) {
  for (const n of r.notes ?? []) toast(n);
  if (r.pending.length || r.missing_sources.length) {
    sources.review = { instance: r.instance.id, name: r.instance.name, pending: r.pending, missing: r.missing_sources };
  }
}

export async function loadSources() {
  try { sources.list = await api.listSources(); } catch { /* keep what we have */ }
}

export { ON_PALETTE, PALETTE } from "./sourceLook";

export const sourceInfo = (key: Source | string | null | undefined) => sources.list.find((s) => s.key === key) ?? null;
export function sourceName(key: Source | string): string {
  return sourceInfo(key)?.name ?? BUILTIN[key]?.name ?? key.replace(/^custom:/, "");
}
export function sourceColor(key: Source | string): string {
  return PALETTE[sourceInfo(key)?.color ?? BUILTIN[key]?.color ?? "slate"] ?? PALETTE.slate;
}
/** Position in the priority order (unknown sources last). */
export function sourceRank(key: Source | string): number {
  const i = sources.list.findIndex((s) => s.key === key);
  return i < 0 ? 1e6 : i;
}
/** How sources look in the launcher (see sourceLook.ts; App.svelte provides it). */
export const launcherLook: SourceLook = { name: sourceName, color: sourceColor, rank: sourceRank };
/** Keys in priority order, without duplicates. */
export const byPriority = <T extends string>(keys: T[]) => [...new Set(keys)].sort((a, b) => sourceRank(a) - sourceRank(b));
/** Enabled sources, in priority order. */
export const enabledSources = () => sources.list.filter((s) => s.enabled);
/** The games a source has content for (Modrinth and CurseForge: Java; Horizon Mods: Horizon; custom: what it lists). */
export const platformsOf = (s: SourceInfo): Platform[] =>
  s.platforms ?? (s.key === "horizon" ? ["horizon"] : ["java"]);
/** Enabled sources searched for `platform`'s content of `kind` (Java resource packs also show in Horizon). */
export const sourcesFor = (platform: Platform, kind: string) =>
  enabledSources().filter((s) => platformsOf(s).includes(platform) || (platform === "horizon" && kind === "resourcepack" && platformsOf(s).includes("java")));

/** A project's page on its source (a custom source's own page when it has none per project). */
export function projectPage(source: Source, id: string): string {
  if (source === "modrinth") return `https://modrinth.com/project/${id}`;
  if (source === "curseforge") return `https://www.curseforge.com/projects/${id}`;
  if (source === "horizon") return `https://playhorizon.dev/mods/${id}`;
  return sourceInfo(source)?.page ?? "";
}
