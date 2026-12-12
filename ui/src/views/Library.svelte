<script lang="ts">
  import { onMount, tick } from "svelte";
  import { app, launch, timeAgo, stageLabel, stopGame, runningFor, refreshInstances, toast, receivedShare } from "../lib/state.svelte";
  import { acceptShare, declineShare, friendName, shareBusy } from "../lib/shareActions.svelte";
  import { api, buildLabel, loaderLabel, pickPackFile, type Instance } from "../lib/api";
  import { duplicateInstance, openInstanceFolder, packReady, requestAction } from "../lib/instanceActions";
  import { addShortcut, destinationLabel, shortcutOptions } from "../lib/shortcuts";
  import { t } from "../lib/i18n/index.svelte";
  import InstanceIcon from "../components/InstanceIcon.svelte";
  import NewInstance from "./NewInstance.svelte";
  import InstanceDetail from "./InstanceDetail.svelte";
  import { reviewImport } from "../lib/sources.svelte";

  let creating = $state(false);
  let importing = $state(false);

  async function importFile() {
    const path = await pickPackFile();
    if (!path) return;
    importing = true;
    toast(t("library.importingPack"));
    try {
      const r = await api.importModpackFile(path);
      await refreshInstances();
      app.selected = r.instance.id;
      packReady(r.instance, "imported", r.manual.length, launch);
      reviewImport(r);
    } catch (e) { toast(String(e), true); }
    finally { importing = false; }
  }

  // ---------- sorting and searching ----------
  type SortBy = "played" | "name" | "version" | "created";
  const sortLabels = (): Record<SortBy, string> => ({ played: t("library.sortPlayed"), name: t("library.sortName"), version: t("library.sortVersion"), created: t("library.sortCreated") });
  let sortBy = $state<SortBy>((localStorage.getItem("library-sort") as SortBy) || "played");
  $effect(() => { localStorage.setItem("library-sort", sortBy); });
  /** Newest Minecraft first: release numbers compared part by part, snapshots after releases. */
  function versionKey(v: string): number[] {
    const m = /^(\d+)\.(\d+)(?:\.(\d+))?$/.exec(v);
    return m ? [1, +m[1], +m[2], +(m[3] ?? 0)] : [0, 0, 0, 0];
  }
  const time = (s: string | null) => (s ? new Date(s).getTime() : 0);
  function compare(a: Instance, b: Instance): number {
    if (a.pinned !== b.pinned) return a.pinned ? -1 : 1;
    const byName = a.name.localeCompare(b.name, undefined, { sensitivity: "base", numeric: true });
    switch (sortBy) {
      case "name": return byName;
      case "created": return time(b.created) - time(a.created) || byName;
      case "version": {
        const [x, y] = [versionKey(a.minecraft), versionKey(b.minecraft)];
        for (let i = 0; i < 4; i++) if (x[i] !== y[i]) return y[i] - x[i];
        return b.minecraft.localeCompare(a.minecraft) || byName;
      }
      default: return time(b.last_played) - time(a.last_played) || byName;
    }
  }
  let query = $state("");
  let filtered = $derived(app.instances.filter((i) => i.name.toLowerCase().includes(query.trim().toLowerCase())).sort(compare));
  let selected = $derived(app.instances.find((i) => i.id === app.selected) ?? null);
  /** Packs friends shared that wait for Accept or Decline. */
  let offers = $derived((app.sharing?.incoming ?? []).filter((i) => i.status === "pending"));

  function subtitle(i: Instance) {
    const loader = i.loader.kind === "vanilla" ? t("common.vanilla")
      : i.loader.kind === "horizon" ? `Horizon ${buildLabel(i.loader.version)}`
      : `${loaderLabel[i.loader.kind]} ${i.loader.version ?? ""}`;
    return `${i.minecraft} · ${loader}`;
  }
  function pct(id: string) {
    const p = app.progress[id];
    return p && p.total > 0 ? Math.round((p.done / p.total) * 100) : null;
  }

  // Update badges: every instance is checked at most once a day in the background.
  onMount(() => {
    api.updateCounts().then((c) => { for (const [id, n] of Object.entries(c)) app.updateCounts[id] ??= n; }).catch(() => {});
  });

  async function togglePin(inst: Instance) {
    try { await api.updateInstance({ ...($state.snapshot(inst) as Instance), pinned: !inst.pinned }); await refreshInstances(); }
    catch (e) { toast(String(e), true); }
  }

  // ---------- right-click menu ----------
  let ctx = $state<Instance | null>(null);
  let anchor = $state<HTMLElement>();
  let ctxMenu = $state<HTMLElement & { show: (t: HTMLElement) => Promise<void> }>();
  let shortcutDests = $state<{ id: string; label: string }[]>([]);
  shortcutOptions().then((o) => (shortcutDests = o.destinations));
  async function openContext(e: MouseEvent, inst: Instance) {
    e.preventDefault();
    await showMenuAt(inst, e.clientX, e.clientY);
  }
  async function showMenuAt(inst: Instance, x: number, y: number) {
    ctx = inst;
    if (!anchor || !ctxMenu) return;
    anchor.style.left = `${x}px`;
    anchor.style.top = `${y}px`;
    await tick();
    ctxMenu.show(anchor);
  }
  // The same menu from the keyboard (macOS has no menu key): Shift+F10 or the menu key on the row, under its name.
  function rowKey(e: KeyboardEvent, inst: Instance) {
    if (!((e.shiftKey && e.key === "F10") || e.key === "ContextMenu")) return;
    e.preventDefault();
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    showMenuAt(inst, r.left + 72, r.bottom - 8);
  }
