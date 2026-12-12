// Motion and contrast preferences (Settings → Appearance), shared by the launcher and the source tool.
// Pure helpers; the reactive OS queries live in a11yPrefs.svelte.ts.

export type MotionSetting = "system" | "reduced" | "full";
export type ContrastSetting = "system" | "standard" | "high";

/** Whether animations are reduced: the setting wins, "system" follows the OS (prefers-reduced-motion). */
export function resolveMotion(setting: MotionSetting | undefined, osReduce: boolean): "reduced" | "full" {
  if (setting === "reduced") return "reduced";
  if (setting === "full") return "full";
  return osReduce ? "reduced" : "full";
}

/** Whether colors use high contrast: the setting wins, "system" follows the OS (prefers-contrast: more). */
export function resolveContrast(setting: ContrastSetting | undefined, osMore: boolean): "high" | "standard" {
  if (setting === "high") return "high";
  if (setting === "standard") return "standard";
  return osMore ? "high" : "standard";
}

/** Roving focus in a radio group or tab list: the index an arrow/Home/End key moves to, or null for other keys.
 *  Wraps around like native radio buttons. */
export function rovingIndex(key: string, current: number, count: number): number | null {
  if (count <= 0) return null;
  switch (key) {
    case "ArrowRight": case "ArrowDown": return (current + 1) % count;
    case "ArrowLeft": case "ArrowUp": return (current - 1 + count) % count;
    case "Home": return 0;
    case "End": return count - 1;
    default: return null;
  }
}
