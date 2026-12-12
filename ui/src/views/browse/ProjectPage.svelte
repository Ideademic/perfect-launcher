<script lang="ts" module>
  import type { ProjectPage as Page } from "../../lib/api";
  // Pages by "kind|source|id", so going back to a project, or between its source tabs, is instant.
  const pages = new Map<string, Page>();
</script>

<script lang="ts">
  // A project's page inside Browse (loaded on demand): loads each source's page (ProjectView shows it) and the
  // instances that have it. A project on several sources gets a tab per source, the highest priority one first;
  // the others load when picked. When the first one fails, the next one that works is shown, with a note.
  import { api, type FileRef, type Hit, type Instance, type InstanceFit, type Kind, type LoaderKind, type ProjectRef, type Source } from "../../lib/api";
  import { app } from "../../lib/state.svelte";
  import { browseUi, refsOf } from "../../lib/browseActions.svelte";
  import { sourceTabs } from "../../lib/browse";
  import { t } from "../../lib/i18n/index.svelte";
  import { sourceName, sourceRank } from "../../lib/sources.svelte";
  import InstanceIcon from "../../components/InstanceIcon.svelte";
  import SourceBadges from "../../components/SourceBadges.svelte";
  import VersionsList from "../../components/VersionsList.svelte";
  import ProjectView from "./ProjectView.svelte";

  let { hit, kind, inst, installed, installedHere, busy, minecraft, loader, sources = null, oninstall, onback }: {
    hit: Hit; kind: Kind;
    /** Instance mode: installs go here. */
    inst: Instance | undefined;
    /** "source:version_id" installed in `inst`. */
    installed: Set<string>;
    installedHere: boolean; busy: boolean;
    /** Browse's filters, the Versions tab's starting filters. */
    minecraft: string | null; loader: LoaderKind | null;
    /** Browse's source filter (empty or null: every source). */
    sources?: Source[] | null;
    /** Install (null: the newest fitting version); Browse decides where. */
    oninstall: (f: FileRef | null) => Promise<unknown>;
    onback: () => void;
  } = $props();

  const keyOf = (r: ProjectRef) => `${kind}|${r.source}|${r.id}`;
  let tabs = $state<ProjectRef[]>([]);
  let active = $state<Source | null>(null);
  /** Pages and errors of this project, by keyOf. */
  let shown = $state<Record<string, Page>>({});
  let errors = $state<Record<string, string>>({});
  let note = $state("");
  let fits = $state<InstanceFit[] | null>(null);
  /** Bumped per project: answers for an earlier one are ignored. */
  let gen = 0;

  /** Load one source's page; false when it failed. */
  async function load(r: ProjectRef, mine: number): Promise<boolean> {
    const k = keyOf(r);
    const known = pages.get(k);
    if (known) { shown[k] = known; return true; }
    try {
      const p = await api.projectDetails(kind, [r]);
      pages.set(k, p);
      if (pages.size > 60) pages.delete(pages.keys().next().value!);
      if (mine === gen) { shown[k] = p; delete errors[k]; }
      return true;
    } catch (e) {
      if (mine === gen) errors[k] = String(e);
      return false;
    }
  }

  $effect(() => {
    const list = sourceTabs(hit, sourceRank);
    const mine = ++gen;
    tabs = list; shown = {}; errors = {}; note = "";
    active = list[0]?.source ?? null;
    (async () => {
      // The first source that works; the ones that failed show their error when picked.
      for (const [i, r] of list.entries()) {
        if (await load(r, mine)) {
          if (mine === gen && i > 0 && active === list[0].source) {
            active = r.source;
            note = t("project.tabs.fellBack", { failed: sourceName(list[0].source), shown: sourceName(r.source) });
          }
          return;
        }
        if (mine !== gen || active !== list[0].source) return;
      }
    })();
  });
  $effect(() => {
    browseUi.installs;
    if (kind === "modpack") { fits = []; return; }
    api.compatibleInstances(kind, refsOf(hit)).then((c) => (fits = c.instances)).catch(() => (fits = []));
  });

  function pick(s: Source) {
    if (s === active) return;
    active = s;
    note = "";
    const r = tabs.find((x) => x.source === s);
    if (r && !shown[keyOf(r)]) { delete errors[keyOf(r)]; load(r, gen); }
  }

  const activeRef = $derived(tabs.find((r) => r.source === active) ?? null);
  const page = $derived(activeRef ? shown[keyOf(activeRef)] ?? null : null);
  const error = $derived(activeRef ? errors[keyOf(activeRef)] ?? "" : "");
  const haveIt = $derived((fits ?? []).filter((f) => f.installed).map((f) => ({ fit: f, inst: app.instances.find((i) => i.id === f.instance) })).filter((x) => x.inst));
  const vStartMc = $derived(inst && kind !== "modpack" ? inst.minecraft : minecraft);
  const vStartLoader = $derived(inst && kind !== "modpack" ? (kind === "mod" && inst.loader.kind !== "vanilla" ? inst.loader.kind : null) : loader);
  const installLabel = $derived(kind === "modpack" ? t("browse.installPack") : inst ? t("project.installIn", { name: inst.name }) : t("common.install"));
</script>

{#snippet versions()}
  <VersionsList {hit} {kind} {installed} oninstall={(f) => oninstall(f)} minecraft={vStartMc} loader={vStartLoader} {sources}
    action={kind === "modpack" ? t("browse.installPack") : undefined} />
{/snippet}

{#snippet mine()}
  {#if fits === null}
    <div class="empty"><m3e-loading-indicator></m3e-loading-indicator></div>
  {:else if haveIt.length === 0}
    <div class="empty">{t("project.notInstalled")}</div>
  {:else}
    {#each haveIt as { fit, inst: i } (fit.instance)}
      <div class="irow">
        <InstanceIcon instance={i!} size={44} />
        <div class="itext">
          <div class="iname">{i!.name}</div>
          <div class="imeta"><SourceBadges keys={[fit.installed!.source]} small />{fit.installed!.version_name}
            {#if fit.file && (fit.file.source !== fit.installed!.source || fit.file.version_id !== fit.installed!.version_id)} · {t("project.newer", { version: fit.file.version_name })}{/if}
          </div>
        </div>
        <m3e-button variant="text" size="small" onclick={() => { app.view = "library"; app.selected = i!.id; }}>{t("common.open")}</m3e-button>
      </div>
    {/each}
  {/if}
{/snippet}

<ProjectView {hit} {kind} {page} {error} {tabs} {active} onpick={pick} {note} {installedHere} {busy} {installLabel}
  oninstall={() => oninstall(null)} {onback} {versions}
  instances={kind !== "modpack" ? { label: haveIt.length ? t("project.yourInstancesCount", { count: haveIt.length }) : t("project.yourInstances"), body: mine } : null} />

<style>
  .empty { display: grid; place-items: center; padding: 48px; color: var(--md-sys-color-on-surface-variant); text-align: center; }
  .irow { display: flex; align-items: center; gap: 14px; padding: 10px 12px; border-radius: 18px; }
  .irow:hover { background: var(--md-sys-color-surface-container-low); }
  .itext { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 2px; }
  .iname { font-weight: 600; }
  .imeta { font-size: 12px; color: var(--md-sys-color-on-surface-variant); display: flex; align-items: center; gap: 6px; flex-wrap: wrap; }
</style>