</script>

<div class="page" class:split={selected}>
  <section class="list-pane">
    <header data-tauri-drag-region>
      <m3e-heading variant="headline" size="large" emphasized>{t("nav.library")}</m3e-heading>
      <div class="search">
        <m3e-icon variant="rounded" name="search"></m3e-icon>
        <input placeholder={t("library.searchPlaceholder")} bind:value={query} />
        {#if query}<button class="clear" onclick={() => (query = "")} aria-label={t("common.clearSearch")}><m3e-icon variant="rounded" name="close"></m3e-icon></button>{/if}
      </div>
      <m3e-icon-button aria-label={t("library.sortBy", { order: sortLabels()[sortBy] })} title={t("library.sortBy", { order: sortLabels()[sortBy] })}>
        <m3e-menu-trigger for="sort-menu"><m3e-icon variant="rounded" name="sort"></m3e-icon></m3e-menu-trigger>
      </m3e-icon-button>
      <m3e-menu id="sort-menu">
        {#each Object.entries(sortLabels()) as [k, label] (k)}
          <m3e-menu-item onclick={() => (sortBy = k as SortBy)} checked={sortBy === k || undefined}>
            {label}{#if sortBy === k}<m3e-icon variant="rounded" slot="trailing-icon" name="check"></m3e-icon>{/if}
          </m3e-menu-item>
        {/each}
      </m3e-menu>
      <m3e-button variant="tonal" size="medium" disabled={importing}>
        <m3e-menu-trigger for="import-menu"><m3e-icon variant="rounded" slot="icon" name="download"></m3e-icon>{t("library.import")}</m3e-menu-trigger>
      </m3e-button>
      <m3e-menu id="import-menu">
        <m3e-menu-item onclick={importFile}><m3e-icon variant="rounded" slot="icon" name="folder_zip"></m3e-icon>{t("library.importMrpack")}</m3e-menu-item>
      </m3e-menu>
      <m3e-button variant="filled" size="medium" onclick={() => (creating = true)}>
        <m3e-icon variant="rounded" slot="icon" name="add"></m3e-icon>{t("library.newInstance")}
      </m3e-button>
    </header>

    {#if offers.length}
      <div class="offers" aria-label={t("sharing.library.offers")}>
        {#each offers as o (o.share_id + o.from)}
          {@const busy = shareBusy[o.share_id]}
          <div class="row offer">
            <span class="ghost"><m3e-icon variant="rounded" name="deployed_code"></m3e-icon></span>
            <div class="text">
              <div class="name"><span class="nm">{o.name}</span><span class="badge new">{t("sharing.library.new")}</span></div>
              <div class="sub">{t("sharing.library.from", { name: friendName(o.from_name) })} · {o.minecraft} · {o.loader}</div>
            </div>
            <m3e-button variant="text" size="small" disabled={!!busy} onclick={() => declineShare(o)}>{t("sharing.library.decline")}</m3e-button>
            <m3e-button variant="tonal" size="small" disabled={!!busy} onclick={() => acceptShare(o)}>
              {#if busy === "accept"}{t("sharing.library.accepting")}{:else}<m3e-icon variant="rounded" slot="icon" name="download"></m3e-icon>{t("sharing.library.accept")}{/if}
            </m3e-button>
          </div>
        {/each}
      </div>
    {/if}

    {#if app.instances.length === 0}
      <div class="empty">
        <m3e-icon variant="rounded" name="deployed_code" class="big"></m3e-icon>
        <m3e-heading variant="title" size="large">{t("library.emptyTitle")}</m3e-heading>
        <p>{t("library.emptyText")}</p>
        <m3e-button variant="tonal" onclick={() => (creating = true)}>{t("library.createFirst")}</m3e-button>
      </div>
    {:else if filtered.length === 0}
      <div class="empty">
        <m3e-icon variant="rounded" name="search_off" class="big"></m3e-icon>
        <m3e-heading variant="title" size="large">{t("library.noMatch", { query: query.trim() })}</m3e-heading>
        <m3e-button variant="text" onclick={() => (query = "")}>{t("common.clearSearch")}</m3e-button>
      </div>
    {:else}
      <div class="items">
        {#each filtered as inst (inst.id)}
          {@const progress = app.progress[inst.id]}
          {@const running = app.running.includes(inst.id)}
          {@const ups = app.updateCounts[inst.id] ?? 0}
          {@const shareUp = receivedShare(inst.id)?.update === "ask"}
          <!-- svelte-ignore a11y_no_static_element_interactions -->
          <div class="row" class:active={app.selected === inst.id} class:drop-target={app.dropTarget === inst.id} data-instance={inst.id} oncontextmenu={(e) => openContext(e, inst)}>
            <button class="hit" onclick={() => (app.selected = app.selected === inst.id ? null : inst.id)} onkeydown={(e) => rowKey(e, inst)}
                    aria-label={t("library.openInstance", { name: inst.name })} aria-keyshortcuts="Shift+F10" aria-haspopup="menu"></button>
            <InstanceIcon instance={inst} />
            <div class="text">
              <div class="name">
                <span class="nm">{inst.name}</span>
                {#if inst.pinned}<m3e-icon variant="rounded" name="keep" filled class="pin" title={t("library.pinned")}></m3e-icon>{/if}
                {#if ups && !progress && !running}<span class="badge" title={t("library.updatesAvailable")}>{t("library.updates", { count: ups })}</span>{/if}
                {#if shareUp && !progress && !running}<span class="badge share" title={t("sharing.library.updateHint")}>{t("sharing.tab.updateAvailable")}</span>{/if}
              </div>
              <div class="sub">
                {#if progress}
                  {stageLabel(progress.stage)}{pct(inst.id) !== null ? ` · ${pct(inst.id)}%` : "…"}
                {:else if running}
                  <span class="live"></span> {runningFor(inst.id) ? t("library.runningFor", { duration: runningFor(inst.id) ?? "" }) : t("library.running")}
                {:else}
                  {subtitle(inst)} · {timeAgo(inst.last_played)}
                {/if}
              </div>
              {#if progress}
                <m3e-linear-progress-indicator mode={pct(inst.id) === null ? "indeterminate" : "determinate"} value={pct(inst.id) ?? 0}></m3e-linear-progress-indicator>
              {/if}
            </div>
            {#if running}
              <m3e-button variant="tonal" size="small" onclick={() => stopGame(inst.id)} title={app.stopping[inst.id] ? t("library.stopAgain") : t("library.stopHint")}>
                <m3e-icon variant="rounded" slot="icon" name={app.stopping[inst.id] ? "dangerous" : "stop"}></m3e-icon>{app.stopping[inst.id] ? t("common.stopping") : t("common.stop")}
              </m3e-button>
            {:else}
              <m3e-button variant="filled" size="small" shape="round" disabled={!!progress} onclick={() => launch(inst.id)}>
                <m3e-icon variant="rounded" slot="icon" name="play_arrow" filled></m3e-icon>{t("common.play")}
              </m3e-button>
            {/if}
          </div>
        {/each}
      </div>
    {/if}
  </section>

  {#if selected}
    <InstanceDetail instance={selected} onclose={() => (app.selected = null)} />
  {/if}
</div>

<div class="anchor" bind:this={anchor}></div>
<m3e-menu id="row-menu" bind:this={ctxMenu}>
  {#if ctx}
    {@const c = ctx}
    {@const running = app.running.includes(c.id)}
    {#if running}
      <m3e-menu-item onclick={() => stopGame(c.id)}><m3e-icon variant="rounded" slot="icon" name="stop"></m3e-icon>{app.stopping[c.id] ? t("common.forceQuit") : t("common.stop")}</m3e-menu-item>
    {:else}
      <m3e-menu-item disabled={!!app.progress[c.id]} onclick={() => launch(c.id)}><m3e-icon variant="rounded" slot="icon" name="play_arrow"></m3e-icon>{t("common.play")}</m3e-menu-item>
    {/if}
    <m3e-menu-item onclick={() => openInstanceFolder(c)}><m3e-icon variant="rounded" slot="icon" name="folder_open"></m3e-icon>{t("common.openFolder")}</m3e-menu-item>
    <m3e-menu-item onclick={() => togglePin(c)}><m3e-icon variant="rounded" slot="icon" name="keep"></m3e-icon>{c.pinned ? t("library.unpin") : t("library.pinToTop")}</m3e-menu-item>
    <m3e-menu-item onclick={() => duplicateInstance(c)}><m3e-icon variant="rounded" slot="icon" name="content_copy"></m3e-icon>{t("common.duplicate")}</m3e-menu-item>
    {@const hz = c.loader.kind === "horizon"}
    <m3e-menu-item onclick={() => requestAction(c, "retarget")}><m3e-icon variant="rounded" slot="icon" name="swap_vert"></m3e-icon>{hz ? t("horizon.changeBuild") : t("library.changeVersion")}</m3e-menu-item>
    {#if shortcutDests.length}
      <m3e-menu-item>
        <m3e-icon variant="rounded" slot="icon" name="add_to_home_screen"></m3e-icon>
        <m3e-menu-trigger for="row-shortcut-menu">{t("library.addShortcut")}</m3e-menu-trigger>
      </m3e-menu-item>
    {/if}
    <m3e-menu-item onclick={() => requestAction(c, "share")}><m3e-icon variant="rounded" slot="icon" name="group"></m3e-icon>{t("sharing.library.shareMenu")}</m3e-menu-item>
    <m3e-menu-item onclick={() => requestAction(c, hz ? "export-hpack" : "export-mrpack")}><m3e-icon variant="rounded" slot="icon" name="save"></m3e-icon>{hz ? t("library.exportHpack") : t("library.exportMrpack")}</m3e-menu-item>
    <m3e-menu-item onclick={() => requestAction(c, "delete")}><m3e-icon variant="rounded" slot="icon" name="delete"></m3e-icon>{t("library.deleteMenu")}</m3e-menu-item>
  {/if}
</m3e-menu>
<m3e-menu id="row-shortcut-menu">
  {#each shortcutDests as d (d.id)}
    <m3e-menu-item onclick={() => ctx && addShortcut(ctx, d.id)}>
      <m3e-icon variant="rounded" slot="icon" name={d.id === "desktop" ? "desktop_windows" : "apps"}></m3e-icon>{destinationLabel(d)}
    </m3e-menu-item>
  {/each}
</m3e-menu>

{#if creating}
  <NewInstance onclose={() => (creating = false)} />
{/if}

<style>
  .page { display: grid; grid-template-columns: 1fr; height: 100%; }
  .page.split { grid-template-columns: minmax(360px, 1fr) minmax(380px, 1.1fr); }
  .list-pane { display: flex; flex-direction: column; min-width: 0; overflow: hidden; }
  header { display: flex; align-items: center; gap: 12px; padding: 28px 28px 12px; flex-wrap: wrap; }
  header m3e-heading { flex: 1 0 auto; }
  .search {
    display: flex; align-items: center; gap: 8px; height: 48px; padding: 0 8px 0 16px; border-radius: 24px;
    background: var(--md-sys-color-surface-container-high); color: var(--md-sys-color-on-surface-variant);
    min-width: 200px; flex: 0 1 260px;
  }
  .search input { border: 0; outline: 0; background: transparent; color: var(--md-sys-color-on-surface); font: inherit; width: 100%; }
  .clear { border: 0; background: none; color: inherit; cursor: pointer; display: grid; place-items: center; width: 32px; height: 32px; border-radius: 16px; flex: none; }
  .clear:hover { background: var(--md-sys-color-surface-container-highest); }
  .items { overflow: auto; padding: 8px 16px 24px; display: flex; flex-direction: column; gap: 4px; }
  .row {
    position: relative; display: flex; align-items: center; gap: 16px; padding: 12px 16px 12px 12px;
    border-radius: 20px; transition: background 200ms, border-radius 300ms, box-shadow 200ms;
  }
  .row:hover { background: var(--md-sys-color-surface-container-low); }
  .row.active { background: var(--md-sys-color-secondary-container); border-radius: 28px; }
  .row.drop-target { box-shadow: inset 0 0 0 3px var(--md-sys-color-primary); background: var(--md-sys-color-primary-container); border-radius: 28px; }
  .hit { position: absolute; inset: 0; border: 0; background: transparent; cursor: pointer; border-radius: inherit; }
  .row > :not(.hit) { position: relative; pointer-events: none; }
  .row > m3e-button { pointer-events: auto; }
  .text { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 4px; }
  .name { font-size: 17px; font-weight: 500; display: flex; align-items: center; gap: 8px; min-width: 0; }
  .nm { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .pin { --m3e-icon-size: 16px; color: var(--md-sys-color-primary); flex: none; }
  .offers { display: flex; flex-direction: column; gap: 4px; padding: 4px 16px 0; }
  .row.offer { background: var(--md-sys-color-surface-container-low); border: 1px dashed var(--md-sys-color-outline-variant); }
  .row.offer > * { pointer-events: auto; }
  .row.offer .text { opacity: .62; }
  .ghost { width: 48px; height: 48px; border-radius: 16px; display: grid; place-items: center; flex: none; opacity: .55;
    background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface-variant); }
  .badge.new { opacity: 1; background: var(--md-sys-color-primary-container); color: var(--md-sys-color-on-primary-container); }
  .badge.share { background: var(--md-sys-color-primary); color: var(--md-sys-color-on-primary); }
  .badge { flex: none; font-size: 11px; font-weight: 600; padding: 2px 8px; border-radius: 8px; background: var(--md-sys-color-tertiary-container); color: var(--md-sys-color-on-tertiary-container); }
  .sub { font-size: 14px; color: var(--md-sys-color-on-surface-variant); display: flex; align-items: center; gap: 6px; }
  .live { width: 8px; height: 8px; border-radius: 50%; background: var(--md-sys-color-primary); animation: pulse 1.4s infinite; }
  @keyframes pulse { 50% { opacity: .3; } }
  .empty { flex: 1; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 12px; text-align: center; padding: 32px; color: var(--md-sys-color-on-surface-variant); }
  .empty p { max-width: 360px; margin: 0 0 8px; }
  .empty .big { --m3e-icon-size: 64px; color: var(--md-sys-color-primary); }
  .anchor { position: fixed; width: 1px; height: 1px; pointer-events: none; }
</style>
