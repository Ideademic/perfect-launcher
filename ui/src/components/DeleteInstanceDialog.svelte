<script lang="ts">
  // Delete an instance: it moves to the Trash; world backups are kept unless asked otherwise.
  import { api, type BackupInfo, type Instance } from "../lib/api";
  import { app, refreshInstances, toast } from "../lib/state.svelte";
  import { movedToTrash, trashName } from "../lib/platform";
  import Prompt from "./Prompt.svelte";
  import { formatBytes, t } from "../lib/i18n/index.svelte";

  let { instance, onclose }: { instance: Instance; onclose: () => void } = $props();
  let backups = $state<BackupInfo>({ count: 0, size: 0 });
  let withBackups = $state(false);
  let busy = $derived(app.running.includes(instance.id) || !!app.progress[instance.id]);
  // svelte-ignore state_referenced_locally
  api.instanceBackups(instance.id).then((b) => (backups = b)).catch(() => {});

  async function remove() {
    if (busy) return;
    // Read everything now: once the dialog closes and the list refreshes, `instance` is gone.
    const { id, name } = instance;
    const keptBackups = backups.count > 0 && !withBackups;
    const trashBackups = withBackups;
    onclose();
    try {
      await api.deleteInstance(id, trashBackups);
      if (app.selected === id) app.selected = null;
      await refreshInstances();
      toast(`${movedToTrash()}: ${name}${keptBackups ? t("deleteInstance.backupsKeptSuffix") : ""}`);
    } catch (e) { toast(String(e), true); }
  }
  const mb = (b: number) => formatBytes(b, { minKb: true });
</script>

<Prompt icon="delete" title={t("deleteInstance.title", { name: instance.name })} {onclose} onsubmit={remove}>
  {#if busy}
    <p><strong>{t("deleteInstance.quitFirst")}</strong> {t("deleteInstance.quitFirstText")}</p>
  {:else}
    <p>{t("deleteInstance.text", { trash: trashName() })}</p>
    {#if backups.count}
      <p><strong>{t("deleteInstance.hasBackups", { count: backups.count, size: mb(backups.size) })}</strong></p>
      <label class="choice"><input type="radio" name="backups" checked={!withBackups} onchange={() => (withBackups = false)} /> {t("deleteInstance.keepBackups")}</label>
      <label class="choice"><input type="radio" name="backups" checked={withBackups} onchange={() => (withBackups = true)} /> {t("deleteInstance.trashBackups", { trash: trashName() })}</label>
    {/if}
  {/if}
  {#snippet actions()}
    <m3e-button variant="text" onclick={onclose}>{t("common.cancel")}</m3e-button>
    <m3e-button variant="filled" class="danger" disabled={busy} onclick={remove}>{t("common.delete")}</m3e-button>
  {/snippet}
</Prompt>

<style>
  .choice { display: flex; gap: 8px; align-items: center; color: var(--md-sys-color-on-surface); }
  .choice input { accent-color: var(--md-sys-color-primary); }
  :global(.danger) { --m3e-filled-button-container-color: var(--md-sys-color-error); --m3e-filled-button-label-text-color: var(--md-sys-color-on-error); color: var(--md-sys-color-on-error); }
</style>
