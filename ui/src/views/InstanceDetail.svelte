<script lang="ts">
  import { api, loaderLabel, openPath, type Instance } from "../lib/api";
  import { app, refreshInstances, toast, launch } from "../lib/state.svelte";
  import LoaderBadge from "../components/LoaderBadge.svelte";
  import Field from "../components/Field.svelte";
  import Choice from "../components/Choice.svelte";

  let { instance, onclose }: { instance: Instance; onclose: () => void } = $props();
  let tab = $state<"logs" | "settings">("logs");
  let logEl = $state<HTMLElement>();
  let logs = $derived(app.logs[instance.id] ?? []);
  let running = $derived(app.running.includes(instance.id));
  let confirmDelete = $state(false);

  let name = $state(""), memory = $state(0), useDefaultMemory = $state(true), jvm = $state("");
  $effect(() => {
    name = instance.name;
    useDefaultMemory = instance.memory_mb === null;
    memory = instance.memory_mb ?? app.settings?.memory_mb ?? 4096;
    jvm = instance.jvm_args.join(" ");
    confirmDelete = false;
  });

  $effect(() => { logs.length; if (logEl) queueMicrotask(() => logEl!.scrollTo({ top: logEl!.scrollHeight })); });

  async function save() {
    try {
      await api.updateInstance({ ...$state.snapshot(instance) as Instance, name: name.trim() || instance.name,
        memory_mb: useDefaultMemory ? null : memory, jvm_args: jvm.split(/\s+/).filter(Boolean) });
      await refreshInstances();
      toast("Saved");
    } catch (e) { toast(String(e), true); }
  }
  async function remove() {
    try { await api.deleteInstance(instance.id); app.selected = null; await refreshInstances(); }
    catch (e) { toast(String(e), true); }
  }
  async function folder() {
    try { await openPath(await api.instanceFolder(instance.id)); } catch (e) { toast(String(e), true); }
  }
  function copyLog() { navigator.clipboard.writeText(logs.join("\n")); toast("Log copied"); }
</script>

