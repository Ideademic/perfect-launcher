// The OS's reduce-motion and increase-contrast settings as reactive state, combined with Settings → Appearance.
// Both windows (launcher and source tool) read `looks(settings)` for their <m3e-theme> and data-* attributes.

import { resolveContrast, resolveMotion, type ContrastSetting, type MotionSetting } from "./a11y";

function query(q: string) {
  const mq = typeof matchMedia === "function" ? matchMedia(q) : null;
  const state = $state({ matches: mq?.matches ?? false });
  mq?.addEventListener("change", (e) => { state.matches = e.matches; });
  return state;
}

const osReduce = query("(prefers-reduced-motion: reduce)");
const osMore = query("(prefers-contrast: more)");

/** What the theme should use now. `reduced`: no decorative motion. `high`: high-contrast colors. */
export function looks(settings: { motion?: MotionSetting; contrast?: ContrastSetting } | null | undefined) {
  return {
    motion: resolveMotion(settings?.motion, osReduce.matches),
    contrast: resolveContrast(settings?.contrast, osMore.matches),
  };
}
