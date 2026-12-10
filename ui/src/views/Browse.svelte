<script lang="ts">
  import { api, openUrl, loaderLabel, kindIcon, kindFolder, kindLabel, type FileRef, type Hit, type Kind, type SearchResults, type SearchSort, type ManualDownload } from "../lib/api";
  import { app, launch, refreshInstances, toast } from "../lib/state.svelte";
  import { packReady } from "../lib/instanceActions";
  import { formatCompact, t } from "../lib/i18n/index.svelte";
  import Choice from "../components/Choice.svelte";
  import VersionsDialog from "../components/VersionsDialog.svelte";

  // The search lives in the app store, so it survives switching views.
  const b = app.browse;
  if (!b.target || !app.instances.some((i) => i.id === b.target)) b.target = app.selected ?? app.instances[0]?.id ?? "";
  // Coming from an instance's "Add content", install into that one.
  else if (app.selected && app.instances.some((i) => i.id === app.selected)) b.target = app.selected;
  let results = $state<SearchResults | null>(null);
  let loading = $state(false);
  let busy = $state<Record<string, boolean>>({});
  let installed = $state<Set<string>>(new Set());
  /** "source:version_id" of everything in the target instance. */
  let installedVersions = $state<Set<string>>(new Set());
  let manual = $state<ManualDownload[]>([]);
  /** The result whose versions dialog is open. */
  let versionsOf = $state<Hit | null>(null);
  const PAGE = 20;

  let inst = $derived(app.instances.find((i) => i.id === b.target));
  /** Only versions for the instance, unless "Show all versions" is on (or it's a modpack, which makes its own instance). */
  let filterByInstance = $derived(b.kind !== "modpack" && !!inst && !b.allVersions);

  async function refreshInstalled() {
    if (!inst) { installed = new Set(); installedVersions = new Set(); return; }
    const m = await api.listContent(inst.id);
    // Per kind: a project's data pack isn't "installed" because its mod is.
    installed = new Set(m.items.map((i) => `${i.source}:${i.project_id}:${i.kind}`));
    installedVersions = new Set(m.items.map((i) => `${i.source}:${i.version_id}`));
  }

  let timer: ReturnType<typeof setTimeout>;
  let seq = 0;
  $effect(() => {
    const q = { text: b.text, kind: b.kind, target: b.target, page: b.page, sort: b.sort, all: b.allVersions };
    clearTimeout(timer);
    timer = setTimeout(() => run(q), q.text ? 300 : 0);
  });
  $effect(() => { b.target; refreshInstalled(); });

  async function run(q: { text: string; kind: Kind; page: number; sort: SearchSort }) {
    const mine = ++seq;
    loading = true;
    try {
      const r = await api.search({
        text: q.text, kind: q.kind, offset: q.page * PAGE, limit: PAGE, sort: q.sort,
        minecraft: filterByInstance ? inst!.minecraft : null,
        loader: filterByInstance && q.kind === "mod" && inst!.loader.kind !== "vanilla" ? inst!.loader.kind : null,
      });
      if (mine === seq) results = r;
    } catch (e) { toast(String(e), true); }
    if (mine === seq) loading = false;
  }

  const key = (h: Hit) => `${h.source}:${h.id}`;
  /** Installed from either platform. */
  const isInstalled = (h: Hit) => [h, ...h.others].some((r) => installed.has(`${r.source}:${r.id}:${b.kind}`));
  /** Raw results from both sites before grouping, for paging. */
  const rawCount = (r: SearchResults) => r.hits.reduce((n, h) => n + 1 + h.others.length, 0);

  /** Install `file` of `h` (from whichever platform it's on), or the newest compatible version when null. */
  async function install(h: Hit, file: FileRef | null = null) {
    busy[key(h)] = true;
    try {
      // On both platforms: the quick install takes Modrinth's newest version,
      // and CurseForge's only when Modrinth has nothing that fits.
      if (!file && h.others.length) {
        const refs = [{ source: h.source, id: h.id }, ...h.others];
        const v = await api.contentVersions(filterByInstance ? inst!.id : null, b.kind, refs);
        file = v.versions.find((f) => f.source === "modrinth") ?? v.versions[0] ?? null;
        if (!file) throw v.notices[0] ?? (filterByInstance ? t("browse.noVersionFor", { title: h.title, minecraft: inst!.minecraft }) : t("browse.noVersion", { title: h.title }));
      }
      const source = file?.source ?? h.source;
      const project = file?.project_id ?? h.id;
      const version = file?.version_id ?? null;
      if (b.kind === "modpack") {
        const r = await api.installModpack(source, project, version);
        await refreshInstances();
        manual = r.manual;
        packReady(r.instance, "installed", r.manual.length, launch);
      } else {
        if (!inst) { toast(t("browse.pickInstance"), true); return; }
        const others = [{ source: h.source, id: h.id }, ...h.others].filter((r) => r.source !== source || r.id !== project);
        const m = await api.installContent(inst.id, source, project, h.title, b.kind, version, others);
        manual = m;
        await refreshInstalled();
        toast(b.kind === "datapack"
          ? t("browse.datapackAdded", { title: h.title, name: inst.name })
          : t("browse.installedIn", { title: h.title, name: inst.name }));
      }
    } catch (e) { toast(String(e), true); }
    finally { busy[key(h)] = false; }
  }

  const fmt = (n: number) => formatCompact(n);