<section class="detail">
  <header>
    <LoaderBadge {instance} size={72} />
    <div class="title">
      <h2>{instance.name}</h2>
      <div class="chips">
        <span class="chip">{instance.minecraft}</span>
        <span class="chip">{loaderLabel[instance.loader.kind]}{instance.loader.version ? ` ${instance.loader.version}` : ""}</span>
      </div>
    </div>
    <m3e-icon-button onclick={onclose} aria-label="Close"><m3e-icon variant="rounded" name="close"></m3e-icon></m3e-icon-button>
  </header>

  <div class="toolbar">
    {#if running}
      <m3e-button variant="tonal" size="medium" onclick={() => api.stop(instance.id)}><m3e-icon variant="rounded" slot="icon" name="stop"></m3e-icon>Stop</m3e-button>
    {:else}
      <m3e-button variant="filled" size="medium" disabled={!!app.progress[instance.id]} onclick={() => launch(instance.id)}><m3e-icon variant="rounded" slot="icon" name="play_arrow" filled></m3e-icon>Play</m3e-button>
    {/if}
    <m3e-button variant="outlined" size="medium" onclick={folder}><m3e-icon variant="rounded" slot="icon" name="folder_open"></m3e-icon>Folder</m3e-button>
  </div>

  <Choice bind:value={tab} label="Section" options={[{ value: "logs", label: "Log" }, { value: "settings", label: "Settings" }]} />

  {#if tab === "logs"}
    <div class="log" bind:this={logEl}>
      {#if logs.length === 0}
        <div class="nolog">The game's log appears here while it runs.</div>
      {:else}
        {#each logs as line}<div class:err={line.includes("ERROR") || line.startsWith("[stderr]")} class:warn={line.includes("WARN")}>{line}</div>{/each}
      {/if}
    </div>
    {#if logs.length}<div class="logbar"><m3e-button variant="text" size="small" onclick={copyLog}><m3e-icon variant="rounded" slot="icon" name="content_copy"></m3e-icon>Copy log</m3e-button></div>{/if}
  {:else}
    <div class="form">
      <Field label="Name"><input bind:value={name} /></Field>
      <label class="row"><span>Use default memory ({app.settings?.memory_mb} MB)</span>
        <input type="checkbox" class="switch" bind:checked={useDefaultMemory} /></label>
      {#if !useDefaultMemory}
        <Field label="Memory: {(memory / 1024).toFixed(1)} GB">
          <input type="range" min="1024" max="16384" step="512" bind:value={memory} class="range" />
        </Field>
      {/if}
      <Field label="Extra Java arguments" hint="Optional. Most people never need these."><input bind:value={jvm} placeholder="-XX:+UseZGC" /></Field>
      <div class="actions">
        {#if confirmDelete}
          <span class="warn-text">Delete worlds, mods and settings for this instance?</span>
          <m3e-button variant="text" onclick={() => (confirmDelete = false)}>Keep</m3e-button>
          <m3e-button variant="filled" class="danger" onclick={remove}>Delete</m3e-button>
        {:else}
          <m3e-button variant="text" onclick={() => (confirmDelete = true)}><m3e-icon variant="rounded" slot="icon" name="delete"></m3e-icon>Delete instance</m3e-button>
          <span class="grow"></span>
          <m3e-button variant="filled" onclick={save}>Save</m3e-button>
        {/if}
      </div>
    </div>
  {/if}
</section>

<style>
  .detail {
    margin: 12px; border-radius: 28px; padding: 24px; min-width: 0; overflow: hidden;
    background: var(--md-sys-color-surface-container-low); display: flex; flex-direction: column; gap: 16px;
    animation: slide 450ms cubic-bezier(.2, 1.2, .4, 1);
  }
  @keyframes slide { from { opacity: 0; transform: translateX(32px); } }
  header { display: flex; gap: 16px; align-items: center; }
  .title { flex: 1; min-width: 0; }
  h2 { margin: 0 0 6px; font-size: 26px; font-weight: 500; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .chips { display: flex; gap: 6px; }
  .chip { font-size: 12px; font-weight: 500; padding: 4px 10px; border-radius: 8px; background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface-variant); }
  .toolbar { display: flex; gap: 8px; }
  .log {
    flex: 1; overflow: auto; border-radius: 20px; padding: 12px 14px;
    background: var(--md-sys-color-surface-container-lowest);
    font: 12px/1.5 ui-monospace, "SF Mono", Menlo, monospace; user-select: text; white-space: pre-wrap; word-break: break-all;
  }
  .log .err { color: var(--md-sys-color-error); }
  .log .warn { color: var(--md-sys-color-tertiary); }
  .nolog { color: var(--md-sys-color-on-surface-variant); font-family: inherit; }
  .logbar { display: flex; justify-content: flex-end; margin-top: -8px; }
  .form { display: flex; flex-direction: column; gap: 18px; overflow: auto; }
  .row { display: flex; align-items: center; justify-content: space-between; gap: 12px; font-size: 15px; }
  .actions { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
  .grow { flex: 1; }
  .warn-text { flex: 1; color: var(--md-sys-color-error); font-size: 14px; }
  .danger { --m3e-filled-button-container-color: var(--md-sys-color-error); --m3e-filled-button-label-text-color: var(--md-sys-color-on-error); }
  :global(.switch) {
    appearance: none; width: 52px; height: 32px; border-radius: 16px; position: relative; cursor: pointer; flex: none;
    background: var(--md-sys-color-surface-container-highest); border: 2px solid var(--md-sys-color-outline); transition: background 200ms;
  }
  :global(.switch)::after {
    content: ""; position: absolute; top: 50%; left: 6px; width: 16px; height: 16px; border-radius: 50%;
    background: var(--md-sys-color-outline); transform: translateY(-50%); transition: all 300ms cubic-bezier(.2, 1.4, .4, 1);
  }
  :global(.switch:checked) { background: var(--md-sys-color-primary); border-color: var(--md-sys-color-primary); }
  :global(.switch:checked)::after { left: 22px; width: 24px; height: 24px; background: var(--md-sys-color-on-primary); }
  :global(.range) { accent-color: var(--md-sys-color-primary); height: 32px !important; padding: 0 !important; background: transparent !important; appearance: auto !important; }
</style>
