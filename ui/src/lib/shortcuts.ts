// "Add shortcut": a shortcut on the Desktop / in Applications / in the Start menu
// that plays an instance through Perfect Launcher (see src-tauri/src/shortcuts.rs).
import { api, type Instance, type ShortcutOptions } from "./api";
import { renderInstanceIcon } from "./iconRender";
import { toast } from "./state.svelte";

let options: Promise<ShortcutOptions> | null = null;
export function shortcutOptions(): Promise<ShortcutOptions> {
  options ??= api.shortcutOptions().catch(() => ({ destinations: [], icon_size: 256 }));
  return options;
}

const placeName: Record<string, string> = { applications: "Applications", desktop: "the Desktop", "start-menu": "the Start menu" };

export async function addShortcut(instance: Instance, destination: string) {
  const { icon_size } = await shortcutOptions();
  try {
    const png = await renderInstanceIcon(instance, icon_size);
    const path = await api.createShortcut(instance.id, destination, png);
    const reveal = navigator.userAgent.includes("Windows") ? "Show in Explorer" : "Show in Finder";
    toast(`Added a shortcut for ${instance.name} to ${placeName[destination] ?? destination}`, false,
      { label: reveal, run: () => { api.revealShortcut(path).catch((e) => toast(String(e), true)); } });
  } catch (e) { toast(String(e), true); }
}
