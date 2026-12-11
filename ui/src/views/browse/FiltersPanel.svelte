<script lang="ts">
  // Browse's filters (shown on the right, or in a dialog when the window is narrow). Everything defaults to
  // "everything"; in instance mode the game version and loader are the instance's.
  import { loaderLabel, JAVA_LOADERS, versionNote, type CategoryList, type Category, type LoaderKind, type Source, type VersionItem } from "../../lib/api";
  import { app } from "../../lib/state.svelte";
  import { t } from "../../lib/i18n/index.svelte";
  import { sourcesFor, sourceColor, sourceName, ON_PALETTE } from "../../lib/sources.svelte";

  let { cats, versions, locked }: { cats: CategoryList | null; versions: VersionItem[]; locked: string | null } = $props();
  const b = app.browse;

  let snapshots = $state(false);
  const horizon = $derived(b.platform === "horizon");
  const hasLoader = $derived((b.kind === "mod" || b.kind === "modpack") && !horizon);
  const searchable = $derived(sourcesFor(b.platform, b.kind));
  const shownVersions = $derived(versions.filter((v) => v.kind === "release" || snapshots || v.id === b.minecraft));
  const all = $derived(searchable.map((s) => s.key));
  const on = (s: Source) => b.sources.length === 0 || b.sources.includes(s);

  function toggleSource(s: Source) {
    const cur = all.filter(on);
    const next = cur.includes(s) ? cur.filter((x) => x !== s) : [...cur, s];
    if (next.length === 0) return; // keep at least one
    b.sources = next.length === all.length ? [] : next;
    b.page = 0;
  }
  function setLoader(l: LoaderKind | null) { b.loader = l; b.page = 0; }
  function toggleTag(s: Source, id: string) {
    const cur = b.tags[s] ?? [];
    b.tags = { ...b.tags, [s]: cur.includes(id) ? cur.filter((x) => x !== id) : [...cur, id] };
    b.page = 0;
  }
  /** Tags of a source, by group (plain categories first). */
  function groups(list: Category[]): [string | null, Category[]][] {
    const m = new Map<string | null, Category[]>();
    for (const c of list) { const g = c.group ?? null; if (!m.has(g)) m.set(g, []); m.get(g)!.push(c); }
    return [...m.entries()].sort((a, b) => (a[0] === null ? -1 : b[0] === null ? 1 : 0));
  }
  const groupName = (g: string) => {
    const k = g.toLowerCase();
    return k === "features" ? t("browse.tagGroups.features") : k === "resolutions" ? t("browse.tagGroups.resolutions")
      : k === "performance impact" ? t("browse.tagGroups.performance") : g;
  };
  const tagCount = $derived(Object.values(b.tags).reduce((n, v) => n + v.length, 0));
  const active = $derived(b.sources.length > 0 || tagCount > 0 || (!locked && (!!b.loader || !!b.minecraft)));
  function clear() {
    b.sources = []; b.tags = {}; b.page = 0;
    if (!locked) { b.loader = null; b.minecraft = null; }
  }
</script>

