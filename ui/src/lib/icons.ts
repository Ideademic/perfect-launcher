// Instance icons. `Instance.icon` is one of:
//   null                                  none chosen yet: shows fallbackIcon(id), saved on next refresh
//   "symbol:<shape>:<#rrggbb>:<symbol>"   a Material Symbol on a colored M3 shape
//   "image:<file>"                        a picture stored in the instance folder

export type IconSpec =
  | { type: "default" }
  | { type: "image"; file: string }
  | { type: "symbol"; shape: string; color: string; symbol: string };

export function parseIcon(icon: string | null | undefined): IconSpec {
  if (icon?.startsWith("image:")) return { type: "image", file: icon.slice(6) };
  if (icon?.startsWith("symbol:")) {
    const [, shape, color, symbol] = icon.split(":");
    if (shape && /^#[0-9a-f]{6}$/i.test(color ?? "") && symbol) return { type: "symbol", shape: SHAPES[shape] ? shape : "circle", color, symbol };
  }
  return { type: "default" };
}

export const symbolIcon = (shape: string, color: string, symbol: string) => `symbol:${shape}:${color}:${symbol}`;


/** Dark or light ink, whichever reads better on `hex`. */
export function inkFor(hex: string): string {
  const c = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255).map((v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
  const l = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
  return l > 0.3 ? "#1b1b1f" : "#ffffff";
}

export const SWATCHES = [
  "#3d7a4f", "#2e8b57", "#006a6a", "#0b7fab", "#3a5ba9", "#6750a4", "#8e4585",
  "#b3261e", "#d0543b", "#e0802b", "#f2c230", "#a3c95b", "#8d6e63", "#546e7a",
  "#1b1b1f", "#f4d8e4", "#cfe5ff", "#d5f5c8",
];

/** A few good starting points before the person searches. */
export const SUGGESTED = [
  "swords", "diamond", "forest", "castle", "rocket_launch", "explore", "landscape", "pets", "bolt",
  "local_fire_department", "water_drop", "eco", "park", "skull", "construction", "hardware", "agriculture",
  "auto_awesome", "star", "favorite", "sports_esports", "terrain", "cottage", "sailing", "map", "science",
  "magic_button", "emoji_nature", "bug_report", "egg", "cookie", "cake", "grass", "potted_plant", "public",
  "nightlight", "sunny", "ac_unit", "volcano", "temple_buddhist", "fort", "shield", "crown", "flag",
  "rocket", "planet", "smart_toy", "token", "deployed_code", "extension", "palette", "music_note",
];

const pick = <T,>(a: readonly T[]): T => a[Math.floor(Math.random() * a.length)];
/** A random symbol on a random shape and color, for new instances. */
export function randomIcon(): string {
  return symbolIcon(pick(Object.keys(SHAPES)), pick(SWATCHES), pick(SUGGESTED));
}

/** The icon of an instance that has none (imported, received, or from before icons were required):
 *  a symbol picked from its id, so it's the same everywhere until it's saved. */
export function fallbackIcon(id: string): string {
  let h = 2166136261;
  for (let i = 0; i < id.length; i++) h = Math.imul(h ^ id.charCodeAt(i), 16777619) >>> 0;
  const shapes = Object.keys(SHAPES);
  const at = <T,>(a: readonly T[], salt: number): T => a[(Math.imul(h ^ salt, 2654435761) >>> 0) % a.length];
  return symbolIcon(at(shapes, 1) as string, at(SWATCHES, 2), at(SUGGESTED, 3));
}

let names: Promise<string[]> | null = null;
/** Every Material Symbol name, read from the font package's type list. */
export function allSymbols(): Promise<string[]> {
  names ??= import("material-symbols/index.d.ts?raw").then((m) => [...(m.default as string).matchAll(/^\s*"([a-z0-9_]+)",?$/gm)].map((x) => x[1]));
  return names;
}

// ---------- shapes ----------
// Each shape is a closed path in a 100x100 box, sampled to points so every
// kind (polar waves, rounded polygons, arches) is normalised the same way.

type Pt = [number, number];
const TAU = Math.PI * 2;

function toPath(pts: Pt[]): string {
  let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
  for (const [x, y] of pts) { x0 = Math.min(x0, x); y0 = Math.min(y0, y); x1 = Math.max(x1, x); y1 = Math.max(y1, y); }
  const k = 100 / Math.max(x1 - x0, y1 - y0), dx = (100 - (x1 - x0) * k) / 2, dy = (100 - (y1 - y0) * k) / 2;
  return pts.map(([x, y], i) => `${i ? "L" : "M"}${((x - x0) * k + dx).toFixed(2)} ${((y - y0) * k + dy).toFixed(2)}`).join("") + "Z";
}

/** r(θ) between `1 - depth` and 1, with `n` lobes; `profile` shapes each lobe. */
function polar(n: number, depth: number, profile: (c: number) => number = (c) => (1 + c) / 2): Pt[] {
  const pts: Pt[] = [];
  for (let i = 0; i < 360; i++) {
    const t = (i / 360) * TAU;
    const r = 1 - depth + depth * profile(Math.cos(n * t));
    pts.push([r * Math.cos(t - Math.PI / 2), r * Math.sin(t - Math.PI / 2)]);
  }
  return pts;
}

function quad(a: Pt, c: Pt, b: Pt, steps = 12): Pt[] {
  const out: Pt[] = [];
  for (let i = 0; i <= steps; i++) {
    const t = i / steps, u = 1 - t;
    out.push([u * u * a[0] + 2 * u * t * c[0] + t * t * b[0], u * u * a[1] + 2 * u * t * c[1] + t * t * b[1]]);
  }
  return out;
}

/** Regular polygon with corners rounded by `round` (0..0.5 of each edge). */
function roundedPolygon(sides: number, round: number, rot = -Math.PI / 2): Pt[] {
  const v: Pt[] = Array.from({ length: sides }, (_, i) => [Math.cos(rot + (i / sides) * TAU), Math.sin(rot + (i / sides) * TAU)]);
  const lerp = (a: Pt, b: Pt, t: number): Pt => [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
  return v.flatMap((p, i) => quad(lerp(p, v[(i + sides - 1) % sides], round), p, lerp(p, v[(i + 1) % sides], round)));
}

function arch(): Pt[] {
  const pts: Pt[] = [];
  for (let i = 0; i <= 48; i++) { const t = Math.PI + (i / 48) * Math.PI; pts.push([50 + 50 * Math.cos(t), 50 + 50 * Math.sin(t)]); }
  pts.push(...quad([100, 84], [100, 100], [84, 100]), ...quad([16, 100], [0, 100], [0, 84]));
  return pts;
}

export const SHAPES: Record<string, { label: string; path: string }> = Object.fromEntries(([
  ["circle", "Circle", polar(1, 0)],
  ["square", "Square", roundedPolygon(4, 0.3, Math.PI / 4)],
  ["arch", "Arch", arch()],
  ["pentagon", "Pentagon", roundedPolygon(5, 0.28)],
  ["gem", "Gem", roundedPolygon(6, 0.3, 0)],
  ["diamond", "Diamond", roundedPolygon(4, 0.28)],
  ["cookie4", "4-sided cookie", polar(4, 0.16)],
  ["cookie6", "6-sided cookie", polar(6, 0.13)],
  ["cookie9", "9-sided cookie", polar(9, 0.1)],
  ["cookie12", "12-sided cookie", polar(12, 0.08)],
  ["clover4", "4-leaf clover", polar(4, 0.32, (c) => Math.sqrt((1 + c) / 2))],
  ["clover8", "8-leaf clover", polar(8, 0.22, (c) => Math.sqrt((1 + c) / 2))],
  ["burst", "Soft burst", polar(10, 0.2, (c) => ((1 + c) / 2) ** 2.5)],
] as [string, string, Pt[]][]).map(([id, label, pts]) => [id, { label, path: toPath(pts) }]));
