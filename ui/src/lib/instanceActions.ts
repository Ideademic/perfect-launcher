// Instance actions shared by the detail view's menus and the Library's right-click menu.
import { api, openPath, type Instance } from "./api";
import { t } from "./i18n/index.svelte";
import { app, refreshInstances, toast } from "./state.svelte";

/** Dialogs the detail view opens for an instance; the Library's context menu asks for them here. */
export type InstanceAction = "retarget" | "export-mrpack" | "export-hpack" | "share" | "delete" | "icon";

/** Open `inst` in the Library and show one of its dialogs. */
export function requestAction(inst: Instance, action: InstanceAction) {
  app.view = "library";
  app.selected = inst.id;
  app.instanceAction = { id: inst.id, action };
}

export async function duplicateInstance(inst: Instance) {
  try {
    const copy = await api.duplicateInstance(inst.id);
    await refreshInstances();
    app.selected = copy.id;
    toast(t("app.duplicated", { name: copy.name }), false, { label: t("common.open"), run: () => { app.view = "library"; app.selected = copy.id; } });
  } catch (e) { toast(String(e), true); }
}

export async function openInstanceFolder(inst: Instance) {
  try { await openPath(await api.instanceFolder(inst.id)); } catch (e) { toast(String(e), true); }
}

/** After a modpack became a new instance: say so, with Play and Open. */
export function packReady(inst: Instance, how: "imported" | "installed", manualCount: number, launch: (id: string) => void) {
  const done = how === "imported" ? t("app.packImported", { name: inst.name }) : t("app.packInstalled", { name: inst.name });
  const extra = manualCount ? ` ${t("app.packManual", { count: manualCount })}` : "";
  toast(done + extra, false, { label: t("common.play"), run: () => launch(inst.id) },
    { label: t("common.open"), run: () => { app.view = "library"; app.selected = inst.id; } });
}