<div class="panel">
  <div class="phead">
    <h3>{t("browse.filters")}</h3>
    {#if active}<m3e-button variant="text" size="small" onclick={clear}>{t("browse.clearFilters")}</m3e-button>{/if}
  </div>

  {#if all.length > 1}
    <section>
      <h4>{t("browse.sources")}</h4>
      {#each searchable as s (s.key)}
        <!-- svelte-ignore a11y_label_has_associated_control -->
        <label class="check">
          <m3e-checkbox checked={on(s.key)} onchange={() => toggleSource(s.key)}></m3e-checkbox>
          <span class="dot" style:background={sourceColor(s.key)}></span>{s.name}
        </label>
      {/each}
    </section>
  {/if}

  {#if hasLoader}
    <section>
      <h4>{t("browse.loader")}</h4>
      {#if locked}<p class="hint">{t("browse.setBy", { name: locked })}</p>{/if}
      <div class="chips">
        <button class="chip" class:on={!b.loader} disabled={!!locked} onclick={() => setLoader(null)}>{t("browse.anyLoader")}</button>
        {#each JAVA_LOADERS.filter((l) => l !== "vanilla") as l}
          <button class="chip" class:on={b.loader === l} disabled={!!locked} onclick={() => setLoader(l)}>{loaderLabel[l]}</button>
        {/each}
      </div>
    </section>
  {/if}

  {#if horizon}
    <section>
      <h4>{t("browse.gameVersion")}</h4>
      <p class="hint">{t("horizon.versionFixed")}</p>
    </section>
  {:else}
  <section>
    <h4>{t("browse.gameVersion")}</h4>
    {#if locked}<p class="hint">{t("browse.setBy", { name: locked })}</p>{/if}
    <select value={b.minecraft ?? ""} disabled={!!locked} onchange={(e) => { b.minecraft = (e.target as HTMLSelectElement).value || null; b.page = 0; }}>
      <option value="">{t("browse.anyVersion")}</option>
      {#each shownVersions as v (v.id)}<option value={v.id}>{v.id}{versionNote(v)}</option>{/each}
    </select>
    {#if !locked}
      <!-- svelte-ignore a11y_label_has_associated_control -->
      <label class="check small"><m3e-checkbox checked={snapshots} onchange={(e: Event) => (snapshots = (e.currentTarget as HTMLInputElement).checked)}></m3e-checkbox>{t("newInstance.snapshots")}</label>
    {/if}
  </section>
  {/if}

  {#if cats?.sources.length}
    <section>
      <h4>{t("browse.tags")}</h4>
      <p class="hint">{t("browse.tagsHint")}</p>
      {#each cats.sources.filter((s) => all.includes(s.source) && on(s.source)) as sc (sc.source)}
        <div class="tagsource">
          <div class="srcname"><span class="pill" style:background={sourceColor(sc.source)} style:color={ON_PALETTE}>{sourceName(sc.source)}</span></div>
          {#each groups(sc.categories) as [g, list] (g)}
            {#if g}<div class="group">{groupName(g)}</div>{/if}
            <div class="chips">
              {#each list as c (c.id)}
                {@const sel = (b.tags[sc.source] ?? []).includes(c.id)}
                <button class="chip" class:on={sel} aria-pressed={sel} onclick={() => toggleTag(sc.source, c.id)}>
                  {#if sel}<m3e-icon variant="rounded" name="check"></m3e-icon>{/if}{c.name}
                </button>
              {/each}
            </div>
          {/each}
        </div>
      {/each}
    </section>
  {/if}
  {#if cats?.notices.length}<div class="notices">{#each cats.notices as n}<div>{n}</div>{/each}</div>{/if}
</div>

<style>
  .panel { display: flex; flex-direction: column; gap: 20px; padding: 4px 4px 24px; }
  .phead { display: flex; align-items: center; justify-content: space-between; gap: 8px; min-height: 36px; }
  h3 { margin: 0; font-size: 18px; font-weight: 500; }
  section { display: flex; flex-direction: column; gap: 8px; }
  h4 { margin: 0; font-size: 13px; font-weight: 600; letter-spacing: .02em; color: var(--md-sys-color-on-surface-variant); }
  .hint { margin: -2px 0 0; font-size: 12px; color: var(--md-sys-color-on-surface-variant); }
  .check { display: flex; align-items: center; gap: 10px; font-size: 14px; cursor: pointer; min-height: 32px; }
  .check m3e-checkbox { flex: none; }
  .check.small { font-size: 12px; color: var(--md-sys-color-on-surface-variant); min-height: 24px; }
  .dot { width: 10px; height: 10px; border-radius: 5px; flex: none; }
  select {
    font: inherit; height: 40px; padding: 0 12px; border-radius: 12px; border: 0; width: 100%;
    background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface);
  }
  select:disabled { opacity: .6; }
  .chips { display: flex; gap: 6px; flex-wrap: wrap; }
  .chip {
    font: inherit; font-size: 13px; font-weight: 500; height: 32px; padding: 0 12px; border-radius: 8px; cursor: pointer;
    display: inline-flex; align-items: center; gap: 4px; --m3e-icon-size: 16px;
    border: 1px solid var(--md-sys-color-outline-variant); background: transparent; color: var(--md-sys-color-on-surface-variant);
    transition: border-radius 300ms cubic-bezier(.2, 1.4, .4, 1), background 150ms;
  }
  .chip:hover:not(:disabled):not(.on) { background: var(--md-sys-color-surface-container-high); }
  .chip.on { background: var(--md-sys-color-secondary-container); color: var(--md-sys-color-on-secondary-container); border-color: transparent; border-radius: 16px; }
  .chip:disabled { cursor: default; opacity: .6; }
  .tagsource { display: flex; flex-direction: column; gap: 8px; padding-top: 4px; }
  .pill { font-size: 11px; font-weight: 600; padding: 2px 8px; border-radius: 8px; }
  .group { font-size: 12px; color: var(--md-sys-color-on-surface-variant); margin-top: 2px; }
  .notices { padding: 8px 12px; border-radius: 12px; font-size: 12px; background: var(--md-sys-color-surface-container-high); color: var(--md-sys-color-on-surface-variant); }
</style>
