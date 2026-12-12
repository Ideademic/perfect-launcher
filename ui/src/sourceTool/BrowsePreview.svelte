<script lang="ts">
  import { modalDialog } from "../lib/dialogKeys";
  // "Preview in Browse": the open source, unsaved changes included, as Perfect Launcher's Browse will show it once
  // it's saved: search results (the launcher's result cards), project pages and versions, all read by the
  // launcher's own code from the draft (tool_preview_*). Installing is off. Loaded when opened.
  import { api, kindLabel, type Hit, type Kind, type Platform, type ProjectPage, type SearchResults } from "../lib/api";
  import { t } from "../lib/i18n/index.svelte";
  import { builtinLook, PALETTE, provideSourceLook } from "../lib/sourceLook";
  import Choice from "../components/Choice.svelte";
  import HitCard from "../components/HitCard.svelte";
  import VersionsList from "../components/VersionsList.svelte";
  import ProjectView from "../views/browse/ProjectView.svelte";
  import { tool } from "./store.svelte";

  let { onclose }: { onclose: () => void } = $props();
  const KEY = "custom:preview";
  // The draft's own name and color for its badges (the built-ins for Modrinth or CurseForge dependencies).
  provideSourceLook({
    name: (k) => (k === KEY ? tool.source?.draft.meta.name || tool.source?.repo || "" : builtinLook.name(k)),
    color: (k) => (k === KEY ? PALETTE[tool.source?.draft.meta.color ?? "slate"] ?? PALETTE.slate : builtinLook.color(k)),
    rank: (k) => (k === KEY ? -1 : builtinLook.rank(k)),
  });

  const PAGE = 20;
  let kind = $state<Kind>("mod");
  let platform = $state<Platform>("java");
  let text = $state("");
  let pageNo = $state(0);
  let results = $state<SearchResults | null>(null);
  let loading = $state(false);
  let error = $state("");
  /** The project open, its page from the draft, and why it couldn't be shown. */
  let open = $state<Hit | null>(null);
  let page = $state<ProjectPage | null>(null);
  let pageError = $state("");
  let list = $state<HTMLElement | null>(null);

  const hasHorizon = $derived(!!tool.source?.draft.projects.some((p) => p.project.platform === "horizon"));
  const kinds = $derived((["mod", "modpack", "resourcepack", "shader", "datapack"] as const).filter((k) => platform === "java" || k !== "modpack").map((k) => ({ value: k, label: kindLabel(k, true) })));

  // Search again whenever the query or the draft changes (every staged change bumps the revision).
  let seq = 0;
  let timer: ReturnType<typeof setTimeout>;
  $effect(() => {
    const q = { text, kind, minecraft: null, loader: null, offset: pageNo * PAGE, limit: PAGE, sort: "relevance" as const, sources: null, categories: {}, platform };
    tool.revision;
    clearTimeout(timer);
    timer = setTimeout(async () => {
      const mine = ++seq;
      loading = true;
      try { const r = await api.toolPreviewSearch(q); if (mine === seq) { results = r; error = ""; } }
      catch (e) { if (mine === seq) error = String(e); }
      if (mine === seq) loading = false;
    }, q.text ? 250 : 0);
  });
  // The open project's page, again after every change.
  let pseq = 0;
  $effect(() => {
    const h = open;
    tool.revision;
    if (!h) { page = null; return; }
    const mine = ++pseq;
    pageError = "";
    api.toolPreviewPage(h.id).then((p) => { if (mine === pseq) page = p; }).catch((e) => { if (mine === pseq) { page = null; pageError = String(e); } });
  });

  function setKind(k: Kind) { kind = k; pageNo = 0; }
  function setPlatform(p: Platform) { platform = p; pageNo = 0; if (p === "horizon" && kind === "modpack") kind = "mod"; }
  function back() { open = null; }
  const installTitle = $derived(t("sourceTool.browsePreview.installHint"));
</script>

