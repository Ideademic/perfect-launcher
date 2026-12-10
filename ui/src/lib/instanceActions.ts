// Instance actions shared by the detail view's menus and the Library's right-click menu.
import { api, openPath, type Instance } from "./api";
import { app, refreshInstances, toast } from "./state.svelte";

/** Dialogs the detail view opens for an instance; the Library's context menu asks for them here. */
export type InstanceAction = "retarget" | "export-mrpack" | "export-p2p" | "delete" | "icon";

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
    toast(`Made ${copy.name}`, false, { label: "Open", run: () => { app.view = "library"; app.selected = copy.id; } });
  } catch (e) { toast(String(e), true); }
}

export async function openInstanceFolder(inst: Instance) {
  try { await openPath(await api.instanceFolder(inst.id)); } catch (e) { toast(String(e), true); }
}

/** After a modpack became a new instance: say so, with Play and Open. */
export function packReady(inst: Instance, verb: string, manualCount: number, launch: (id: string) => void) {
  const extra = manualCount ? ` ${manualCount === 1 ? "One file" : `${manualCount} files`} must be downloaded from CurseForge's site (see its Content tab).` : "";
  toast(`${inst.name} ${verb}.${extra}`, false, { label: "Play", run: () => launch(inst.id) },
    { label: "Open", run: () => { app.view = "library"; app.selected = inst.id; } });
}
