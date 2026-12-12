<script lang="ts">
  // A friend pushed a new version of a shared pack: what changes, and Update / Don't update / Don't ask again.
  // Opened from the Library badge, the instance, its Sharing tab, and Play (which continues afterwards).
  import { api, type QuickPlay } from "../lib/api";
  import { app, launch, receivedShare, refreshInstances, refreshSharing, toast } from "../lib/state.svelte";
  import { friendName, shareError } from "../lib/shareActions.svelte";
  import { t } from "../lib/i18n/index.svelte";
  import { notify, startTask } from "../lib/inbox.svelte";
  import Modal from "./Modal.svelte";
  import ShareChangesList from "./ShareChangesList.svelte";

  let { id, play, quickPlay, onclose }: { id: string; play: boolean; quickPlay: QuickPlay | null; onclose: () => void } = $props();
  let share = $derived(receivedShare(id));
  let inst = $derived(app.instances.find((i) => i.id === id));
  let busy = $state(false);

  function done(thenPlay: boolean) {
    onclose();
    if (thenPlay && play) launch(id, quickPlay, false);
  }

  async function update() {
    if (!share) return;
    busy = true;
    const task = startTask();
    const name = inst?.name ?? share.name;
    try {
      const r = await api.shareUpdate(id);
      await Promise.all([refreshInstances(), refreshSharing()]);
      app.contentAdded[id] = (app.contentAdded[id] ?? 0) + 1;
      const kept = r.kept_changes.length ? ` ${t("sharing.update.kept", { count: r.kept_changes.length })}` : "";
      toast(t("sharing.update.done", { name: inst?.name ?? share.name }) + kept);
      for (const n of r.notes) toast(n);
      notify(task, "share-updated", "packs", { name, instance: id });
      done(true);
    } catch (e) {
      const error = shareError(e, share.from_name);
      toast(error, true); busy = false;
      notify(task, "share-update-failed", "problems", { name, error, instance: id }, { failed: true });
    }
  }
  async function dontAsk() {
    busy = true;
    try { await api.shareDismiss(id); await refreshSharing(); } catch (e) { toast(String(e), true); }
    done(true);
  }
</script>

{#if share}
  <Modal title={t("sharing.update.title", { name: inst?.name ?? share.name })} {busy} onclose={() => !busy && done(false)} onsubmit={update} width={520}>
    <p class="lead">{t("sharing.update.lead", { friend: friendName(share.from_name), from: String(share.installed ?? "?"), to: String(share.version) })}</p>
    {#if share.changes}
      <div class="box"><ShareChangesList changes={share.changes} /></div>
    {/if}
    <p class="safe"><m3e-icon variant="rounded" name="verified_user"></m3e-icon><span>{t("sharing.update.safe")}</span></p>
    {#if busy}
      <div class="working"><m3e-loading-indicator></m3e-loading-indicator><span>{t("sharing.update.working")}</span></div>
    {/if}
    {#snippet actions()}
      <m3e-button variant="text" disabled={busy} onclick={dontAsk}>{t("sharing.update.dontAsk")}</m3e-button>
      <m3e-button variant="outlined" disabled={busy} onclick={() => done(true)}>{play ? t("sharing.update.notNowPlay") : t("sharing.update.notNow")}</m3e-button>
      <m3e-button variant="filled" disabled={busy} onclick={update}><m3e-icon variant="rounded" slot="icon" name="download"></m3e-icon>{t("sharing.update.update")}</m3e-button>
    {/snippet}
  </Modal>
{/if}

<style>
  .lead { margin: 0; color: var(--md-sys-color-on-surface-variant); }
  .box { padding: 14px 16px; border-radius: 20px; background: var(--md-sys-color-surface-container); }
  .safe { margin: 0; display: flex; gap: 10px; align-items: flex-start; font-size: 13px; color: var(--md-sys-color-on-surface-variant); --m3e-icon-size: 20px; }
  .safe m3e-icon { color: var(--md-sys-color-tertiary); flex: none; }
  .working { display: flex; align-items: center; gap: 12px; font-size: 14px; }
</style>
