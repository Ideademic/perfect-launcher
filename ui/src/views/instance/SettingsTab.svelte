<script lang="ts">
  // Instance settings. Every change saves by itself (debounced), like the global Settings.
  import { onDestroy } from "svelte";
  import { api, loaderLabel, type BackupInfo, type Instance } from "../../lib/api";
  import { app, refreshInstances, toast } from "../../lib/state.svelte";
  import { movedToTrash, trashName } from "../../lib/platform";
  import Field from "../../components/Field.svelte";
  import Prompt from "../../components/Prompt.svelte";
  import JavaPicker from "../../components/JavaPicker.svelte";
  import MemorySlider from "../../components/MemorySlider.svelte";
  import WindowSize from "../../components/WindowSize.svelte";

  let { instance, onpickicon, onchangeversion }: { instance: Instance; onpickicon: () => void; onchangeversion: () => void } = $props();

  // The fields this tab edits. The tab is remounted per instance (see InstanceDetail).
  // svelte-ignore state_referenced_locally
  let name = $state(instance.name);
  // svelte-ignore state_referenced_locally
  let memory = $state<number | null>(instance.memory_mb);
  // svelte-ignore state_referenced_locally
  let java = $state<string | null>(instance.java_path);
  // svelte-ignore state_referenced_locally
  let jvm = $state(instance.jvm_args.join(" "));
  // svelte-ignore state_referenced_locally
  let resolution = $state<[number, number] | null>(instance.resolution);

  // svelte-ignore state_referenced_locally
  const id = instance.id;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let dirty = false;
  /** Save soon; edits keep pushing the save back a little. */
  function changed() { dirty = true; clearTimeout(timer); timer = setTimeout(flush, 500); }
  /** Save now if anything changed (also on leaving the tab or switching instances). */
  async function flush() {
    clearTimeout(timer);
    if (!dirty) return;
    dirty = false;
    // Start from the newest copy, so changes made elsewhere (icon, play time) aren't undone.
    const base = app.instances.find((i) => i.id === id);
    if (!base) return;
    try {
      await api.updateInstance({
        ...($state.snapshot(base) as Instance), name: name.trim() || base.name, memory_mb: memory, java_path: java,
        jvm_args: jvm.split(/\s+/).filter(Boolean), resolution,
      });
      await refreshInstances();
    } catch (e) { toast(String(e), true); }
  }
  onDestroy(() => { flush(); });

  let busy = $derived(app.running.includes(id) || !!app.progress[id]);
  let deleting = $state<{ backups: BackupInfo; withBackups: boolean } | null>(null);
  async function askDelete() {
    try { deleting = { backups: await api.instanceBackups(id), withBackups: false }; }
    catch { deleting = { backups: { count: 0, size: 0 }, withBackups: false }; }
  }
  async function remove() {
    const d = deleting;
    deleting = null;
    if (!d) return;
    clearTimeout(timer); dirty = false;
    try {
      await api.deleteInstance(id, d.withBackups);
      app.selected = null;
      await refreshInstances();
      toast(`${movedToTrash}: ${instance.name}${d.backups.count && !d.withBackups ? ". Its world backups were kept." : ""}`);
    } catch (e) { toast(String(e), true); }
  }
  const mb = (b: number) => (b >= 1 << 30 ? `${(b / (1 << 30)).toFixed(1)} GB` : `${Math.max(1, Math.round(b / (1 << 20)))} MB`);
</script>

