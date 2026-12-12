<script lang="ts">
  // A project's versions from every source it's on, one page at a time, with their own filters (game version,
  // loader, sources) and expandable changelogs. Used by the versions dialog and the project page's Versions tab.
  // Big projects (JEI: thousands of versions) are paged by the engine, which keeps what it fetched, so paging
  // and filter changes are cheap; only one page of rows is ever rendered.
  // Shared with Perfect Source Tool's "Preview in Browse" (which passes `load`, `changelog` and no installs), so it
  // reads source names and colors from sourceLook and never the launcher's store.
  import { api, loaderLabel, JAVA_LOADERS, openUrl, type FileRef, type Hit, type Kind, type LoaderKind, type RichText, type Source, type VersionItem, type VersionPage, type VersionQuery } from "../lib/api";
  import { minecraftVersions, refsOf } from "../lib/browse";
  import { t, formatDate } from "../lib/i18n/index.svelte";
  import { ordered, sourceLook } from "../lib/sourceLook";
  import SourceBadges from "./SourceBadges.svelte";

  let { hit, kind, installed, oninstall, action, busyText, installedText, minecraft = null, loader = null, sources = null,
        load = api.contentVersionsPage, changelog = (f: FileRef) => api.versionChangelog(f.source, f.project_id, f.version_id), noInstall = false }: {
    hit: Hit; kind: Kind;
    /** "source:version_id" of what's installed where an install would go. */
    installed: Set<string>;
    oninstall: (f: FileRef) => Promise<unknown>;
    action?: string; busyText?: string; installedText?: string;
    /** Starting filters (everything when null): Browse's filters, or the instance's version and loader. */
    minecraft?: string | null; loader?: LoaderKind | null; sources?: Source[] | null;
    /** Where pages and changelogs come from (default: the launcher's sources). */
    load?: (q: VersionQuery) => Promise<VersionPage>;
    changelog?: (f: FileRef) => Promise<RichText | null>;
    /** No install buttons (a preview). */
    noInstall?: boolean;
  } = $props();
  const look = sourceLook();
  const byPriority = <T extends string>(keys: T[]) => ordered(look, keys);

  const PER_PAGE = 30;
  const hasLoader = $derived(kind === "mod" || kind === "modpack");
  const sourcesHere = $derived(byPriority([hit.source, ...hit.others.map((o) => o.source)]));

  // svelte-ignore state_referenced_locally
  let mc = $state<string>(minecraft ?? "");
  // svelte-ignore state_referenced_locally
  let ld = $state<LoaderKind | "">(loader && loader !== "vanilla" ? loader : "");
  /** Sources picked (empty: all). Browse's source filter carries in when it leaves some of this project's out. */
  // svelte-ignore state_referenced_locally
  let srcs = $state<Source[]>(startSources());
  let page = $state(0);
  let list = $state<VersionPage | null>(null);
  let loading = $state(false);
  let error = $state("");
  let busy = $state<string | null>(null);
  let mcVersions = $state<VersionItem[]>([]);
  minecraftVersions().then((v) => (mcVersions = v)).catch(() => {});
  /** What the project has (every source's game versions and loaders), once an answer has all of it. */
  let options = $state<{ game_versions: Set<string>; loaders: Set<string> } | null>(null);
  let scroller = $state<HTMLElement | null>(null);

  function startSources(): Source[] {
    const here = byPriority([hit.source, ...hit.others.map((o) => o.source)]);
    const picked = here.filter((s) => sources?.includes(s));
    return sources?.length && picked.length && picked.length < here.length ? picked : [];
  }

  // Releases (only ones the project has, once that's known), plus the chosen version when it's a snapshot.
  const mcOptions = $derived(mcVersions.filter((v) => (v.kind === "release" && (!options || options.game_versions.has(v.id))) || v.id === mc));
  const loaderOptions = $derived(JAVA_LOADERS.filter((l) => l !== "vanilla" && (!options || options.loaders.has(l) || l === ld)));
  const filtered = $derived(!!(mc || (hasLoader && ld) || srcs.length));
  const pages = $derived(list ? Math.max(1, Math.ceil(list.total / list.per_page)) : 1);
  const srcOn = (s: Source) => srcs.length === 0 || srcs.includes(s);

  // Changing a filter goes back to the first page.
  function setMc(v: string) { mc = v; page = 0; }
  function setLd(v: string) { ld = v as LoaderKind | ""; page = 0; }
  function toggleSource(s: Source) {
    const cur = sourcesHere.filter(srcOn);
    const next = cur.includes(s) ? cur.filter((x) => x !== s) : [...cur, s];
    if (next.length === 0) return; // keep at least one
    srcs = next.length === sourcesHere.length ? [] : byPriority(next);
    page = 0;
  }
  function go(p: number) { page = Math.max(0, p); scroller?.scrollTo({ top: 0 }); }

  const cache = new Map<string, VersionPage>();
  let seq = 0;
  $effect(() => {
    const query = { refs: refsOf(hit), kind, minecraft: mc || null, loader: hasLoader && ld ? ld : null, sources: [...srcs], page, per_page: PER_PAGE };
    const key = JSON.stringify(query);
    const n = ++seq;
    error = "";
    const show = (r: VersionPage) => {
      list = r; loading = false;
      if (r.options_complete && r.game_versions.length) options = { game_versions: new Set(r.game_versions), loaders: new Set(r.loaders.map((l) => l.toLowerCase())) };
    };
    const known = cache.get(key);
    if (known) { show(known); return; }
    loading = true; // the last page stays on screen, dimmed, until this one arrives
    load(query)
      .then((r) => { cache.set(key, r); if (n === seq) show(r); })
      .catch((e) => { if (n === seq) { error = String(e); loading = false; } });
  });

  const shown = $derived(list?.versions ?? []);

  const vkey = (f: FileRef) => `${f.source}:${f.version_id}`;
  function date(s: string) {
    const d = new Date(s);
    return isNaN(+d) ? "" : formatDate(d, { year: "numeric", month: "short", day: "numeric" });
  }
  function detail(f: FileRef) {
    const loaders = f.loaders.filter((l) => l !== "datapack").map((l) => loaderLabel[l as LoaderKind] ?? l).join(", ");
    const v = f.game_versions.length > 3 ? `${f.game_versions.slice(0, 3).join(", ")} +${f.game_versions.length - 3}` : f.game_versions.join(", ");
    return [v, loaders].filter(Boolean).join(" · ");
  }
  async function install(f: FileRef) {
    busy = vkey(f);
    try { await oninstall(f); } finally { busy = null; }
  }

  // ---------- changelogs (rendered by richText, loaded on demand) ----------
  let open = $state<Record<string, string | null | undefined>>({});
  let rich: Promise<typeof import("../lib/richText")> | null = null;
  async function toggle(f: FileRef) {
    const k = vkey(f);
    if (k in open) { delete open[k]; return; }
    open[k] = undefined;
    try {
      const [c, r] = await Promise.all([changelog(f), (rich ??= import("../lib/richText"))]);
      if (k in open) open[k] = c ? r.renderRich(c.text, c.format, f.source === "curseforge" ? "https://www.curseforge.com" : null) : null;
    } catch (e) { if (k in open) open[k] = null; error = String(e); }
  }
  function clicks(e: MouseEvent) {
    const a = (e.target as Element | null)?.closest?.("a");
    if (!a) return;
    e.preventDefault();
    const href = a.getAttribute("data-href");
    if (href) openUrl(href);
  }
