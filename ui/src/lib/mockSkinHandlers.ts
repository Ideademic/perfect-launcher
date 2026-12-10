// Mock backend for skins and capes (see mock.ts). Profiles per account, a shared library,
// and Minecraft's rate limit (a few changes per minute) so the error path can be seen.
import * as tex from "./mockSkins";

type Variant = "classic" | "slim";
interface Lib { id: string; name: string; variant: Variant; added: string; data: string }
interface Cape { id: string; alias: string; data: string }
interface Profile { skin: { data: string; variant: Variant; alias: string | null }; capes: Cape[]; activeCape: string | null }

const defaultSkin = { data: tex.steve, variant: "classic" as Variant, alias: "STEVE" };
const profiles: Record<string, Profile> = {
  a1: {
    skin: { data: tex.alex, variant: "slim", alias: null },
    capes: [{ id: "cape-migrator", alias: "Migrator", data: tex.migrator }, { id: "cape-vanilla", alias: "Vanilla", data: tex.vanilla }, { id: "cape-cherry", alias: "Cherry Blossom", data: tex.cherry }],
    activeCape: "cape-migrator",
  },
};
const profile = (uuid: string) => (profiles[uuid] ??= { skin: { ...defaultSkin }, capes: [], activeCape: null });
let library: Lib[] = [
  { id: "k".repeat(40), name: "Knight", variant: "classic", added: new Date(Date.now() - 86400e3 * 12).toISOString(), data: tex.knight },
  { id: "s".repeat(40), name: "Classic Steve", variant: "classic", added: new Date(Date.now() - 86400e3 * 30).toISOString(), data: tex.steve },
];
const changes: number[] = [];
const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

async function change(uuid: string, f: (p: Profile) => void, onSkin: (uuid: string, url: string | null) => void) {
  await wait(700);
  const now = Date.now();
  while (changes.length && now - changes[0] > 60e3) changes.shift();
  if (changes.length >= 4) throw "Minecraft only allows a few skin and cape changes per minute. Wait a moment and try again.";
  changes.push(now);
  const p = profile(uuid);
  f(p);
  onSkin(uuid, p.skin.data);
  return view(uuid);
}

function addToLib(data: string, name: string, variant: Variant): Lib {
  const found = library.find((l) => l.data === data);
  if (found) { found.variant = variant; return found; }
  const l = { id: Math.random().toString(16).slice(2).padEnd(40, "0"), name, variant, added: new Date().toISOString(), data };
  library.unshift(l);
  return l;
}

function view(uuid: string, name = "Steve") {
  const p = profile(uuid);
  let current = library.find((l) => l.data === p.skin.data)?.id ?? null;
  if (!current && !p.skin.alias) current = addToLib(p.skin.data, `Skin from ${new Date().toLocaleDateString(undefined, { month: "short", day: "numeric", year: "numeric" })}`, p.skin.variant).id;
  return structuredClone({
    uuid, name, skin: p.skin, current, library,
    capes: p.capes.map((c) => ({ id: c.id, alias: c.alias, active: c.id === p.activeCape, data: c.data })),
  });
}

/** `accountName` looks up the display name; `onSkin` updates the account's head. */
export function skinHandlers(accountName: (uuid: string) => string, onSkin: (uuid: string, url: string | null) => void): Record<string, (a: any) => unknown> {
  return {
    skin_profile: async ({ uuid }) => { await wait(600); return view(uuid, accountName(uuid)); },
    skin_library: () => structuredClone(library),
    read_skin_file: ({ path }) => {
      if (/big/i.test(path)) throw "That picture is 128×128 pixels. Skins must be 64×64 (or the older 64×32).";
      return { name: path.split("/").pop()!.replace(/\.png$/i, ""), data: tex.knight };
    },
    add_library_skin: ({ name, variant }) => { addToLib(tex.knight, name, variant); return structuredClone(library); },
    apply_skin_file: ({ uuid, name, variant }) => change(uuid, (p) => { const l = addToLib(tex.knight, name, variant); p.skin = { data: l.data, variant, alias: null }; }, onSkin).then((v) => ({ ...v, name: accountName(uuid) })),
    apply_library_skin: ({ uuid, id, variant }) => change(uuid, (p) => {
      const l = library.find((l) => l.id === id);
      if (!l) throw "That skin isn't in your library any more.";
      l.variant = variant;
      p.skin = { data: l.data, variant, alias: null };
    }, onSkin).then((v) => ({ ...v, name: accountName(uuid) })),
    rename_library_skin: ({ id, name }) => {
      if (!name.trim()) throw "Give the skin a name.";
      const l = library.find((l) => l.id === id); if (l) l.name = name.trim();
      return structuredClone(library);
    },
    delete_library_skin: ({ id }) => { library = library.filter((l) => l.id !== id); return structuredClone(library); },
    reset_skin: ({ uuid }) => change(uuid, (p) => { p.skin = { ...defaultSkin }; }, onSkin).then((v) => ({ ...v, name: accountName(uuid) })),
    set_cape: ({ uuid, cape }) => change(uuid, (p) => { p.activeCape = cape; }, onSkin).then((v) => ({ ...v, name: accountName(uuid) })),
  };
}

export const mockSkinFor = (uuid: string) => profile(uuid).skin.data;
