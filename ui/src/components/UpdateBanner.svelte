<script lang="ts">
  import { updater, updateAndRestart, bannerShown } from "../lib/updates.svelte";
  import { app } from "../lib/state.svelte";
  import { t } from "../lib/i18n/index.svelte";
  let pct = $derived(updater.total ? Math.min(100, (updater.done / updater.total) * 100) : 0);
</script>

{#if bannerShown() && updater.available}
  <div class="banner" role="status">
    <m3e-icon variant="rounded" name={updater.phase === "waiting" ? "schedule" : "system_update_alt"}></m3e-icon>
    <div class="text">
      <strong>{t("updates.available", { version: updater.available.version })}</strong>
      {#if updater.phase === "downloading"}
        <span>{t("updates.downloading")} {pct ? `${Math.round(pct)}%` : ""}</span>
        <m3e-linear-progress-indicator mode={updater.total ? "determinate" : "indeterminate"} value={pct}></m3e-linear-progress-indicator>
      {:else if updater.phase === "waiting"}
        <span>{t("updates.waiting")}</span>
      {:else if updater.phase === "installing"}
        <span>{t("updates.installing")}</span>
      {:else if app.running.length}
        <span>{t("updates.afterGame")}</span>
      {/if}
    </div>
    {#if updater.phase === "idle"}
      <m3e-button variant="text" size="small" onclick={() => (updater.dismissed = true)}>{t("common.later")}</m3e-button>
      <m3e-button variant="filled" size="small" onclick={updateAndRestart}>{t("updates.updateAndRestart")}</m3e-button>
    {/if}
  </div>
{/if}

<style>
  .banner {
    position: fixed; right: 20px; bottom: 20px; z-index: 15; width: min(520px, calc(100vw - 136px)); box-sizing: border-box;
    display: flex; align-items: center; gap: 12px; padding: 12px 12px 12px 16px; border-radius: 20px;
    background: var(--md-sys-color-secondary-container); color: var(--md-sys-color-on-secondary-container);
    box-shadow: 0 6px 24px rgb(0 0 0 / .2); animation: pop 350ms cubic-bezier(.2, 1.4, .4, 1);
  }
  .text { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 4px; font-size: 14px; }
  .text span { font-size: 13px; opacity: .85; }
  @keyframes pop { from { transform: translateY(24px) scale(.95); opacity: 0; } }
</style>
