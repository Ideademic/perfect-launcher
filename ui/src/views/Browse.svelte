<script lang="ts" module>
  import type { SearchResults as Results } from "../lib/api";
  // Results by query, so coming back to Browse (or from a project page) shows them at once.
  const cache = new Map<string, Results>();
  let savedScroll = 0;
</script>

<script lang="ts">
  import { tick } from "svelte";
  import { api, openUrl, kindIcon, kindFolder, kindLabel, loaderLabel, platformOf, type CategoryList, type FileRef, type Hit, type Kind, type Platform, type SearchResults, type SearchSort, type VersionItem } from "../lib/api";
  import { app, leaveInstanceMode, toast } from "../lib/state.svelte";
  import { browseUi, installInto, installPack, minecraftVersions, refsOf } from "../lib/browseActions.svelte";
  import { formatCompact, t } from "../lib/i18n/index.svelte";
  import Choice from "../components/Choice.svelte";
  import VersionsDialog from "../components/VersionsDialog.svelte";
  import InstallDialog from "../components/InstallDialog.svelte";
  import SourceBadges from "../components/SourceBadges.svelte";
  import InstanceIcon from "../components/InstanceIcon.svelte";
  import FiltersPanel from "./browse/FiltersPanel.svelte";
  // The project page and its Markdown renderer load only when a project is opened.
  const loadProject = () => import("./browse/ProjectPage.svelte");

  // The search lives in the app store, so it survives switching views.
  const b = app.browse;
  if (b.instance && !app.instances.some((i) => i.id === b.instance)) leaveInstanceMode();

  let results = $state<SearchResults | null>(null);
  let loading = $state(false);
  let busy = $state<Record<string, boolean>>({});
  /** "source:project:kind" and "source:version_id" of everything in the instance being filtered for. */
  let installed = $state<Set<string>>(new Set());
  let installedVersions = $state<Set<string>>(new Set());
  /** The result whose versions dialog is open. */
  let versionsOf = $state<Hit | null>(null);
  /** The install dialog (instances that can use it), for a project or one version. */
  let installFor = $state<{ hit: Hit; version: FileRef | null } | null>(null);
  let cats = $state<CategoryList | null>(null);
  let mcVersions = $state<VersionItem[]>([]);
  let width = $state(1200);
  let filtersOpen = $state(false);
  let list = $state<HTMLDivElement | null>(null);
  const PAGE = 20;
  const WIDE = 940;

  minecraftVersions().then((v) => (mcVersions = v)).catch(() => {});
  let inst = $derived(b.instance ? app.instances.find((i) => i.id === b.instance) : undefined);
  /** Installs go straight into the instance being filtered for (modpacks always make their own). */
  let direct = $derived(b.kind !== "modpack" && !!inst);
  let wide = $derived(width >= WIDE);
  let filterCount = $derived(b.sources.length + Object.values(b.tags).reduce((n, v) => n + v.length, 0) + (inst || b.platform === "horizon" ? 0 : (b.loader ? 1 : 0) + (b.minecraft ? 1 : 0)));
  /** Instance mode keeps the instance's game; otherwise the pill switches Java and Horizon content. */
  function setPlatform(p: Platform) {
    if (p === b.platform || (inst && platformOf(inst.loader.kind) !== p)) return;
    b.platform = p; b.sources = []; b.tags = {}; b.loader = null; b.minecraft = null; b.page = 0;
    if (p === "horizon" && b.kind === "modpack") b.kind = "mod";
  }

  let installedSeq = 0;
  async function refreshInstalled() {
    // Installs in quick succession start overlapping reloads: only the newest one counts,
    // or an older answer arriving last would turn a fresh install back into "Install".
    const mine = ++installedSeq;
    if (!inst) { installed = new Set(); installedVersions = new Set(); return; }
    const m = await api.listContent(inst.id);
    if (mine !== installedSeq) return;
    // Per kind: a project's data pack isn't "installed" because its mod is.
    installed = new Set(m.items.map((i) => `${i.source}:${i.project_id}:${i.kind}`));
    installedVersions = new Set(m.items.map((i) => `${i.source}:${i.version_id}`));
  }
  $effect(() => { b.instance; browseUi.installs; refreshInstalled().catch(() => {}); });

  // Tags for the kind (cached in Rust).
  $effect(() => {
    const kind = b.kind;
    cats = null;
    api.contentCategories(kind).then((c) => { if (kind === b.kind) cats = c; }).catch(() => {});
  });

  let timer: ReturnType<typeof setTimeout>;
  let seq = 0;
  $effect(() => {
    const hasLoader = (b.kind === "mod" || b.kind === "modpack") && b.platform === "java";
    // Only tags of sources that are searched, and only for this kind's sources.
    const tags = Object.fromEntries(Object.entries(b.tags).filter(([s, v]) => v.length && (b.sources.length === 0 || b.sources.includes(s as never))));
    const q = {
      text: b.text, kind: b.kind, offset: b.page * PAGE, limit: PAGE, sort: b.sort,
      minecraft: b.minecraft, loader: hasLoader ? b.loader : null,
      sources: b.sources.length ? [...b.sources] : null, categories: tags, platform: b.platform,
    };
    clearTimeout(timer);
    const key = JSON.stringify(q);
    const hit = cache.get(key);
    if (hit) { results = hit; loading = false; seq++; return; }
    timer = setTimeout(() => run(q, key), q.text ? 300 : 0);
  });

  async function run(q: Parameters<typeof api.search>[0], key: string) {
    const mine = ++seq;
    loading = true;
    try {
      const r = await api.search(q);
      cache.set(key, r);
      if (cache.size > 60) cache.delete(cache.keys().next().value!);
      if (mine === seq) results = r;
    } catch (e) { toast(String(e), true); }
    if (mine === seq) loading = false;
  }

  const key = (h: Hit) => `${h.source}:${h.id}`;
  /** Installed (from any of its sources) in the instance being filtered for. */
  const isInstalled = (h: Hit) => [h, ...h.others].some((r) => installed.has(`${r.source}:${r.id}:${b.kind}`));

  /** Install: modpacks make an instance; in instance mode straight into it; otherwise pick an instance. */
  async function install(h: Hit, file: FileRef | null = null) {
    if (b.kind === "modpack") {
      busy[key(h)] = true;
      await installPack(h, file);
      busy[key(h)] = false;
    } else if (direct) {
      busy[key(h)] = true;
      // Shown as installed right away; the reload that follows confirms it.
      if (await installInto(inst!.id, h, b.kind, file)) installed = new Set([...installed, `${h.source}:${h.id}:${b.kind}`]);
      busy[key(h)] = false;
    } else installFor = { hit: h, version: file };
  }

  async function openProject(h: Hit) {
    savedScroll = list?.scrollTop ?? 0;
    b.project = h;
  }
  async function closeProject() {
    b.project = null;
    await tick();
    if (list) list.scrollTop = savedScroll;
  }

  // Tags are per kind: another kind starts without any.
  function setKind(k: Kind) { if (k !== b.kind) b.tags = {}; b.kind = k; b.page = 0; }
  // Horizon modpacks can't be installed yet, so Horizon Content has no Modpacks.
  const kinds = $derived((["mod", "modpack", "resourcepack", "shader", "datapack"] as const).filter((k) => (!inst && b.platform === "java") || k !== "modpack").map((k) => ({ value: k, label: kindLabel(k, true) })));
  const fmt = (n: number) => formatCompact(n);
