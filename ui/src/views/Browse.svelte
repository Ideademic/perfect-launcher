<script lang="ts">
  import { api, openUrl, loaderLabel, type FileRef, type Hit, type Kind, type SearchResults, type ManualDownload } from "../lib/api";
  import { app, refreshInstances, toast } from "../lib/state.svelte";
  import Choice from "../components/Choice.svelte";
  import VersionsDialog from "../components/VersionsDialog.svelte";

  let text = $state("");
  let kind = $state<Kind>("mod");
  let target = $state<string>(app.selected ?? app.instances[0]?.id ?? "");
  let results = $state<SearchResults | null>(null);
  let loading = $state(false);
  let page = $state(0);
  let busy = $state<Record<string, boolean>>({});
  let installed = $state<Set<string>>(new Set());
  /** "source:version_id" of everything in the target instance. */
  let installedVersions = $state<Set<string>>(new Set());
  let manual = $state<ManualDownload[]>([]);
  /** The result whose versions dialog is open. */
  let versionsOf = $state<Hit | null>(null);
  const PAGE = 20;

  let inst = $derived(app.instances.find((i) => i.id === target));
  let filterByInstance = $derived(kind !== "modpack" && !!inst);

  async function refreshInstalled() {
    if (!inst) { installed = new Set(); installedVersions = new Set(); return; }
    const m = await api.listContent(inst.id);
    installed = new Set(m.items.map((i) => `${i.source}:${i.project_id}`));
    installedVersions = new Set(m.items.map((i) => `${i.source}:${i.version_id}`));
  }

  let timer: ReturnType<typeof setTimeout>;
  let seq = 0;
  $effect(() => {
    const q = { text, kind, target, page };
    clearTimeout(timer);
    timer = setTimeout(() => run(q), q.text ? 300 : 0);
  });
  $effect(() => { target; refreshInstalled(); });

  async function run(q: { text: string; kind: Kind; page: number }) {
    const mine = ++seq;
    loading = true;
    try {
      const r = await api.search({
        text: q.text, kind: q.kind, offset: q.page * PAGE, limit: PAGE,
        minecraft: filterByInstance ? inst!.minecraft : null,
        loader: filterByInstance && q.kind === "mod" && inst!.loader.kind !== "vanilla" ? inst!.loader.kind : null,
      });
      if (mine === seq) results = r;
    } catch (e) { toast(String(e), true); }
    if (mine === seq) loading = false;
  }

  const key = (h: Hit) => `${h.source}:${h.id}`;
  /** Installed from either platform. */
  const isInstalled = (h: Hit) => [h, ...h.others].some((r) => installed.has(`${r.source}:${r.id}`));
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
        const v = await api.contentVersions(filterByInstance ? inst!.id : null, kind, refs);
        file = v.versions.find((f) => f.source === "modrinth") ?? v.versions[0] ?? null;
        if (!file) throw v.notices[0] ?? `${h.title} has no version${filterByInstance ? ` for Minecraft ${inst!.minecraft}` : ""}.`;
      }
      const source = file?.source ?? h.source;
      const project = file?.project_id ?? h.id;
      const version = file?.version_id ?? null;
      if (kind === "modpack") {
        const r = await api.installModpack(source, project, version);
        await refreshInstances();
        manual = r.manual;
        toast(`${r.instance.name} is ready in your Library`);
      } else {
        if (!inst) { toast("Pick an instance to install into first.", true); return; }
        const others = [{ source: h.source, id: h.id }, ...h.others].filter((r) => r.source !== source || r.id !== project);
        const m = await api.installContent(inst.id, source, project, h.title, kind, version, others);
        manual = m;
        await refreshInstalled();
        toast(kind === "datapack"
          ? `${h.title} added to ${inst.name}'s data packs. Add it to a world from the Worlds tab.`
          : `${h.title} installed in ${inst.name}`);
      }
    } catch (e) { toast(String(e), true); }
    finally { busy[key(h)] = false; }
  }

  function fmt(n: number) {
    return n >= 1e6 ? `${(n / 1e6).toFixed(n >= 1e7 ? 0 : 1)}M` : n >= 1e3 ? `${Math.round(n / 1e3)}K` : String(n);
  }
</script>

