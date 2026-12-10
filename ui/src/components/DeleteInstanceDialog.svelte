<script lang="ts">
  // Delete an instance: it moves to the Trash; world backups are kept unless asked otherwise.
  import { api, type BackupInfo, type Instance } from "../lib/api";
  import { app, refreshInstances, toast } from "../lib/state.svelte";
  import { movedToTrash, trashName } from "../lib/platform";
  import Prompt from "./Prompt.svelte";

  let { instance, onclose }: { instance: Instance; onclose: () => void } = $props();
  let backups = $state<BackupInfo>({ count: 0, size: 0 });
  let withBackups = $state(false);
  let busy = $derived(app.running.includes(instance.id) || !!app.progress[instance.id]);
  // svelte-ignore state_referenced_locally
  api.instanceBackups(instance.id).then((b) => (backups = b)).catch(() => {});

  async function remove() {
    if (busy) return;
    onclose();
    try {
      await api.deleteInstance(instance.id, withBackups);
      if (app.selected === instance.id) app.selected = null;
      await refreshInstances();
      toast(`${movedToTrash()}: ${instance.name}${backups.count && !withBackups ? ". Its world backups were kept." : ""}`);
    } catch (e) { toast(String(e), true); }
  }
  const mb = (b: number) => (b >= 1 << 30 ? `${(b / (1 << 30)).toFixed(1)} GB` : `${Math.max(1, Math.round(b / (1 << 20)))} MB`);
</script>

<Prompt icon="delete" title="Delete {instance.name}?" {onclose} onsubmit={remove}>
  {#if busy}
    <p><strong>Quit the game first.</strong> An instance can't be deleted while it's running or starting.</p>
  {:else}
    <p>Its worlds, mods, screenshots and settings move to the {trashName()}, so you can still get them back from there.</p>
    {#if backups.count}
      <p><strong>It has {backups.count === 1 ? "a world backup" : `${backups.count} world backups`} ({mb(backups.size)}).</strong></p>
      <label class="choice"><input type="radio" name="backups" checked={!withBackups} onchange={() => (withBackups = false)} /> Keep the backups (they stay in the launcher's backups folder)</label>
      <label class="choice"><input type="radio" name="backups" checked={withBackups} onchange={() => (withBackups = true)} /> Move the backups to the {trashName()} too</label>
    {/if}
  {/if}
  {#snippet actions()}
    <m3e-button variant="text" onclick={onclose}>Cancel</m3e-button>
    <m3e-button variant="filled" class="danger" disabled={busy} onclick={remove}>Delete</m3e-button>
  {/snippet}
</Prompt>

<style>
  .choice { display: flex; gap: 8px; align-items: center; color: var(--md-sys-color-on-surface); }
  .choice input { accent-color: var(--md-sys-color-primary); }
  :global(.danger) { --m3e-filled-button-container-color: var(--md-sys-color-error); --m3e-filled-button-label-text-color: var(--md-sys-color-on-error); color: var(--md-sys-color-on-error); }
</style>