</script>

<div class="filters">
  <label class="sel">
    <span>{t("browse.gameVersion")}</span>
    <select value={mc} onchange={(e) => setMc((e.target as HTMLSelectElement).value)}>
      <option value="">{t("browse.anyVersion")}</option>
      {#each mcOptions as v (v.id)}<option value={v.id}>{v.id}</option>{/each}
      {#if mc && !mcOptions.some((v) => v.id === mc)}<option value={mc}>{mc}</option>{/if}
    </select>
  </label>
  {#if hasLoader}
    <label class="sel">
      <span>{t("browse.loader")}</span>
      <select value={ld} onchange={(e) => setLd((e.target as HTMLSelectElement).value)}>
        <option value="">{t("browse.anyLoader")}</option>
        {#each loaderOptions as l}<option value={l}>{loaderLabel[l]}</option>{/each}
      </select>
    </label>
  {/if}
  {#if sourcesHere.length > 1}
    <div class="chips" role="group" aria-label={t("browse.sources")}>
      {#each sourcesHere as s (s)}
        {@const on = srcOn(s)}
        <button class="chip" class:on aria-pressed={on} onclick={() => toggleSource(s)}>
          {#if on}<m3e-icon variant="rounded" name="check"></m3e-icon>{:else}<span class="dot" style:background={look.color(s)}></span>{/if}{look.name(s)}
        </button>
      {/each}
    </div>
  {/if}
  <span class="count">{#if list}{list.total_exact ? t("versions.count", { count: list.total }) : t("versions.countAtLeast", { count: list.total })}{/if}</span>
</div>

{#if list?.notices.length}<div class="notices">{#each list.notices as n}<div>{n}</div>{/each}</div>{/if}

<div class="versions" class:loading={loading && !!list} bind:this={scroller} aria-busy={loading}>
  {#if error && !list}
    <div class="empty">{error}</div>
  {:else if !list}
    <div class="empty"><m3e-loading-indicator></m3e-loading-indicator></div>
  {:else if shown.length === 0}
    <div class="empty">{filtered ? t("versions.noneMatch") : t("versions.none")}</div>
  {:else}
    {#each shown as f (vkey(f))}
      {@const isIn = installed.has(vkey(f))}
      {@const k = vkey(f)}
      <div class="ver" class:expanded={k in open}>
        <div class="row">
          <div class="vtext">
            <div class="vname"><SourceBadges keys={[f.source]} /><span class="name" title={f.filename}>{f.version_name}</span></div>
            <div class="vmeta">
              {date(f.published)}{#if detail(f)} · {detail(f)}{/if}
              {#if !f.url}· <m3e-icon variant="rounded" name="open_in_new"></m3e-icon> {t("versions.websiteOnly")}{/if}
            </div>
          </div>
          <m3e-button variant="text" size="small" onclick={() => toggle(f)} aria-expanded={k in open}>
            <m3e-icon variant="rounded" slot="icon" name={k in open ? "expand_less" : "notes"}></m3e-icon>{k in open ? t("versions.hideChangelog") : t("versions.changelog")}
          </m3e-button>
          {#if noInstall}<!-- a preview: nothing to install into -->
          {:else if isIn}
            <m3e-button variant="tonal" size="small" disabled><m3e-icon variant="rounded" slot="icon" name="check"></m3e-icon>{installedText ?? t("common.installed")}</m3e-button>
          {:else}
            <m3e-button variant="outlined" size="small" disabled={busy !== null} onclick={() => install(f)}>
              {#if busy === k}{busyText ?? t("common.installing")}{:else}<m3e-icon variant="rounded" slot="icon" name="download"></m3e-icon>{action ?? t("common.install")}{/if}
            </m3e-button>
          {/if}
        </div>
        {#if k in open}
          <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
          <div class="changelog rich" onclick={clicks}>
            {#if open[k] === undefined}<m3e-loading-indicator class="tiny"></m3e-loading-indicator>
            {:else if open[k] === null}<span class="muted">{t("versions.noChangelog")}</span>
            {:else}{@html open[k]}{/if}
          </div>
        {/if}
      </div>
    {/each}
  {/if}
</div>

{#if list && (page > 0 || list.has_more)}
  <div class="pager">
    <m3e-icon-button disabled={page === 0 || loading} onclick={() => go(0)} aria-label={t("versions.firstPage")} title={t("versions.firstPage")}>
      <m3e-icon variant="rounded" name="first_page"></m3e-icon>
    </m3e-icon-button>
    <m3e-button variant="text" disabled={page === 0 || loading} onclick={() => go(page - 1)}>
      <m3e-icon variant="rounded" slot="icon" name="chevron_left"></m3e-icon>{t("browse.previous")}
    </m3e-button>
    <span class="pnum">{list.total_exact ? t("versions.pageOf", { page: page + 1, pages }) : t("browse.page", { page: page + 1 })}</span>
    <m3e-button variant="text" disabled={!list.has_more || loading} onclick={() => go(page + 1)}>
      {t("common.next")}<m3e-icon variant="rounded" slot="trailing-icon" name="chevron_right"></m3e-icon>
    </m3e-button>
    {#if list.total_exact}
      <m3e-icon-button disabled={!list.has_more || loading} onclick={() => go(pages - 1)} aria-label={t("versions.lastPage")} title={t("versions.lastPage")}>
        <m3e-icon variant="rounded" name="last_page"></m3e-icon>
      </m3e-icon-button>
    {/if}
  </div>
{/if}

<style>
  .filters { display: flex; flex-wrap: wrap; align-items: center; gap: 8px 12px; padding: 0 8px; }
  .sel { display: flex; align-items: center; gap: 6px; font-size: 13px; color: var(--md-sys-color-on-surface-variant); }
  .sel select {
    font: inherit; height: 36px; padding: 0 10px; border-radius: 12px; border: 0; max-width: 200px;
    background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface);
  }
  .chips { display: flex; gap: 6px; flex-wrap: wrap; }
  .chip {
    font: inherit; font-size: 13px; font-weight: 500; height: 32px; padding: 0 12px; border-radius: 8px; cursor: pointer;
    display: inline-flex; align-items: center; gap: 6px; --m3e-icon-size: 16px;
    border: 1px solid var(--md-sys-color-outline-variant); background: transparent; color: var(--md-sys-color-on-surface-variant);
    transition: border-radius 300ms cubic-bezier(.2, 1.4, .4, 1), background 150ms;
  }
  .chip:hover:not(.on) { background: var(--md-sys-color-surface-container-highest); }
  .chip.on { background: var(--md-sys-color-secondary-container); color: var(--md-sys-color-on-secondary-container); border-color: transparent; border-radius: 16px; }
  .dot { width: 10px; height: 10px; border-radius: 5px; flex: none; }
  .count { margin-left: auto; font-size: 12px; color: var(--md-sys-color-on-surface-variant); }
  .notices { margin: 0 8px; padding: 8px 14px; border-radius: 14px; font-size: 13px; background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface-variant); }
  .versions { flex: 1; min-height: 120px; overflow: auto; display: flex; flex-direction: column; gap: 2px; transition: opacity 150ms; }
  .versions.loading { opacity: .5; pointer-events: none; }
  .empty { display: grid; place-items: center; padding: 32px; color: var(--md-sys-color-on-surface-variant); font-size: 14px; text-align: center; }
  .ver { border-radius: 16px; transition: background 200ms; }
  .ver:hover, .ver.expanded { background: var(--md-sys-color-surface-container-highest); }
  .row { display: flex; align-items: center; gap: 8px; padding: 8px 8px 8px 12px; }
  .vtext { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 2px; }
  .vname { display: flex; align-items: center; gap: 8px; min-width: 0; }
  .name { font-size: 14px; font-weight: 600; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; user-select: text; }
  .vmeta { font-size: 12px; color: var(--md-sys-color-on-surface-variant); display: flex; align-items: center; gap: 4px; flex-wrap: wrap; --m3e-icon-size: 13px; }
  .changelog { padding: 0 16px 14px; font-size: 13px; }
  .muted { color: var(--md-sys-color-on-surface-variant); }
  .tiny { width: 28px; height: 28px; }
  .pager { display: flex; align-items: center; justify-content: center; gap: 4px; padding: 4px 8px 0; flex: none; }
  .pnum { min-width: 110px; text-align: center; font-size: 13px; color: var(--md-sys-color-on-surface-variant); font-variant-numeric: tabular-nums; }
</style>