</script>

<div class="page">
  <header data-tauri-drag-region>
    <m3e-heading variant="headline" size="large" emphasized>{t("nav.browse")}</m3e-heading>
    <div class="search">
      <m3e-icon variant="rounded" name="search"></m3e-icon>
      <input placeholder={t("browse.searchPlaceholder")} bind:value={b.text} oninput={() => (b.page = 0)} />
      {#if loading}<m3e-loading-indicator class="tiny"></m3e-loading-indicator>{/if}
      {#if b.text}<button class="clear" onclick={() => { b.text = ""; b.page = 0; }} aria-label={t("common.clearSearch")}><m3e-icon variant="rounded" name="close"></m3e-icon></button>{/if}
    </div>
  </header>

  <div class="filters">
    <Choice bind:value={() => b.kind, (v) => { b.kind = v; b.page = 0; }} label={t("browse.type")} options={(["mod", "modpack", "resourcepack", "shader", "datapack"] as const).map((k) => ({ value: k, label: kindLabel(k, true) }))} />
    {#if b.kind !== "modpack"}
      <label class="target">
        <span>{t("browse.installInto")}</span>
        <select bind:value={b.target} onchange={() => (b.page = 0)}>
          {#each app.instances as i}<option value={i.id}>{i.name} · {i.minecraft} {i.loader.kind === "vanilla" ? "" : loaderLabel[i.loader.kind]}</option>{/each}
        </select>
      </label>
      {#if inst}
        <label class="toggle" title={t("browse.showAllHint", { name: inst.name })}>
          <input type="checkbox" checked={b.allVersions} onchange={(e) => { b.allVersions = (e.target as HTMLInputElement).checked; b.page = 0; }} /> {t("browse.showAll")}
        </label>
      {/if}
    {/if}
    <span class="grow"></span>
    <label class="target">
      <span>{t("browse.sort")}</span>
      <select value={b.sort} onchange={(e) => { b.sort = (e.target as HTMLSelectElement).value as SearchSort; b.page = 0; }}>
        <option value="relevance">{t("browse.relevance")}</option>
        <option value="downloads">{t("browse.downloads")}</option>
        <option value="updated">{t("browse.recentlyUpdated")}</option>
      </select>
    </label>
  </div>

  {#if manual.length}
    <div class="manual">
      <m3e-icon variant="rounded" name="info"></m3e-icon>
      <div>
        <strong>{t("browse.manualTitle", { count: manual.length })}</strong> {t("browse.manualReason")}
        {t("browse.manualHow", { count: manual.length, folder: kindFolder(b.kind) })}
        <div class="links">{#each manual as m}<m3e-button variant="text" size="small" onclick={() => openUrl(m.url)}>{m.name}</m3e-button>{/each}</div>
      </div>
      <m3e-icon-button onclick={() => (manual = [])} aria-label={t("common.dismiss")}><m3e-icon variant="rounded" name="close"></m3e-icon></m3e-icon-button>
    </div>
  {/if}

  {#if results?.notices.length}
    <div class="notices">{#each results.notices as n}<div>{n}</div>{/each}</div>
  {/if}

  <div class="results">
    {#if results && results.hits.length === 0 && !loading}
      <div class="empty">{filterByInstance ? t("browse.nothingFoundFor", { minecraft: inst?.minecraft ?? "" }) : t("browse.nothingFound")}{#if filterByInstance} <button class="inline" onclick={() => (b.allVersions = true)}>{t("browse.showAll")}</button>{/if}</div>
    {/if}
    {#each results?.hits ?? [] as h (key(h))}
      {@const done = isInstalled(h)}
      <div class="hit">
        {#if h.icon}<img src={h.icon} alt="" loading="lazy" />{:else}<span class="ph"><m3e-icon variant="rounded" name={kindIcon(b.kind)}></m3e-icon></span>{/if}
        <div class="text">
          <div class="title">
            <button class="link" title={t("browse.showVersions")} onclick={() => (versionsOf = h)}>{h.title}</button>
            {#if h.others.length}
              <span class="src both" title={t("browse.onBoth")}>{t("browse.bothPlatforms")}</span>
            {:else}
              <span class="src {h.source}">{h.source === "modrinth" ? "Modrinth" : "CurseForge"}</span>
            {/if}
          </div>
          <div class="summary">{h.summary}</div>
          <div class="meta">{t("browse.byAuthor", { author: h.author })} · <m3e-icon variant="rounded" name="download"></m3e-icon> {fmt(h.downloads)}</div>
        </div>
        <m3e-button variant="text" size="small" onclick={() => (versionsOf = h)}><m3e-icon variant="rounded" slot="icon" name="history"></m3e-icon>{t("browse.versions")}</m3e-button>
        {#if done}
          <m3e-button variant="tonal" size="small" disabled><m3e-icon variant="rounded" slot="icon" name="check"></m3e-icon>{t("common.installed")}</m3e-button>
        {:else}
          <m3e-button variant="filled" size="small" disabled={busy[key(h)]} onclick={() => install(h)}>
            {#if busy[key(h)]}{t("common.installing")}{:else}<m3e-icon variant="rounded" slot="icon" name="download"></m3e-icon>{b.kind === "modpack" ? t("browse.installPack") : t("common.install")}{/if}
          </m3e-button>
        {/if}
      </div>
    {/each}
    {#if results && results.hits.length > 0}
      <div class="pager">
        <m3e-button variant="text" disabled={b.page === 0} onclick={() => b.page--}>{t("browse.previous")}</m3e-button>
        <span>{t("browse.page", { page: b.page + 1 })}</span>
        <m3e-button variant="text" disabled={rawCount(results) < PAGE} onclick={() => b.page++}>{t("common.next")}</m3e-button>
      </div>
    {/if}
  </div>
</div>

{#if versionsOf}
  {@const h = versionsOf}
  <VersionsDialog hit={h} kind={b.kind} inst={filterByInstance ? inst : undefined} installed={installedVersions}
    oninstall={(f) => install(h, f)} onclose={() => (versionsOf = null)} />
{/if}

<style>
  .page { height: 100%; display: flex; flex-direction: column; overflow: hidden; }
  header { display: flex; align-items: center; gap: 16px; padding: 28px 28px 12px; }
  header m3e-heading { flex: none; }
  .search {
    flex: 1; display: flex; align-items: center; gap: 10px; height: 56px; padding: 0 20px; border-radius: 28px;
    background: var(--md-sys-color-surface-container-high); color: var(--md-sys-color-on-surface-variant);
  }
  .search input { flex: 1; border: 0; outline: 0; background: transparent; font: inherit; font-size: 16px; color: var(--md-sys-color-on-surface); }
  .tiny { width: 28px; height: 28px; }
  .clear { border: 0; background: none; color: inherit; cursor: pointer; display: grid; place-items: center; width: 36px; height: 36px; border-radius: 18px; flex: none; }
  .clear:hover { background: var(--md-sys-color-surface-container-highest); }
  .grow { flex: 1; }
  .toggle { display: flex; align-items: center; gap: 6px; font-size: 14px; color: var(--md-sys-color-on-surface-variant); cursor: pointer; }
  .toggle input { accent-color: var(--md-sys-color-primary); width: 16px; height: 16px; }
  .inline { font: inherit; background: none; border: 0; padding: 0; color: var(--md-sys-color-primary); cursor: pointer; text-decoration: underline; }
  .filters { display: flex; gap: 16px; align-items: center; flex-wrap: wrap; padding: 4px 28px 12px; }
  .target { display: flex; align-items: center; gap: 8px; font-size: 14px; color: var(--md-sys-color-on-surface-variant); }
  .target select {
    font: inherit; height: 40px; padding: 0 12px; border-radius: 12px; border: 0;
    background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface); max-width: 280px;
  }
  .results { flex: 1; overflow: auto; padding: 0 16px 24px; display: flex; flex-direction: column; gap: 4px; }
  .hit { display: flex; gap: 16px; align-items: center; padding: 12px; border-radius: 20px; transition: background 200ms; }
  .hit:hover { background: var(--md-sys-color-surface-container-low); }
  .hit img, .ph { width: 64px; height: 64px; border-radius: 16px; flex: none; object-fit: cover; background: var(--md-sys-color-surface-container-high); }
  .ph { display: grid; place-items: center; color: var(--md-sys-color-on-surface-variant); }
  .text { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 3px; }
  .title { display: flex; align-items: center; gap: 8px; }
  .link { font: inherit; font-size: 16px; font-weight: 600; background: none; border: 0; padding: 0; cursor: pointer; color: var(--md-sys-color-on-surface); text-align: left; }
  .link:hover { text-decoration: underline; }
  .src { font-size: 11px; font-weight: 600; padding: 2px 8px; border-radius: 6px; }
  .src.modrinth { background: var(--md-sys-color-primary-container); color: var(--md-sys-color-on-primary-container); }
  .src.curseforge { background: var(--md-sys-color-tertiary-container); color: var(--md-sys-color-on-tertiary-container); }
  /* Yellow mixed with the theme's surface and text colors, so it reads in light and dark schemes. */
  .src.both {
    background: color-mix(in oklab, #ffcc00 34%, var(--md-sys-color-surface));
    color: color-mix(in oklab, #c79a00 40%, var(--md-sys-color-on-surface));
  }
  .summary { font-size: 14px; color: var(--md-sys-color-on-surface-variant); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .meta { font-size: 12px; color: var(--md-sys-color-on-surface-variant); display: flex; align-items: center; gap: 4px; --m3e-icon-size: 14px; }
  .empty { padding: 48px; text-align: center; color: var(--md-sys-color-on-surface-variant); }
  .pager { display: flex; justify-content: center; align-items: center; gap: 12px; padding: 8px; color: var(--md-sys-color-on-surface-variant); }
  .notices { margin: 0 28px 8px; padding: 10px 16px; border-radius: 16px; font-size: 13px; background: var(--md-sys-color-surface-container-high); color: var(--md-sys-color-on-surface-variant); }
  .manual {
    display: flex; gap: 12px; align-items: flex-start; margin: 0 28px 12px; padding: 16px; border-radius: 20px;
    background: var(--md-sys-color-tertiary-container); color: var(--md-sys-color-on-tertiary-container); font-size: 14px;
  }
  .links { display: flex; flex-wrap: wrap; gap: 4px; margin-top: 6px; }
</style>
