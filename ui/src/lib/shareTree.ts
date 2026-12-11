// The Sharing tab's "What goes" tree: which files and folders are picked. A pick is a path
// ("config", "config/sodium", "saves/My World"); a folder's pick covers everything inside it.
import type { ShareEntry } from "./api";

export type Tick = "on" | "off" | "some";

/** `path` is `folder` or inside it. */
const under = (path: string, folder: string) => path === folder || path.startsWith(folder + "/");

/** On (it or a folder it's in is picked), some (something inside it is), or off. */
export function tick(entry: ShareEntry, picked: Iterable<string>): Tick {
  const p = [...picked];
  if (p.some((x) => under(entry.name, x))) return "on";
  if (p.some((x) => under(x, entry.name))) return "some";
  return "off";
}

/** The entries from the top down to `path`, or [] when it isn't in the tree. */
function chainTo(entries: ShareEntry[], path: string): ShareEntry[] {
  for (const e of entries) {
    if (e.name === path) return [e];
    if (under(path, e.name)) { const rest = chainTo(e.children ?? [], path); if (rest.length) return [e, ...rest]; }
  }
  return [];
}

/** The picks after ticking or unticking `path`: unticking something inside a picked folder picks the rest
 *  of that folder instead; a folder whose every entry is picked becomes one pick. */
export function toggle(entries: ShareEntry[], picked: Iterable<string>, path: string): Set<string> {
  const next = new Set(picked);
  const chain = chainTo(entries, path);
  const node = chain.at(-1);
  if (!node) return next;
  if (tick(node, next) === "on") {
    const from = chain.findIndex((c) => next.has(c.name));
    next.delete(chain[from].name);
    for (let k = from; k < chain.length - 1; k++) {
      for (const c of chain[k].children ?? []) if (c.name !== chain[k + 1].name) next.add(c.name);
    }
  } else {
    for (const x of [...next]) if (under(x, path)) next.delete(x);
    next.add(path);
    for (let k = chain.length - 2; k >= 0; k--) {
      const kids = chain[k].children ?? [];
      if (!kids.length || !kids.every((c) => next.has(c.name))) break;
      for (const c of kids) next.delete(c.name);
      next.add(chain[k].name);
    }
  }
  return next;
}

/** The last part of a path, for showing in the tree. */
export const leaf = (path: string) => path.slice(path.lastIndexOf("/") + 1);
