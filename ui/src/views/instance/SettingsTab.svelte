<script lang="ts">
  import { api, loaderLabel, type Instance } from "../../lib/api";
  import { app, refreshInstances, toast } from "../../lib/state.svelte";
  import Field from "../../components/Field.svelte";

  let { instance, onpickicon, onchangeversion }: { instance: Instance; onpickicon: () => void; onchangeversion: () => void } = $props();
  let confirmDelete = $state(false);
  let name = $state(""), memory = $state(0), useDefaultMemory = $state(true), jvm = $state("");
  $effect(() => {
    name = instance.name;
    useDefaultMemory = instance.memory_mb === null;
    memory = instance.memory_mb ?? app.settings?.memory_mb ?? 4096;
    jvm = instance.jvm_args.join(" ");
    confirmDelete = false;
  });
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
</script>

  <div class="form">
  <div class="row version">
    <div>
      <div class="vlabel">Version</div>
      <div>Minecraft {instance.minecraft} · {loaderLabel[instance.loader.kind]}{instance.loader.version ? ` ${instance.loader.version}` : ""}</div>
    </div>
    <m3e-button variant="tonal" size="small" onclick={onchangeversion}><m3e-icon variant="rounded" slot="icon" name="swap_vert"></m3e-icon>Change…</m3e-button>
  </div>
    <Field label="Name"><input bind:value={name} /></Field>
    <div class="row"><span>Icon</span>
      <m3e-button variant="tonal" size="small" onclick={onpickicon}><m3e-icon variant="rounded" slot="icon" name="interests"></m3e-icon>Change icon</m3e-button></div>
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

<style>
  .version { padding: 14px 16px; border-radius: 20px; background: var(--md-sys-color-surface-container); }
  .vlabel { font-size: 13px; font-weight: 500; color: var(--md-sys-color-on-surface-variant); }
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
  :global(.range) { accent-color: var(--md-sys-color-primary); height: 32px !important; padding: 0 !important; background: transparent !important; appearance: auto !important; }
</style>
