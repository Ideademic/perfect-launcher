// Installing from Browse (results, versions, the install dialog and project pages all go through here):
// into one instance, as a new instance, or a modpack. Also the Minecraft version list, fetched once.
import { api, loaderLabel, LOADER_ORDER, type FileRef, type Hit, type Kind, type LoaderKind, type ManualDownload, type ProjectRef, type VersionItem } from "./api";
import { app, launch, refreshInstances, toast } from "./state.svelte";
import { packReady } from "./instanceActions";
import { randomIcon } from "./icons";
import { isHorizonFile, newestTarget } from "./browse";
import { reviewImport, sourceRank } from "./sources.svelte";
import { t } from "./i18n/index.svelte";

export const browseUi = $state({
  /** Files that must be downloaded from CurseForge's website, and the kind they are. */
  manual: [] as ManualDownload[],
  manualKind: "mod" as Kind,
  /** Bumped after every install, so lists showing "Installed" reload. */
  installs: 0,
});

let versionList: Promise<VersionItem[]> | null = null;
/** Minecraft versions, newest first (fetched once). */
export function minecraftVersions(): Promise<VersionItem[]> {
  versionList ??= api.listVersions().catch((e) => { versionList = null; throw e; });
  return versionList;
}

export const refsOf = (h: Pick<Hit, "source" | "id" | "others">): ProjectRef[] => [{ source: h.source, id: h.id }, ...h.others.map((o) => ({ source: o.source, id: o.id }))];

const openInstance = (id: string) => ({ label: t("common.open"), run: () => { app.view = "library"; app.selected = id; } });

function noteManual(m: ManualDownload[], kind: Kind) {
  if (m.length) { browseUi.manual = m; browseUi.manualKind = kind; }
}

/** Install `file` of `h` into instance `id`, or the newest version that fits it (from the highest-priority
 *  source that has one) when `file` is null. Toasts what happened; throws nothing. */
export async function installInto(id: string, h: Hit, kind: Kind, file: FileRef | null = null): Promise<boolean> {
  const inst = app.instances.find((i) => i.id === id);
  if (!inst) return false;
  try {
    if (!file && h.others.length) {
      const v = await api.contentVersions(inst.id, kind, refsOf(h));
      const best = [...new Set(v.versions.map((f) => f.source))].sort((a, b) => sourceRank(a) - sourceRank(b))[0];
      file = v.versions.find((f) => f.source === best) ?? null;
      if (!file) throw v.notices[0] ?? t("browse.noVersionFor", { title: h.title, minecraft: inst.minecraft });
    }
    const source = file?.source ?? h.source;
    const project = file?.project_id ?? h.id;
    const others = refsOf(h).filter((r) => r.source !== source || r.id !== project);
    const m = await api.installContent(inst.id, source, project, h.title, kind, file?.version_id ?? null, others);
    noteManual(m, kind);
    browseUi.installs++;
    toast(kind === "datapack" ? t("browse.datapackAdded", { title: h.title, name: inst.name }) : t("browse.installedIn", { title: h.title, name: inst.name }),
      false, app.view === "library" && app.selected === id ? undefined : openInstance(id));
    return true;
  } catch (e) { toast(String(e), true); return false; }
}

/** Install a modpack (a new instance), at `file` or its newest version. */
export async function installPack(h: Hit, file: FileRef | null = null): Promise<boolean> {
  try {
    const r = await api.installModpack(file?.source ?? h.source, file?.project_id ?? h.id, file?.version_id ?? null);
    await refreshInstances();
    noteManual(r.manual, "mod");
    browseUi.installs++;
    packReady(r.instance, "installed", r.manual.length, launch);
    reviewImport(r);
    return true;
  } catch (e) { toast(String(e), true); return false; }
}

/** What "New instance with this" would make for `file` (a specific version) or the newest of `versions`. */
export async function newInstanceTarget(kind: Kind, file: FileRef | null, versions: FileRef[]): Promise<{ minecraft: string; loader: LoaderKind; file: FileRef } | null> {
  if (kind === "modpack") return null;
  const releases = (await minecraftVersions()).filter((v) => v.kind === "release").map((v) => v.id);
  if (!file) return newestTarget(versions, kind, releases);
  if (isHorizonFile(file)) return { minecraft: file.game_versions[0] ?? releases[0], loader: "horizon", file };
  if (kind === "shader") return null;
  const minecraft = releases.find((r) => file.game_versions.includes(r)) ?? file.game_versions[0];
  if (!minecraft) return null;
  const loader = kind === "mod" ? LOADER_ORDER.find((l) => l !== "vanilla" && file.loaders.some((x) => x.toLowerCase() === l)) : "vanilla";
  return loader ? { minecraft, loader, file } : null;
}

/** Make an instance for `target` (named after the project), then install the file into it. */
export async function newInstanceWith(h: Hit, kind: Kind, target: { minecraft: string; loader: LoaderKind; file: FileRef }): Promise<boolean> {
  const { minecraft, loader, file } = target;
  try {
    let version: string | null = null;
    if (loader === "horizon") {
      // The newest Horizon build for this computer.
      const list = await api.horizonBuilds();
      version = list.builds[0]?.id ?? null;
      if (!version) throw t("horizon.noBuilds");
    } else if (loader !== "vanilla") {
      const lv = await api.loaderVersions(loader, minecraft);
      version = (lv.find((v) => !v.pre) ?? lv[0])?.version ?? null;
      if (!version) throw t("newInstance.unsupported", { loader: loaderLabel[loader], minecraft });
    }
    const inst = await api.createInstance(h.title, minecraft, { kind: loader, version }, randomIcon());
    await refreshInstances();
    const others = refsOf(h).filter((r) => r.source !== file.source || r.id !== file.project_id);
    const m = await api.installContent(inst.id, file.source, file.project_id, h.title, kind, file.version_id, others);
    noteManual(m, kind);
    browseUi.installs++;
    toast(t("install.created", { name: inst.name, title: h.title }), false, { label: t("common.play"), run: () => launch(inst.id) }, openInstance(inst.id));
    return true;
  } catch (e) { toast(String(e), true); return false; }
}