<div class="form">
  <div class="row version">
    <div>
      <div class="vlabel">Version</div>
      <div>Minecraft {instance.minecraft} · {loaderLabel[instance.loader.kind]}{instance.loader.version ? ` ${instance.loader.version}` : ""}</div>
    </div>
    <m3e-button variant="tonal" size="small" onclick={onchangeversion}><m3e-icon variant="rounded" slot="icon" name="swap_vert"></m3e-icon>Change…</m3e-button>
  </div>
  <Field label="Name"><input bind:value={name} oninput={changed} onblur={flush} /></Field>
  <div class="row"><span>Icon</span>
    <m3e-button variant="tonal" size="small" onclick={onpickicon}><m3e-icon variant="rounded" slot="icon" name="interests"></m3e-icon>Change icon</m3e-button></div>

  <label class="row"><span>Use default memory ({((app.settings?.memory_mb ?? 4096) / 1024).toFixed(1)} GB)</span>
    <input type="checkbox" class="switch" checked={memory === null}
           onchange={(e) => { memory = (e.target as HTMLInputElement).checked ? null : (app.settings?.memory_mb ?? 4096); changed(); }} /></label>
  {#if memory !== null}
    <MemorySlider value={memory} onchange={(v) => { memory = v; changed(); }} />
  {/if}

  <JavaPicker value={java} onchange={(v) => { java = v; changed(); }}
              automatic={app.settings?.java_path ? "Same as Settings" : "Automatic (recommended)"}
              hint="Automatic picks a Java that fits this Minecraft version, and asks before downloading one." />

  <WindowSize value={resolution} onchange={(v) => { resolution = v; changed(); }}
              defaultLabel={app.settings?.resolution ? `Same as Settings (${app.settings.resolution[0]} × ${app.settings.resolution[1]})` : "Same as Settings (Minecraft's default)"} />

  <Field label="Extra Java arguments" hint="Optional, added after the ones in Settings. Most people never need these.">
    <input bind:value={jvm} oninput={changed} onblur={flush} placeholder="-XX:+UseZGC" />
  </Field>

  <div class="actions">
    <m3e-button variant="text" disabled={busy} onclick={askDelete}><m3e-icon variant="rounded" slot="icon" name="delete"></m3e-icon>Delete instance</m3e-button>
    {#if busy}<span class="hint">Quit the game to delete this instance.</span>{/if}
    <span class="grow"></span>
    <span class="hint">Changes save automatically.</span>
  </div>
</div>

{#if deleting}
  {@const d = deleting}
  <Prompt icon="delete" title="Delete {instance.name}?" onclose={() => (deleting = null)}>
    <p>Its worlds, mods, screenshots and settings move to the {trashName}, so you can still get them back from there.</p>
    {#if d.backups.count}
      <p><strong>It has {d.backups.count === 1 ? "a world backup" : `${d.backups.count} world backups`} ({mb(d.backups.size)}).</strong></p>
      <label class="choice"><input type="radio" name="backups" checked={!d.withBackups} onchange={() => (d.withBackups = false)} /> Keep the backups (they stay in the launcher's backups folder)</label>
      <label class="choice"><input type="radio" name="backups" checked={d.withBackups} onchange={() => (d.withBackups = true)} /> Move the backups to the {trashName} too</label>
    {/if}
    {#snippet actions()}
      <m3e-button variant="text" onclick={() => (deleting = null)}>Cancel</m3e-button>
      <m3e-button variant="filled" class="danger" onclick={remove}>Delete</m3e-button>
    {/snippet}
  </Prompt>
{/if}

<style>
  .version { padding: 14px 16px; border-radius: 20px; background: var(--md-sys-color-surface-container); }
  .vlabel { font-size: 13px; font-weight: 500; color: var(--md-sys-color-on-surface-variant); }
  .form { display: flex; flex-direction: column; gap: 18px; overflow: auto; padding-bottom: 8px; }
  .row { display: flex; align-items: center; justify-content: space-between; gap: 12px; font-size: 15px; }
  .actions { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
  .grow { flex: 1; }
  .hint { font-size: 13px; color: var(--md-sys-color-on-surface-variant); }
  .choice { display: flex; gap: 8px; align-items: center; color: var(--md-sys-color-on-surface); }
  .choice input { accent-color: var(--md-sys-color-primary); }
  :global(.danger) { --m3e-filled-button-container-color: var(--md-sys-color-error); --m3e-filled-button-label-text-color: var(--md-sys-color-on-error); }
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