<div class="preview" role="dialog" aria-modal="true" aria-labelledby="browse-preview-title" use:modalDialog={{ onescape: () => { if (open) open = null; else onclose(); } }}>
  <div class="bar">
    <m3e-icon variant="rounded" name="travel_explore"></m3e-icon>
    <div class="titles">
      <h2 id="browse-preview-title">{t("sourceTool.browsePreview.title")}</h2>
      <span class="st-note">{t("sourceTool.browsePreview.intro")}</span>
    </div>
    <m3e-button variant="tonal" onclick={onclose}><m3e-icon variant="rounded" slot="icon" name="close"></m3e-icon>{t("common.close")}</m3e-button>
  </div>

  {#if open}
    <div class="page">
      {#snippet versions()}
        {#key tool.revision}
          <VersionsList hit={open!} {kind} installed={new Set()} oninstall={async () => {}} noInstall
            load={api.toolPreviewVersions} changelog={(f) => api.toolPreviewChangelog(f.project_id, f.version_id)} />
        {/key}
      {/snippet}
      <ProjectView hit={open} {kind} {page} error={pageError} installLabel={kind === "modpack" ? t("browse.installPack") : t("common.install")}
        installDisabled {installTitle} oninstall={() => {}} onback={back} backLabel={t("sourceTool.browsePreview.back")} {versions} />
    </div>
  {:else}
    <div class="controls">
      {#if hasHorizon}
        <Choice bind:value={() => platform, setPlatform} label={t("horizon.contentFor")} options={[{ value: "java", label: t("horizon.javaContent") }, { value: "horizon", label: t("horizon.horizonContent") }]} />
      {/if}
      <Choice bind:value={() => kind, setKind} label={t("browse.type")} options={kinds} />
      <div class="search">
        <m3e-icon variant="rounded" name="search"></m3e-icon>
        <input placeholder={t("sourceTool.browsePreview.search")} aria-label={t("sourceTool.browsePreview.search")} bind:value={text} oninput={() => (pageNo = 0)} />
        {#if loading}<m3e-loading-indicator class="tiny"></m3e-loading-indicator>{/if}
      </div>
    </div>
    <div class="results" bind:this={list}>
      {#if error}<div class="empty">{error}</div>{/if}
      {#if results?.notices.length}<div class="notices">{#each results.notices as n}<div>{n}</div>{/each}</div>{/if}
      {#if results && !results.hits.length && !loading}<div class="empty">{t("sourceTool.browsePreview.nothing")}</div>{/if}
      {#each results?.hits ?? [] as h (h.id)}
        <HitCard hit={h} {kind} platformTag={platform === "horizon" && kind === "resourcepack"} installLabel={kind === "modpack" ? t("browse.installPack") : t("common.install")}
          installDisabled {installTitle} onopen={() => (open = h)} onversions={() => (open = h)} oninstall={() => {}} />
      {/each}
      {#if results && results.hits.length > 0 && (pageNo > 0 || results.has_more)}
        <div class="pager">
          <m3e-button variant="text" disabled={pageNo === 0} onclick={() => { pageNo--; list?.scrollTo({ top: 0 }); }}>{t("browse.previous")}</m3e-button>
          <span>{t("browse.page", { page: pageNo + 1 })}</span>
          <m3e-button variant="text" disabled={!results.has_more} onclick={() => { pageNo++; list?.scrollTo({ top: 0 }); }}>{t("common.next")}</m3e-button>
        </div>
      {/if}
    </div>
  {/if}
</div>

<style>
  .preview { position: fixed; inset: 0; z-index: 25; display: flex; flex-direction: column; background: var(--md-sys-color-surface); color: var(--md-sys-color-on-surface); animation: fade 200ms; }
  .bar { display: flex; align-items: center; gap: 14px; padding: 12px 16px 12px 24px; border-bottom: 1px solid var(--md-sys-color-outline-variant);
    background: var(--md-sys-color-surface-container-low); --m3e-icon-size: 28px; color: var(--md-sys-color-primary); }
  .titles { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 2px; color: var(--md-sys-color-on-surface); }
  h2 { margin: 0; font-size: 18px; font-weight: 600; }
  .controls { display: flex; align-items: center; gap: 12px; flex-wrap: wrap; padding: 16px 28px 8px; }
  .search {
    flex: 1; min-width: 220px; display: flex; align-items: center; gap: 10px; height: 48px; padding: 0 18px; border-radius: 24px;
    background: var(--md-sys-color-surface-container-high); color: var(--md-sys-color-on-surface-variant);
  }
  .search input { flex: 1; min-width: 0; border: 0; outline: 0; background: transparent; font: inherit; font-size: 15px; color: var(--md-sys-color-on-surface); }
  .tiny { width: 28px; height: 28px; }
  .results { flex: 1; min-height: 0; overflow: auto; padding: 0 16px 24px; display: flex; flex-direction: column; gap: 4px; }
  .page { flex: 1; min-height: 0; }
  .empty { padding: 48px; text-align: center; color: var(--md-sys-color-on-surface-variant); }
  .notices { margin: 0 12px 8px; padding: 10px 16px; border-radius: 16px; font-size: 13px; background: var(--md-sys-color-surface-container-high); color: var(--md-sys-color-on-surface-variant); }
  .pager { display: flex; justify-content: center; align-items: center; gap: 12px; padding: 8px; color: var(--md-sys-color-on-surface-variant); }
  @keyframes fade { from { opacity: 0; } }
</style>
