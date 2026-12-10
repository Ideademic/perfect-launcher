// Render an instance icon to a square PNG (for shortcut icons), the way
// InstanceIcon.svelte draws it: a symbol on a shape, a picture, or the loader badge.
import { api, type Instance } from "./api";
import { parseIcon, SHAPES, inkFor } from "./icons";
import symbolsFont from "material-symbols/material-symbols-rounded.woff2?url";

const BADGE_SYMBOL: Record<string, string> = { vanilla: "grass", fabric: "texture", quilt: "grid_view", forge: "hardware", neoforge: "construction" };
// Corner radii (fraction of the size) for top-left, top-right, bottom-right, bottom-left; see LoaderBadge.svelte.
const BADGE_RADII: Record<string, number[]> = {
  vanilla: [.28, .28, .28, .28], fabric: [.5, .5, .5, .18], quilt: [.18, .5, .18, .5], forge: [.22, .22, .22, .22], neoforge: [.5, .22, .5, .22],
};
const BADGE_COLORS: Record<string, [string, string]> = {
  vanilla: ["primary-container", "on-primary-container"], neoforge: ["primary-container", "on-primary-container"],
  fabric: ["tertiary-container", "on-tertiary-container"], quilt: ["tertiary-container", "on-tertiary-container"],
  forge: ["secondary-container", "on-secondary-container"],
};

let filled: Promise<string> | null = null;
/** A font family for filled symbols (FILL 1), falling back to the regular (outlined) one. */
function filledFamily(): Promise<string> {
  filled ??= (async () => {
    try {
      const face = new FontFace("PL Symbols Filled", `url(${symbolsFont})`, { variationSettings: "'FILL' 1" });
      document.fonts.add(await face.load());
      return "PL Symbols Filled";
    } catch {
      return "Material Symbols Rounded";
    }
  })();
  return filled;
}

async function glyph(ctx: CanvasRenderingContext2D, symbol: string, size: number, color: string) {
  const family = await filledFamily();
  const px = Math.round(size);
  await document.fonts.load(`${px}px "${family}"`, symbol).catch(() => {});
  ctx.save();
  ctx.font = `${px}px "${family}"`;
  ctx.fillStyle = color;
  ctx.textAlign = "center";
  ctx.textBaseline = "middle";
  const c = ctx.canvas.width / 2;
  ctx.fillText(symbol, c, c);
  ctx.restore();
}

const loadImage = (src: string) => new Promise<HTMLImageElement>((ok, fail) => {
  const img = new Image(); img.onload = () => ok(img); img.onerror = fail; img.src = src;
});

/** The icon as base64 PNG (no data: prefix), or null if it couldn't be drawn. */
export async function renderInstanceIcon(instance: Instance, size: number): Promise<string | null> {
  try {
    const canvas = document.createElement("canvas");
    canvas.width = canvas.height = size;
    const ctx = canvas.getContext("2d")!;
    // macOS icons leave a margin around the artwork; Windows icons fill the square.
    const art = size >= 512 ? size * 0.82 : size * 0.94;
    const o = (size - art) / 2;
    const spec = parseIcon(instance.icon);
    if (spec.type === "symbol") {
      ctx.save();
      ctx.translate(o, o); ctx.scale(art / 100, art / 100);
      ctx.fillStyle = spec.color;
      ctx.fill(new Path2D(SHAPES[spec.shape].path));
      ctx.restore();
      await glyph(ctx, spec.symbol, art * 0.46, inkFor(spec.color));
    } else if (spec.type === "image") {
      const url = await api.instanceImage(instance.id);
      if (!url) return null;
      const img = await loadImage(url);
      ctx.save();
      ctx.beginPath(); ctx.roundRect(o, o, art, art, art * 0.24); ctx.clip();
      ctx.drawImage(img, o, o, art, art);
      ctx.restore();
    } else {
      const kind = instance.loader.kind;
      const css = getComputedStyle(document.querySelector("m3e-theme") ?? document.body);
      const [bg, fg] = BADGE_COLORS[kind].map((n) => css.getPropertyValue(`--md-sys-color-${n}`).trim() || (n.startsWith("on-") ? "#10301a" : "#c1ecc6"));
      ctx.fillStyle = bg;
      ctx.beginPath(); ctx.roundRect(o, o, art, art, BADGE_RADII[kind].map((r) => r * art)); ctx.fill();
      await glyph(ctx, BADGE_SYMBOL[kind], art * 0.5, fg);
    }
    return canvas.toDataURL("image/png").split(",")[1] ?? null;
  } catch {
    return null;
  }
}
