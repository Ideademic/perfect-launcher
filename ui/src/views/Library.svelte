<script lang="ts">
  import { app, launch, timeAgo, stageLabel, stopGame } from "../lib/state.svelte";
  import { api, loaderLabel, pickPackFile, type Instance } from "../lib/api";
  import { refreshInstances, toast } from "../lib/state.svelte";
  import ReceiveDialog from "../components/ReceiveDialog.svelte";
  import InstanceIcon from "../components/InstanceIcon.svelte";
  import NewInstance from "./NewInstance.svelte";
  import InstanceDetail from "./InstanceDetail.svelte";

  let creating = $state(false);
  let receiving = $state(false);
  let importing = $state(false);

  async function importFile() {
    const path = await pickPackFile();
    if (!path) return;
    importing = true;
    toast("Importing modpack…");
    try {
      const r = await api.importModpackFile(path);
      await refreshInstances();
      app.selected = r.instance.id;
      toast(r.manual.length ? `${r.instance.name} imported. ${r.manual.length} file(s) must be downloaded from CurseForge's site.` : `${r.instance.name} imported`);
    } catch (e) { toast(String(e), true); }
    finally { importing = false; }
  }
  let query = $state("");
  let filtered = $derived(app.instances.filter((i) => i.name.toLowerCase().includes(query.toLowerCase())));
  let selected = $derived(app.instances.find((i) => i.id === app.selected) ?? null);

  function subtitle(i: Instance) {
    const loader = i.loader.kind === "vanilla" ? "Vanilla" : `${loaderLabel[i.loader.kind]} ${i.loader.version ?? ""}`;
    return `${i.minecraft} · ${loader}`;
  }
  function pct(id: string) {
    const p = app.progress[id];
    return p && p.total > 0 ? Math.round((p.done / p.total) * 100) : null;
  }
</script>

