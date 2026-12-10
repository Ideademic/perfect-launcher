// Mock backend for skins and capes (see mock.ts). No skin art is faked here: Minecraft's
// textures only ever come from Mojang (the real app reads them from a client jar or the
// account's profile). Uploaded "skins" are flat placeholder PNGs labelled as mock, the default
// skins gallery has names without pictures, and capes have no art.

type Variant = "classic" | "slim";
interface Lib { id: string; name: string; variant: Variant; added: string; data: string }
interface Cape { id: string; alias: string; data: string | null }
interface Profile { skin: { data: string | null; variant: Variant; alias: string | null; sha1: string | null }; capes: Cape[]; activeCape: string | null }

/** A flat-colored 64×64 PNG, clearly not anyone's skin art. */
function placeholder(color: string): string {
  if (typeof document === "undefined") return "";
  const c = document.createElement("canvas");
  c.width = c.height = 64;
  const g = c.getContext("2d")!;
  g.fillStyle = color; g.fillRect(0, 0, 64, 64);
  return c.toDataURL("image/png");
}

const NAMES = ["Steve", "Alex", "Ari", "Efe", "Kai", "Makena", "Noor", "Sunny", "Zuri"];
/** Mock: the default skins gallery, as names only (no art in the mock). */
const defaults = NAMES.flatMap((name) => (["classic", "slim"] as Variant[]).map((variant) => ({ name: `${name} (mock)`, variant, sha1: `mock-${name}-${variant}`, data: "" })));

const profiles: Record<string, Profile> = {
  a1: {
    // The default skin Minecraft gives new accounts, known only by alias here.
    skin: { data: null, variant: "classic", alias: "STEVE", sha1: "mock-Steve-classic" },
    capes: [{ id: "cape-migrator", alias: "Migrator", data: null }, { id: "cape-vanilla", alias: "Vanilla", data: null }],
    activeCape: "cape-migrator",
  },
};
const profile = (uuid: string) => (profiles[uuid] ??= { skin: { data: null, variant: "classic", alias: "STEVE", sha1: null }, capes: [], activeCape: null });
let library: Lib[] = [];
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
  const current = p.skin.data ? library.find((l) => l.data === p.skin.data)?.id ?? null : null;
  return structuredClone({
    uuid, name, skin: p.skin, current, library,
    capes: p.capes.map((c) => ({ id: c.id, alias: c.alias, active: c.id === p.activeCape, data: c.data })),
  });
}

let picked = 0;
const colors = ["#7a8a9a", "#9a7a8a", "#8a9a7a"];

/** `accountName` looks up the display name; `onSkin` updates the account's head. */
export function skinHandlers(accountName: (uuid: string) => string, onSkin: (uuid: string, url: string | null) => void): Record<string, (a: any) => unknown> {
  return {
    skin_profile: async ({ uuid }) => { await wait(600); return view(uuid, accountName(uuid)); },
    skin_library: () => structuredClone(library),
    read_skin_file: ({ path }) => {
      if (/big/i.test(path)) throw "That picture is 128×128 pixels. Skins must be 64×64 (or the older 64×32).";
      return { name: `Mock skin ${++picked}`, data: placeholder(colors[picked % colors.length]) };
    },
    add_library_skin: ({ name, variant }) => { addToLib(placeholder(colors[picked % colors.length]), name, variant); return structuredClone(library); },
    apply_skin_file: ({ uuid, name, variant }) => change(uuid, (p) => {
      const l = addToLib(placeholder(colors[picked % colors.length]), name, variant);
      p.skin = { data: l.data, variant, alias: null, sha1: l.id };
    }, onSkin).then((v) => ({ ...v, name: accountName(uuid) })),
    apply_library_skin: ({ uuid, id, variant }) => change(uuid, (p) => {
      const l = library.find((l) => l.id === id);
      if (!l) throw "That skin isn't in your library any more.";
      l.variant = variant;
      p.skin = { data: l.data, variant, alias: null, sha1: l.id };
    }, onSkin).then((v) => ({ ...v, name: accountName(uuid) })),
    rename_library_skin: ({ id, name }) => {
      if (!name.trim()) throw "Give the skin a name.";
      const l = library.find((l) => l.id === id); if (l) l.name = name.trim();
      return structuredClone(library);
    },
    delete_library_skin: ({ id }) => { library = library.filter((l) => l.id !== id); return structuredClone(library); },
    reset_skin: ({ uuid }) => change(uuid, (p) => { p.skin = { data: null, variant: "classic", alias: "STEVE", sha1: null }; }, onSkin).then((v) => ({ ...v, name: accountName(uuid) })),
    set_cape: ({ uuid, cape }) => change(uuid, (p) => { p.activeCape = cape; }, onSkin).then((v) => ({ ...v, name: accountName(uuid) })),
    default_skins: async () => { await wait(300); return structuredClone(defaults); },
    apply_default_skin: ({ uuid, name, variant }) => change(uuid, (p) => {
      const d = defaults.find((d) => d.name === name && d.variant === variant);
      if (!d) throw "That default skin isn't available. Open the Skins view again.";
      p.skin = { data: null, variant, alias: null, sha1: d.sha1 };
    }, onSkin).then((v) => ({ ...v, name: accountName(uuid) })),
  };
}

export const mockSkinFor = (_uuid: string): string | null => null;
