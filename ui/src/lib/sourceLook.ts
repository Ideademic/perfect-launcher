// How sources look (name, color, priority) for components shared by the launcher and Perfect Source Tool:
// SourceBadges, VersionsList, HitCard, ProjectView. Pure (no app state), so the tool's bundle doesn't pull in
// the launcher's store. The launcher provides its Settings → Sources list (`launcherLook` in sources.svelte.ts,
// from App.svelte); the tool provides the source it edits. Without a provider, the built-ins' names and colors.
import { getContext, setContext } from "svelte";

/** Source colors: pastels that read with dark text in light and dark themes (names match Rust's PALETTE). */
export const PALETTE: Record<string, string> = {
  rose: "#f6c4cf", coral: "#f7c2b2", peach: "#f9d2b4", apricot: "#fbdba6", butter: "#f3e59d", lime: "#d8eba6",
  mint: "#bce6c9", sage: "#cfdec2", teal: "#ade0d8", aqua: "#b2e3ee", sky: "#bad8f5", periwinkle: "#c5cdf6",
  lavender: "#d6caf3", lilac: "#e2c6ef", orchid: "#efc2e3", blush: "#f2cfc9", sand: "#e6d9c2", slate: "#cbd3dc",
};
/** Text on a palette color. */
export const ON_PALETTE = "#1f1d22";

/** The built-in sources, in their default order. */
export const BUILTIN: Record<string, { name: string; color: string }> = {
  modrinth: { name: "Modrinth", color: "mint" },
  curseforge: { name: "CurseForge", color: "apricot" },
  horizon: { name: "Horizon Mods", color: "lavender" },
};

export interface SourceLook {
  /** Display name of a source key ("modrinth", "custom:<id>"…). */
  name: (key: string) => string;
  /** Its color (a hex from PALETTE). */
  color: (key: string) => string;
  /** Its place in the priority order (lower first). */
  rank: (key: string) => number;
}

export const builtinLook: SourceLook = {
  name: (k) => BUILTIN[k]?.name ?? k.replace(/^custom:/, ""),
  color: (k) => PALETTE[BUILTIN[k]?.color ?? "slate"] ?? PALETTE.slate,
  rank: (k) => { const i = Object.keys(BUILTIN).indexOf(k); return i < 0 ? 1e6 : i; },
};

const KEY = Symbol("source-look");
/** Give the components below how sources look (call during a component's setup). */
export const provideSourceLook = (look: SourceLook) => setContext(KEY, look);
/** How sources look here (call during a component's setup). */
export const sourceLook = (): SourceLook => getContext<SourceLook | undefined>(KEY) ?? builtinLook;
/** Keys in `look`'s priority order, without duplicates. */
export const ordered = <T extends string>(look: SourceLook, keys: T[]): T[] => [...new Set(keys)].sort((a, b) => look.rank(a) - look.rank(b));