<div class="page">
  <header data-tauri-drag-region>
    <m3e-heading variant="headline" size="large" emphasized>Browse</m3e-heading>
    <div class="search">
      <m3e-icon variant="rounded" name="search"></m3e-icon>
      <input placeholder="Search Modrinth and CurseForge" bind:value={text} oninput={() => (page = 0)} />
      {#if loading}<m3e-loading-indicator class="tiny"></m3e-loading-indicator>{/if}
    </div>
  </header>

  <div class="filters">
    <Choice bind:value={kind} label="Type" options={[
      { value: "mod", label: "Mods" }, { value: "modpack", label: "Modpacks" },
      { value: "resourcepack", label: "Resource packs" }, { value: "shader", label: "Shaders" }, { value: "datapack", label: "Data packs" },
    ]} />
    {#if kind !== "modpack"}
      <label class="target">
        <span>Install into</span>
        <select bind:value={target}>
          {#each app.instances as i}<option value={i.id}>{i.name} · {i.minecraft} {i.loader.kind === "vanilla" ? "" : loaderLabel[i.loader.kind]}</option>{/each}
        </select>
      </label>
    {/if}
  </div>

  {#if manual.length}
    <div class="manual">
      <m3e-icon variant="rounded" name="info"></m3e-icon>
      <div>
        <strong>{manual.length === 1 ? "One file" : `${manual.length} files`} can only be downloaded from CurseForge's website</strong> because the author doesn't allow other apps to fetch them.
        Download {manual.length === 1 ? "it" : "them"} and drop {manual.length === 1 ? "it" : "them"} into the instance's {kind === "datapack" ? "datapacks" : kind === "resourcepack" ? "resourcepacks" : kind === "shader" ? "shaderpacks" : "mods"} folder:
        <div class="links">{#each manual as m}<m3e-button variant="text" size="small" onclick={() => openUrl(m.url)}>{m.name}</m3e-button>{/each}</div>
      </div>
      <m3e-icon-button onclick={() => (manual = [])} aria-label="Dismiss"><m3e-icon variant="rounded" name="close"></m3e-icon></m3e-icon-button>
    </div>
  {/if}

  {#if results?.notices.length}
    <div class="notices">{#each results.notices as n}<div>{n}</div>{/each}</div>
  {/if}

  <div class="results">
    {#if results && results.hits.length === 0 && !loading}
      <div class="empty">Nothing found{filterByInstance ? ` for ${inst?.minecraft}` : ""}.</div>
    {/if}
    {#each results?.hits ?? [] as h (key(h))}
      {@const done = isInstalled(h)}
      <div class="hit">
        {#if h.icon}<img src={h.icon} alt="" loading="lazy" />{:else}<span class="ph"><m3e-icon variant="rounded" name="extension"></m3e-icon></span>{/if}
        <div class="text">
          <div class="title">
            <button class="link" title="Show versions" onclick={() => (versionsOf = h)}>{h.title}</button>
            {#if h.others.length}
              <span class="src both" title="On Modrinth and CurseForge">Both Platforms</span>
            {:else}
              <span class="src {h.source}">{h.source === "modrinth" ? "Modrinth" : "CurseForge"}</span>
            {/if}
          </div>
          <div class="summary">{h.summary}</div>
          <div class="meta">by {h.author} · <m3e-icon variant="rounded" name="download"></m3e-icon> {fmt(h.downloads)}</div>
        </div>
        <m3e-button variant="text" size="small" onclick={() => (versionsOf = h)}><m3e-icon variant="rounded" slot="icon" name="history"></m3e-icon>Versions</m3e-button>
        {#if done}
          <m3e-button variant="tonal" size="small" disabled><m3e-icon variant="rounded" slot="icon" name="check"></m3e-icon>Installed</m3e-button>
        {:else}
          <m3e-button variant="filled" size="small" disabled={busy[key(h)]} onclick={() => install(h)}>
            {#if busy[key(h)]}Installing…{:else}<m3e-icon variant="rounded" slot="icon" name="download"></m3e-icon>{kind === "modpack" ? "Install pack" : "Install"}{/if}
          </m3e-button>
        {/if}
      </div>
    {/each}
    {#if results && results.hits.length > 0}
      <div class="pager">
        <m3e-button variant="text" disabled={page === 0} onclick={() => page--}>Previous</m3e-button>
        <span>Page {page + 1}</span>
        <m3e-button variant="text" disabled={rawCount(results) < PAGE} onclick={() => page++}>Next</m3e-button>
      </div>
    {/if}
  </div>
</div>

{#if versionsOf}
  {@const h = versionsOf}
  <VersionsDialog hit={h} {kind} {inst} installed={installedVersions}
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