</script>

<div class="page" bind:clientWidth={width}>
  {#if b.project}
    {#await loadProject()}
      <div class="center"><m3e-loading-indicator></m3e-loading-indicator></div>
    {:then { default: ProjectPage }}
      {@const h = b.project}
      <ProjectPage hit={h} kind={b.kind} {inst} installed={installedVersions} installedHere={direct && isInstalled(h)} busy={!!busy[key(h)]}
        minecraft={b.minecraft} loader={b.loader} sources={b.sources} oninstall={(f) => install(h, f)} onback={closeProject} />
    {/await}
  {/if}

  <div class="browse" hidden={!!b.project}>
    <header data-tauri-drag-region>
      <m3e-heading variant="headline" size="large" emphasized>{t("nav.browse")}</m3e-heading>
      <div class="platform" role="radiogroup" aria-label={t("horizon.contentFor")}>
        {#each [["java", t("horizon.javaContent")], ["horizon", t("horizon.horizonContent")]] as [p, label] (p)}
          <button role="radio" aria-checked={b.platform === p} class:on={b.platform === p} disabled={!!inst && platformOf(inst.loader.kind) !== p}
                  title={inst && platformOf(inst.loader.kind) !== p ? t("horizon.lockedByInstance", { name: inst.name }) : undefined}
                  onclick={() => setPlatform(p as Platform)}>{label}</button>
        {/each}
      </div>
      <div class="search">
        <m3e-icon variant="rounded" name="search"></m3e-icon>
        <input placeholder={t("browse.searchPlaceholder")} bind:value={b.text} oninput={() => (b.page = 0)} />
        {#if loading}<m3e-loading-indicator class="tiny"></m3e-loading-indicator>{/if}
        {#if b.text}<button class="clear" onclick={() => { b.text = ""; b.page = 0; }} aria-label={t("common.clearSearch")}><m3e-icon variant="rounded" name="close"></m3e-icon></button>{/if}
      </div>
      {#if !wide}
        <m3e-button variant="tonal" onclick={() => (filtersOpen = true)}>
          <m3e-icon variant="rounded" slot="icon" name="tune"></m3e-icon>{t("browse.filters")}{#if filterCount} <span class="count">{filterCount}</span>{/if}
        </m3e-button>
      {/if}
    </header>

    <div class="bar">
      <Choice bind:value={() => b.kind, setKind} label={t("browse.type")} options={kinds} />
      <span class="grow"></span>
      <label class="sort">
        <span>{t("browse.sort")}</span>
        <select value={b.sort} onchange={(e) => { b.sort = (e.target as HTMLSelectElement).value as SearchSort; b.page = 0; }}>
          <option value="relevance">{t("browse.relevance")}</option>
          <option value="downloads">{t("browse.downloads")}</option>
          <option value="updated">{t("browse.recentlyUpdated")}</option>
        </select>
      </label>
    </div>

    {#if inst}
      <div class="for">
        <InstanceIcon instance={inst} size={36} />
        <div class="fortext">
          <strong>{t("browse.filteringFor", { name: inst.name })}</strong>
          <span>{inst.loader.kind === "vanilla" ? t("install.vanillaTarget", { minecraft: inst.minecraft }) : t("install.loaderTarget", { minecraft: inst.minecraft, loader: loaderLabel[inst.loader.kind] })} · {t("browse.installsGoThere")}</span>
        </div>
        <m3e-icon-button onclick={leaveInstanceMode} aria-label={t("browse.leaveInstance", { name: inst.name })} title={t("browse.leaveInstance", { name: inst.name })}><m3e-icon variant="rounded" name="close"></m3e-icon></m3e-icon-button>
      </div>
    {/if}

    {#if browseUi.manual.length}
      <div class="manual">
        <m3e-icon variant="rounded" name="info"></m3e-icon>
        <div>
          <strong>{t("browse.manualTitle", { count: browseUi.manual.length })}</strong> {t("browse.manualReason")}
          {t("browse.manualHow", { count: browseUi.manual.length, folder: kindFolder(browseUi.manualKind, b.platform) })}
          <div class="links">{#each browseUi.manual as m}<m3e-button variant="text" size="small" onclick={() => openUrl(m.url)}>{m.name}</m3e-button>{/each}</div>
        </div>
        <m3e-icon-button onclick={() => (browseUi.manual = [])} aria-label={t("common.dismiss")}><m3e-icon variant="rounded" name="close"></m3e-icon></m3e-icon-button>
      </div>
    {/if}

    <div class="body" class:wide>
      <div class="results" bind:this={list}>
        {#if b.platform === "horizon" && !inst}
          <div class="hzinfo">
            <m3e-icon variant="rounded" name="info"></m3e-icon>
            <span>{b.kind === "resourcepack" ? t("horizon.browseResourcePacks") : t("horizon.browseIntro")}</span>
          </div>
        {/if}
        {#if results?.notices.length}
          <div class="notices">{#each results.notices as n}<div>{n}</div>{/each}</div>
        {/if}
        {#if results && results.hits.length === 0 && !loading}
          <div class="empty">
            {b.minecraft ? t("browse.nothingFoundFor", { minecraft: b.minecraft }) : t("browse.nothingFound")}
            {#if filterCount && !inst}<button class="inline" onclick={() => { b.sources = []; b.tags = {}; b.loader = null; b.minecraft = null; b.page = 0; }}>{t("browse.clearFilters")}</button>{/if}
            {#if inst}<button class="inline" onclick={leaveInstanceMode}>{t("browse.showEverything")}</button>{/if}
          </div>
        {/if}
        {#each results?.hits ?? [] as h (key(h))}
          {@const done = direct && isInstalled(h)}
          <!-- svelte-ignore a11y_click_events_have_key_events -->
          <div class="hit" role="link" tabindex="0" onclick={() => openProject(h)} onkeydown={(e) => e.key === "Enter" && e.target === e.currentTarget && openProject(h)}>
            {#if h.icon}<img src={h.icon} alt="" loading="lazy" />{:else}<span class="ph"><m3e-icon variant="rounded" name={kindIcon(b.kind)}></m3e-icon></span>{/if}
            <div class="text">
              <div class="title"><span class="name">{h.title}</span><SourceBadges keys={[h.source, ...h.others.map((o) => o.source)]} />
                {#if b.platform === "horizon" && b.kind === "resourcepack"}<span class="tag">{h.platform === "horizon" ? t("horizon.horizonPack") : t("horizon.javaPack")}</span>{/if}
                {#if h.native}<span class="tag build" title={t("horizon.nativeHint")}><m3e-icon variant="rounded" name="build"></m3e-icon>{t("horizon.needsBuilding")}</span>{/if}
              </div>
              <div class="summary">{h.summary}</div>
              <div class="meta">{#if h.author}{t("browse.byAuthor", { author: h.author })}{/if}{#if h.downloads || h.platform !== "horizon"}{#if h.author}{" · "}{/if}<m3e-icon variant="rounded" name="download"></m3e-icon> {fmt(h.downloads)}{/if}</div>
            </div>
            <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
            <div class="actions" onclick={(e) => e.stopPropagation()}>
              <m3e-button variant="text" size="small" onclick={() => (versionsOf = h)}><m3e-icon variant="rounded" slot="icon" name="history"></m3e-icon>{t("browse.versions")}</m3e-button>
              {#if done}
                <m3e-button variant="tonal" size="small" disabled><m3e-icon variant="rounded" slot="icon" name="check"></m3e-icon>{t("common.installed")}</m3e-button>
              {:else}
                <m3e-button variant="filled" size="small" disabled={busy[key(h)]} onclick={() => install(h)}>
                  {#if busy[key(h)]}{t("common.installing")}{:else}<m3e-icon variant="rounded" slot="icon" name="download"></m3e-icon>{b.kind === "modpack" ? t("browse.installPack") : t("common.install")}{/if}
                </m3e-button>
              {/if}
            </div>
          </div>
        {/each}
        {#if results && results.hits.length > 0 && (b.page > 0 || results.has_more)}
          <div class="pager">
            <m3e-button variant="text" disabled={b.page === 0} onclick={() => b.page--}>{t("browse.previous")}</m3e-button>
            <span>{t("browse.page", { page: b.page + 1 })}</span>
            <m3e-button variant="text" disabled={!results.has_more} onclick={() => b.page++}>{t("common.next")}</m3e-button>
          </div>
        {/if}
      </div>
      {#if wide}
        <div class="side"><FiltersPanel {cats} versions={mcVersions} locked={inst?.name ?? null} /></div>
      {/if}
    </div>
  </div>
</div>

<svelte:window onkeydown={(e) => { if (e.key === "Escape" && filtersOpen) filtersOpen = false; }} />
{#if filtersOpen && !wide}
  <div class="scrim" onclick={() => (filtersOpen = false)} role="presentation"></div>
  <div class="sheet" role="dialog" aria-modal="true" aria-label={t("browse.filters")}>
    <div class="sheetbody"><FiltersPanel {cats} versions={mcVersions} locked={inst?.name ?? null} /></div>
    <div class="sheetactions"><m3e-button variant="filled" onclick={() => (filtersOpen = false)}>{t("common.done")}</m3e-button></div>
  </div>
{/if}

{#if versionsOf}
  {@const h = versionsOf}
  <VersionsDialog hit={h} kind={b.kind} inst={direct ? inst : undefined} installed={direct ? installedVersions : new Set()}
    minecraft={b.minecraft} loader={b.kind === "mod" || b.kind === "modpack" ? b.loader : null} sources={b.sources}
    oninstall={(f) => install(h, f)} onclose={() => (versionsOf = null)} />
{/if}

{#if installFor}
  <InstallDialog hit={installFor.hit} kind={b.kind} version={installFor.version} onclose={() => (installFor = null)} />
{/if}

<style>
  .page { height: 100%; display: flex; flex-direction: column; overflow: hidden; }
  .center { flex: 1; display: grid; place-items: center; }
  .browse { height: 100%; display: flex; flex-direction: column; overflow: hidden; }
  .browse[hidden] { display: none; }
  header { display: flex; align-items: center; gap: 16px; padding: 28px 28px 12px; }
  header m3e-heading { flex: none; }
  /* Same height as the title: two choices, one on. */
  .platform { flex: none; display: flex; height: 44px; padding: 4px; gap: 2px; border-radius: 22px; background: var(--md-sys-color-surface-container-high); }
  .platform button {
    font: inherit; font-size: 15px; font-weight: 500; border: 0; border-radius: 18px; padding: 0 16px; cursor: pointer;
    background: transparent; color: var(--md-sys-color-on-surface-variant); transition: background 200ms, color 200ms;
  }
  .platform button.on { background: var(--md-sys-color-secondary-container); color: var(--md-sys-color-on-secondary-container); }
  .platform button:disabled:not(.on) { opacity: .45; cursor: default; }
  .hzinfo { display: flex; gap: 10px; align-items: center; margin: 0 12px 8px; padding: 10px 16px; border-radius: 16px; font-size: 13px;
    background: var(--md-sys-color-surface-container-high); color: var(--md-sys-color-on-surface-variant); }
  .tag { display: inline-flex; align-items: center; gap: 4px; font-size: 11px; font-weight: 600; padding: 2px 8px; border-radius: 8px;
    background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface-variant); --m3e-icon-size: 14px; }
  .tag.build { background: var(--md-sys-color-tertiary-container); color: var(--md-sys-color-on-tertiary-container); }
  .search {
    flex: 1; display: flex; align-items: center; gap: 10px; height: 56px; padding: 0 20px; border-radius: 28px; min-width: 0;
    background: var(--md-sys-color-surface-container-high); color: var(--md-sys-color-on-surface-variant);
  }
  .search input { flex: 1; min-width: 0; border: 0; outline: 0; background: transparent; font: inherit; font-size: 16px; color: var(--md-sys-color-on-surface); }
  .tiny { width: 28px; height: 28px; }
  .clear { border: 0; background: none; color: inherit; cursor: pointer; display: grid; place-items: center; width: 36px; height: 36px; border-radius: 18px; flex: none; }
  .clear:hover { background: var(--md-sys-color-surface-container-highest); }
  .count { display: inline-grid; place-items: center; min-width: 20px; height: 20px; padding: 0 6px; margin-left: 4px; border-radius: 10px; font-size: 12px; background: var(--md-sys-color-primary); color: var(--md-sys-color-on-primary); }
  .grow { flex: 1; }
  .bar { display: flex; gap: 16px; align-items: center; flex-wrap: wrap; padding: 4px 28px 12px; }
  .sort { display: flex; align-items: center; gap: 8px; font-size: 14px; color: var(--md-sys-color-on-surface-variant); }
  .sort select {
    font: inherit; height: 40px; padding: 0 12px; border-radius: 12px; border: 0;
    background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface);
  }
  .for {
    display: flex; align-items: center; gap: 12px; margin: 0 28px 12px; padding: 8px 8px 8px 10px; border-radius: 24px;
    background: var(--md-sys-color-secondary-container); color: var(--md-sys-color-on-secondary-container);
    --m3e-icon-button-icon-color: var(--md-sys-color-on-secondary-container);
  }
  .fortext { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 1px; font-size: 14px; }
  .fortext span { font-size: 12px; opacity: .85; }
  .body { flex: 1; min-height: 0; display: flex; gap: 8px; padding-right: 0; }
  .body.wide { padding-right: 20px; }
  .results { flex: 1; min-width: 0; overflow: auto; padding: 0 16px 24px; display: flex; flex-direction: column; gap: 4px; }
  .side { flex: none; width: 300px; overflow: auto; padding: 0 8px 0 12px; border-left: 1px solid var(--md-sys-color-outline-variant); }
  .hit { display: flex; gap: 16px; align-items: center; padding: 12px; border-radius: 20px; transition: background 200ms; cursor: pointer; }
  .hit:hover, .hit:focus-visible { background: var(--md-sys-color-surface-container-low); outline: none; }
  .hit img, .ph { width: 64px; height: 64px; border-radius: 16px; flex: none; object-fit: cover; background: var(--md-sys-color-surface-container-high); }
  .ph { display: grid; place-items: center; color: var(--md-sys-color-on-surface-variant); }
  .text { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 3px; }
  .title { display: flex; align-items: center; gap: 6px; flex-wrap: wrap; }
  .name { font-size: 16px; font-weight: 600; }
  .hit:hover .name { text-decoration: underline; }
  .summary { font-size: 14px; color: var(--md-sys-color-on-surface-variant); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .meta { font-size: 12px; color: var(--md-sys-color-on-surface-variant); display: flex; align-items: center; gap: 4px; --m3e-icon-size: 14px; }
  .actions { display: flex; align-items: center; gap: 4px; flex: none; }
  .empty { padding: 48px; text-align: center; color: var(--md-sys-color-on-surface-variant); display: flex; flex-direction: column; gap: 8px; align-items: center; }
  .inline { font: inherit; background: none; border: 0; padding: 0; color: var(--md-sys-color-primary); cursor: pointer; text-decoration: underline; }
  .pager { display: flex; justify-content: center; align-items: center; gap: 12px; padding: 8px; color: var(--md-sys-color-on-surface-variant); }
  .notices { margin: 0 12px 8px; padding: 10px 16px; border-radius: 16px; font-size: 13px; background: var(--md-sys-color-surface-container-high); color: var(--md-sys-color-on-surface-variant); }
  .manual {
    display: flex; gap: 12px; align-items: flex-start; margin: 0 28px 12px; padding: 16px; border-radius: 20px;
    background: var(--md-sys-color-tertiary-container); color: var(--md-sys-color-on-tertiary-container); font-size: 14px;
  }
  .links { display: flex; flex-wrap: wrap; gap: 4px; margin-top: 6px; }
  .scrim { position: fixed; inset: 0; background: rgb(0 0 0 / .32); animation: fade 200ms; z-index: 10; }
  .sheet {
    position: fixed; z-index: 11; top: 8px; right: 8px; bottom: 8px; width: min(380px, calc(100vw - 32px)); border-radius: 28px;
    background: var(--md-sys-color-surface-container-low); color: var(--md-sys-color-on-surface);
    display: flex; flex-direction: column; animation: slide 350ms cubic-bezier(.2, 1, .4, 1); box-shadow: 0 8px 32px rgb(0 0 0 / .25);
  }
  .sheetbody { flex: 1; overflow: auto; padding: 20px 20px 0; }
  .sheetactions { display: flex; justify-content: flex-end; padding: 12px 20px 16px; }
  @keyframes fade { from { opacity: 0; } }
  @keyframes slide { from { transform: translateX(40px); opacity: 0; } }
</style>