<div class="page" class:split={selected}>
  <section class="list-pane">
    <header data-tauri-drag-region>
      <m3e-heading variant="headline" size="large" emphasized>Library</m3e-heading>
      <div class="search">
        <m3e-icon variant="rounded" name="search"></m3e-icon>
        <input placeholder="Search instances" bind:value={query} />
      </div>
      <m3e-button variant="tonal" size="medium" disabled={importing}>
        <m3e-menu-trigger for="import-menu"><m3e-icon variant="rounded" slot="icon" name="download"></m3e-icon>Import</m3e-menu-trigger>
      </m3e-button>
      <m3e-menu id="import-menu">
        <m3e-menu-item onclick={importFile}><m3e-icon variant="rounded" slot="icon" name="folder_zip"></m3e-icon>Import from .mrpack</m3e-menu-item>
        <m3e-menu-item onclick={() => (receiving = true)}><m3e-icon variant="rounded" slot="icon" name="share"></m3e-icon>Import from P2P</m3e-menu-item>
      </m3e-menu>
      <m3e-button variant="filled" size="medium" onclick={() => (creating = true)}>
        <m3e-icon variant="rounded" slot="icon" name="add"></m3e-icon>New instance
      </m3e-button>
    </header>

    {#if app.instances.length === 0}
      <div class="empty">
        <m3e-icon variant="rounded" name="deployed_code" class="big"></m3e-icon>
        <m3e-heading variant="title" size="large">No instances yet</m3e-heading>
        <p>Create one to pick a Minecraft version and mod loader, or install a modpack from Browse.</p>
        <m3e-button variant="tonal" onclick={() => (creating = true)}>Create your first instance</m3e-button>
      </div>
    {:else}
      <div class="items">
        {#each filtered as inst (inst.id)}
          {@const progress = app.progress[inst.id]}
          {@const running = app.running.includes(inst.id)}
          <div class="row" class:active={app.selected === inst.id}>
            <button class="hit" onclick={() => (app.selected = app.selected === inst.id ? null : inst.id)} aria-label={`Open ${inst.name}`}></button>
            <InstanceIcon instance={inst} />
            <div class="text">
              <div class="name">{inst.name}</div>
              <div class="sub">
                {#if progress}
                  {stageLabel[progress.stage] ?? progress.stage}{pct(inst.id) !== null ? ` · ${pct(inst.id)}%` : "…"}
                {:else if running}
                  <span class="live"></span> Running
                {:else}
                  {subtitle(inst)} · {timeAgo(inst.last_played)}
                {/if}
              </div>
              {#if progress}
                <m3e-linear-progress-indicator mode={pct(inst.id) === null ? "indeterminate" : "determinate"} value={pct(inst.id) ?? 0}></m3e-linear-progress-indicator>
              {/if}
            </div>
            {#if running}
              <m3e-button variant="tonal" size="small" onclick={() => stopGame(inst.id)} title={app.stopping[inst.id] ? "Click again to force quit the game" : "Ask the game to quit"}>
                <m3e-icon variant="rounded" slot="icon" name={app.stopping[inst.id] ? "dangerous" : "stop"}></m3e-icon>{app.stopping[inst.id] ? "Stopping…" : "Stop"}
              </m3e-button>
            {:else}
              <m3e-button variant="filled" size="small" shape="round" disabled={!!progress} onclick={() => launch(inst.id)}>
                <m3e-icon variant="rounded" slot="icon" name="play_arrow" filled></m3e-icon>Play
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

{#if creating}
  <NewInstance onclose={() => (creating = false)} />
{/if}
{#if receiving}
  <ReceiveDialog onclose={() => (receiving = false)} />
{/if}

<style>
  .page { display: grid; grid-template-columns: 1fr; height: 100%; }
  .page.split { grid-template-columns: minmax(360px, 1fr) minmax(380px, 1.1fr); }
  .list-pane { display: flex; flex-direction: column; min-width: 0; overflow: hidden; }
  header { display: flex; align-items: center; gap: 16px; padding: 28px 28px 12px; flex-wrap: wrap; }
  header m3e-heading { flex: 1 0 auto; }
  .search {
    display: flex; align-items: center; gap: 8px; height: 48px; padding: 0 16px; border-radius: 24px;
    background: var(--md-sys-color-surface-container-high); color: var(--md-sys-color-on-surface-variant);
    min-width: 200px; flex: 0 1 260px;
  }
  .search input { border: 0; outline: 0; background: transparent; color: var(--md-sys-color-on-surface); font: inherit; width: 100%; }
  .items { overflow: auto; padding: 8px 16px 24px; display: flex; flex-direction: column; gap: 4px; }
  .row {
    position: relative; display: flex; align-items: center; gap: 16px; padding: 12px 16px 12px 12px;
    border-radius: 20px; transition: background 200ms, border-radius 300ms;
  }
  .row:hover { background: var(--md-sys-color-surface-container-low); }
  .row.active { background: var(--md-sys-color-secondary-container); border-radius: 28px; }
  .hit { position: absolute; inset: 0; border: 0; background: transparent; cursor: pointer; border-radius: inherit; }
  .row > :not(.hit) { position: relative; pointer-events: none; }
  .row > m3e-button { pointer-events: auto; }
  .text { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 4px; }
  .name { font-size: 17px; font-weight: 500; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .sub { font-size: 14px; color: var(--md-sys-color-on-surface-variant); display: flex; align-items: center; gap: 6px; }
  .live { width: 8px; height: 8px; border-radius: 50%; background: var(--md-sys-color-primary); animation: pulse 1.4s infinite; }
  @keyframes pulse { 50% { opacity: .3; } }
  .empty { flex: 1; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 12px; text-align: center; padding: 32px; color: var(--md-sys-color-on-surface-variant); }
  .empty p { max-width: 360px; margin: 0 0 8px; }
  .empty .big { --m3e-icon-size: 64px; color: var(--md-sys-color-primary); }
</style>
