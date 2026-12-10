// Flat front view of a skin (16x32 PNG data URL, scale it up with image-rendering: pixelated),
// for library tiles where a WebGL viewer each would be too heavy.
import type { SkinVariant } from "./api";

const cache = new Map<string, Promise<string>>();

function load(src: string): Promise<HTMLImageElement> {
  return new Promise((res, rej) => { const i = new Image(); i.onload = () => res(i); i.onerror = rej; i.src = src; });
}

export function skinFront(src: string, variant: SkinVariant): Promise<string> {
  const key = `${variant}:${src}`;
  let p = cache.get(key);
  if (!p) { p = render(src, variant); cache.set(key, p); }
  return p;
}

async function render(src: string, variant: SkinVariant): Promise<string> {
  const img = await load(src);
  const s = img.width / 64; // HD skins scale every coordinate
  const legacy = img.height * 2 === img.width; // 64x32: no left limbs, no overlays
  const aw = variant === "slim" ? 3 : 4;
  const c = document.createElement("canvas");
  c.width = 16 * s; c.height = 32 * s;
  const g = c.getContext("2d")!;
  g.imageSmoothingEnabled = false;
  const part = (sx: number, sy: number, w: number, h: number, dx: number, dy: number, mirror = false) => {
    if (mirror) {
      g.save(); g.translate((dx + w) * s, dy * s); g.scale(-1, 1);
      g.drawImage(img, sx * s, sy * s, w * s, h * s, 0, 0, w * s, h * s);
      g.restore();
    } else g.drawImage(img, sx * s, sy * s, w * s, h * s, dx * s, dy * s, w * s, h * s);
  };
  // Base layer: head, body, right arm/leg (viewer's left), left arm/leg.
  part(8, 8, 8, 8, 4, 0);
  part(20, 20, 8, 12, 4, 8);
  part(44, 20, aw, 12, 4 - aw, 8);
  part(4, 20, 4, 12, 4, 20);
  if (legacy) {
    part(44, 20, aw, 12, 12, 8, true);
    part(4, 20, 4, 12, 8, 20, true);
  } else {
    part(36, 52, aw, 12, 12, 8);
    part(20, 52, 4, 12, 8, 20);
    // Overlay layer.
    part(40, 8, 8, 8, 4, 0);
    part(20, 36, 8, 12, 4, 8);
    part(44, 36, aw, 12, 4 - aw, 8);
    part(52, 52, aw, 12, 12, 8);
    part(4, 36, 4, 12, 4, 20);
    part(4, 52, 4, 12, 8, 20);
  }
  return c.toDataURL("image/png");
}
