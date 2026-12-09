<script lang="ts">
  import { api, loaderLabel, openPath, type Instance, type InstalledItem } from "../lib/api";
  import { app, refreshInstances, toast, launch } from "../lib/state.svelte";
  import InstanceIcon from "../components/InstanceIcon.svelte";
  import IconPicker from "../components/IconPicker.svelte";
  import Field from "../components/Field.svelte";
  import Choice from "../components/Choice.svelte";

  let { instance, onclose }: { instance: Instance; onclose: () => void } = $props();
  let tab = $state<"content" | "logs" | "settings">("content");
  let items = $state<InstalledItem[]>([]);
  async function loadContent() { try { items = (await api.listContent(instance.id)).items; } catch { items = []; } }
  $effect(() => { instance.id; tab; if (tab === "content") loadContent(); });
  $effect(() => { if (running || app.progress[instance.id]) tab = "logs"; });
  async function removeItem(i: InstalledItem) {
    try { await api.removeContent(instance.id, i.source, i.project_id); await loadContent(); } catch (e) { toast(String(e), true); }
  }
  let logEl = $state<HTMLElement>();
  let logs = $derived(app.logs[instance.id] ?? []);
  let running = $derived(app.running.includes(instance.id));
  let confirmDelete = $state(false);
  let pickingIcon = $state(false);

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
    <button class="icon-btn" onclick={() => (pickingIcon = true)} aria-label="Change icon" title="Change icon">
      <InstanceIcon {instance} size={72} />
      <span class="edit"><m3e-icon variant="rounded" name="edit" filled></m3e-icon></span>
    </button>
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

  <Choice bind:value={tab} label="Section" options={[{ value: "content", label: "Content" }, { value: "logs", label: "Log" }, { value: "settings", label: "Settings" }]} />

  {#if tab === "content"}
    <div class="content-list">
      {#if items.length === 0}
        <div class="nolog">No mods yet. <button class="inline" onclick={() => { app.selected = instance.id; app.view = "browse"; }}>Browse mods</button> to add some{instance.loader.kind === "vanilla" ? " (resource packs and shaders work on vanilla too)" : ""}.</div>
      {:else}
        {#each items.filter((i) => !i.dependency) as i}
          <div class="item">
            <m3e-icon variant="rounded" name={i.kind === "mod" ? "extension" : i.kind === "shader" ? "wb_sunny" : "palette"}></m3e-icon>
            <div class="itext"><div>{i.title}</div><div class="iver">{i.version_name}</div></div>
            <span class="src {i.source}">{i.source === "modrinth" ? "Modrinth" : "CurseForge"}</span>
            {#if i.project_id}<m3e-icon-button aria-label="Remove {i.title}" onclick={() => removeItem(i)}><m3e-icon variant="rounded" name="delete"></m3e-icon></m3e-icon-button>{/if}
          </div>
        {/each}
        {#if items.some((i) => i.dependency)}<div class="deps">+ {items.filter((i) => i.dependency).length} required {items.filter((i) => i.dependency).length === 1 ? "library" : "libraries"}</div>{/if}
      {/if}
    </div>
    <div class="logbar"><m3e-button variant="tonal" size="small" onclick={() => { app.selected = instance.id; app.view = "browse"; }}><m3e-icon variant="rounded" slot="icon" name="add"></m3e-icon>Add content</m3e-button></div>
  {:else if tab === "logs"}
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
      <div class="row"><span>Icon</span>
        <m3e-button variant="tonal" size="small" onclick={() => (pickingIcon = true)}><m3e-icon variant="rounded" slot="icon" name="interests"></m3e-icon>Change icon</m3e-button></div>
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

{#if pickingIcon}
  <IconPicker {instance} onclose={() => (pickingIcon = false)} />
{/if}

<style>
  .detail {
    margin: 12px; border-radius: 28px; padding: 24px; min-width: 0; overflow: hidden;
    background: var(--md-sys-color-surface-container-low); display: flex; flex-direction: column; gap: 16px;
    animation: slide 450ms cubic-bezier(.2, 1.2, .4, 1);
  }
  @keyframes slide { from { opacity: 0; transform: translateX(32px); } }
  header { display: flex; gap: 16px; align-items: center; }
  .title { flex: 1; min-width: 0; }
  .icon-btn { position: relative; border: 0; padding: 0; background: none; cursor: pointer; border-radius: 24px; color: inherit; flex: none; }
  .edit {
    position: absolute; right: -4px; bottom: -4px; width: 28px; height: 28px; border-radius: 50%; display: grid; place-items: center;
    background: var(--md-sys-color-primary); color: var(--md-sys-color-on-primary); --m3e-icon-size: 16px;
    box-shadow: 0 0 0 3px var(--md-sys-color-surface-container-low);
    opacity: 0; transform: scale(.6); transition: opacity 150ms, transform 350ms cubic-bezier(.2, 1.4, .4, 1);
  }
  .icon-btn:hover .edit, .icon-btn:focus-visible .edit { opacity: 1; transform: none; }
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
  .content-list { flex: 1; overflow: auto; display: flex; flex-direction: column; gap: 2px; }
  .item { display: flex; align-items: center; gap: 12px; padding: 8px 8px 8px 14px; border-radius: 16px; }
  .item:hover { background: var(--md-sys-color-surface-container); }
  .itext { flex: 1; min-width: 0; font-size: 15px; }
  .iver { font-size: 12px; color: var(--md-sys-color-on-surface-variant); }
  .deps { font-size: 13px; color: var(--md-sys-color-on-surface-variant); padding: 8px 14px; }
  .src { font-size: 11px; font-weight: 600; padding: 2px 8px; border-radius: 6px; }
  .src.modrinth { background: var(--md-sys-color-primary-container); color: var(--md-sys-color-on-primary-container); }
  .src.curseforge { background: var(--md-sys-color-tertiary-container); color: var(--md-sys-color-on-tertiary-container); }
  .inline { font: inherit; background: none; border: 0; padding: 0; color: var(--md-sys-color-primary); cursor: pointer; text-decoration: underline; }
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
