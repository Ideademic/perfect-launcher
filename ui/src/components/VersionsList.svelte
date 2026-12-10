<script lang="ts">
  // A project's versions from every source it's on, with their own filters (game version, loader, source)
  // and expandable changelogs. Used by the versions dialog and the project page's Versions tab.
  import { api, loaderLabel, LOADER_ORDER, openUrl, type FileRef, type Hit, type Kind, type LoaderKind, type VersionItem, type VersionList } from "../lib/api";
  import { minecraftVersions, refsOf } from "../lib/browseActions.svelte";
  import { t, formatDate } from "../lib/i18n/index.svelte";
  import { byPriority, sourceName } from "../lib/sources.svelte";
  import SourceBadges from "./SourceBadges.svelte";

  let { hit, kind, installed, oninstall, action, busyText, installedText, minecraft = null, loader = null }: {
    hit: Hit; kind: Kind;
    /** "source:version_id" of what's installed where an install would go. */
    installed: Set<string>;
    oninstall: (f: FileRef) => Promise<unknown>;
    action?: string; busyText?: string; installedText?: string;
    /** Starting filters (everything when null). */
    minecraft?: string | null; loader?: LoaderKind | null;
  } = $props();

  // svelte-ignore state_referenced_locally
  let mc = $state<string>(minecraft ?? "");
  // svelte-ignore state_referenced_locally
  let ld = $state<LoaderKind | "">(loader && loader !== "vanilla" ? loader : "");
  let src = $state("");
  let list = $state<VersionList | null>(null);
  let error = $state("");
  let busy = $state<string | null>(null);
  let mcVersions = $state<VersionItem[]>([]);
  minecraftVersions().then((v) => (mcVersions = v)).catch(() => {});

  const hasLoader = $derived(kind === "mod" || kind === "modpack");
  const sourcesHere = $derived(byPriority([hit.source, ...hit.others.map((o) => o.source)]));
  // Releases, plus the chosen version when it's a snapshot.
  const mcOptions = $derived(mcVersions.filter((v) => v.kind === "release" || v.id === mc));
  const cache = new Map<string, VersionList>();

  $effect(() => {
    const refs = refsOf(hit);
    const m = mc || null, l = hasLoader && ld ? ld : null;
    const key = JSON.stringify([refs, kind, m, l]);
    error = "";
    const hit_ = cache.get(key);
    if (hit_) { list = hit_; return; }
    list = null;
    api.contentVersions(null, kind, refs, m, l)
      .then((r) => { cache.set(key, r); if (key === JSON.stringify([refsOf(hit), kind, mc || null, hasLoader && ld ? ld : null])) list = r; })
      .catch((e) => (error = String(e)));
  });

  let shown = $derived((list?.versions ?? []).filter((f) => !src || f.source === src));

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
      const [c, r] = await Promise.all([api.versionChangelog(f.source, f.project_id, f.version_id), (rich ??= import("../lib/richText"))]);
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
    <select bind:value={mc}>
      <option value="">{t("browse.anyVersion")}</option>
      {#each mcOptions as v (v.id)}<option value={v.id}>{v.id}</option>{/each}
      {#if mc && !mcOptions.some((v) => v.id === mc)}<option value={mc}>{mc}</option>{/if}
    </select>
  </label>
  {#if hasLoader}
    <label class="sel">
      <span>{t("browse.loader")}</span>
      <select bind:value={ld}>
        <option value="">{t("browse.anyLoader")}</option>
        {#each LOADER_ORDER.filter((l) => l !== "vanilla") as l}<option value={l}>{loaderLabel[l]}</option>{/each}
      </select>
    </label>
  {/if}
  {#if sourcesHere.length > 1}
    <label class="sel">
      <span>{t("browse.source")}</span>
      <select bind:value={src}>
        <option value="">{t("versions.allSources")}</option>
        {#each sourcesHere as s}<option value={s}>{sourceName(s)}</option>{/each}
      </select>
    </label>
  {/if}
  <span class="count">{#if list}{t("versions.count", { count: shown.length })}{/if}</span>
</div>

{#if list?.notices.length}<div class="notices">{#each list.notices as n}<div>{n}</div>{/each}</div>{/if}

<div class="versions">
  {#if error && !list}
    <div class="empty">{error}</div>
  {:else if !list}
    <div class="empty"><m3e-loading-indicator></m3e-loading-indicator></div>
  {:else if shown.length === 0}
    <div class="empty">{mc || ld || src ? t("versions.noneMatch") : t("versions.none")}</div>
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
          {#if isIn}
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

<style>
  .filters { display: flex; flex-wrap: wrap; align-items: center; gap: 8px 12px; padding: 0 8px; }
  .sel { display: flex; align-items: center; gap: 6px; font-size: 13px; color: var(--md-sys-color-on-surface-variant); }
  .sel select {
    font: inherit; height: 36px; padding: 0 10px; border-radius: 12px; border: 0; max-width: 200px;
    background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface);
  }
  .count { margin-left: auto; font-size: 12px; color: var(--md-sys-color-on-surface-variant); }
  .notices { margin: 0 8px; padding: 8px 14px; border-radius: 14px; font-size: 13px; background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface-variant); }
  .versions { flex: 1; min-height: 120px; overflow: auto; display: flex; flex-direction: column; gap: 2px; }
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
</style>
