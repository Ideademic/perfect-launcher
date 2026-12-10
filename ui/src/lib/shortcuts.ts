// "Add shortcut": a shortcut on the Desktop / in Applications / in the Start menu
// that plays an instance through Perfect Launcher (see src-tauri/src/shortcuts.rs).
import { api, type Instance, type ShortcutOptions } from "./api";
import { renderInstanceIcon } from "./iconRender";
import { toast } from "./state.svelte";
import { isMac, showInFiles } from "./platform";
import { t } from "./i18n/index.svelte";

let options: Promise<ShortcutOptions> | null = null;
export function shortcutOptions(): Promise<ShortcutOptions> {
  options ??= api.shortcutOptions().catch(() => ({ destinations: [], icon_size: 256 }));
  return options;
}

/** "the Desktop" for a destination id. */
const placeName = (d: string) =>
  d === "applications" ? t("app.shortcutApplications") : d === "desktop" ? t("app.shortcutDesktop") : d === "start-menu" ? t("app.shortcutStartMenu") : d;

/** The menu label for a destination from `shortcutOptions()` ("Desktop"), in the active language. */
export function destinationLabel(d: { id: string; label: string }): string {
  if (d.id === "applications") return isMac ? t("app.destApplicationsFolder") : t("app.destApplicationsMenu");
  return d.id === "desktop" ? t("app.destDesktop") : d.id === "start-menu" ? t("app.destStartMenu") : d.label;
}

export async function addShortcut(instance: Instance, destination: string) {
  const { icon_size } = await shortcutOptions();
  try {
    const png = await renderInstanceIcon(instance, icon_size);
    const path = await api.createShortcut(instance.id, destination, png);
    toast(t("app.shortcutAdded", { name: instance.name, place: placeName(destination) }), false,
      { label: showInFiles(), run: () => { api.revealShortcut(path).catch((e) => toast(String(e), true)); } });
  } catch (e) { toast(String(e), true); }
}
