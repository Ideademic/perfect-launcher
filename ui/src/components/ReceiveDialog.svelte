<script lang="ts">
  import { packReady } from "../lib/instanceActions";
  import { reviewImport } from "../lib/sources.svelte";
  import { onDestroy } from "svelte";
  import { api } from "../lib/api";
  import { app, launch, refreshInstances, toast } from "../lib/state.svelte";
  import { cleanCode, formatCode, receive, type ReceiveStatus } from "../lib/p2p";
  import { formatBytes, formatNumber, t } from "../lib/i18n/index.svelte";

  let { onclose }: { onclose: () => void } = $props();

  let input = $state("");
  let code = $derived(cleanCode(input));
  let phase = $state<"enter" | "connecting" | "importing">("enter");
  let status = $state<ReceiveStatus | null>(null);
  let error = $state<string | null>(null);
  let abort: AbortController | null = null;

  const mb = (b: number) => formatBytes(b);

  async function connect() {
    if (code.length !== 10) { error = t("receive.codeLength"); return; }
    error = null; phase = "connecting"; status = null;
    abort = new AbortController();
    try {
      const { info, bytes } = await receive(code, (s) => (status = s), abort.signal);
      phase = "importing";
      const r = await api.importModpackBytes(bytes);
      await refreshInstances();
      app.view = "library"; app.selected = r.instance.id;
      packReady(r.instance, "imported", r.manual.length, launch);
      reviewImport(r);
      onclose();
    } catch (e) {
      if (String(e) === "Cancelled") return;
      error = String(e); phase = "enter";
    } finally { abort = null; }
  }
  function cancel() { abort?.abort(); onclose(); }
  onDestroy(() => abort?.abort());

  function onInput(e: Event) {
    const digits = cleanCode((e.target as HTMLInputElement).value).slice(0, 10);
    input = digits.length > 3 ? formatCode(digits).trim() : digits;
  }
</script>

<svelte:window onkeydown={(e) => e.key === "Escape" && phase !== "importing" && cancel()} />
<div class="scrim" onclick={() => phase === "enter" && cancel()} role="presentation"></div>
<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="rx-title">
  <m3e-icon variant="rounded" name="cloud_download" class="hero"></m3e-icon>
  <h2 id="rx-title">{t("library.importP2p")}</h2>
  {#if phase === "enter"}
    <p>{t("receive.enterCode")}</p>
    <!-- svelte-ignore a11y_autofocus -->
    <input class="code" value={input} oninput={onInput} inputmode="numeric" autocomplete="off" placeholder="000 000 0000" autofocus
      onkeydown={(e) => e.key === "Enter" && connect()} aria-label={t("receive.code")} />
    {#if error}<div class="error">{error}</div>{/if}
    <div class="actions">
      <m3e-button variant="text" onclick={cancel}>{t("common.cancel")}</m3e-button>
      <m3e-button variant="filled" disabled={code.length !== 10} onclick={connect}>{t("receive.connect")}</m3e-button>
    </div>
  {:else}
    <div class="status">
      {#if phase === "importing"}
        <m3e-loading-indicator></m3e-loading-indicator>
        <span>{status?.phase === "receiving" ? t("receive.importingName", { name: status.name }) : t("receive.importingPack")}</span>
        <span class="muted">{t("receive.downloadingMods")}</span>
      {:else if status?.phase === "receiving"}
        <span>{t("receive.receiving", { name: status.name })}</span>
        <m3e-linear-progress-indicator mode={status.progress > 0 ? "determinate" : "indeterminate"} value={Math.round(status.progress * 100)}></m3e-linear-progress-indicator>
        <span class="muted">{status.size ? t("receive.progressOf", { percent: formatNumber(status.progress, { style: "percent" }), size: mb(status.size) }) : formatNumber(status.progress, { style: "percent" })}</span>
      {:else}
        <m3e-loading-indicator></m3e-loading-indicator>
        <span>{t("receive.looking")}</span>
        <span class="muted">{t("receive.codeShown", { code: formatCode(code) })}</span>
      {/if}
    </div>
    {#if phase === "connecting"}
      <div class="actions"><m3e-button variant="text" onclick={cancel}>{t("common.cancel")}</m3e-button></div>
    {/if}
  {/if}
</div>

<style>
  .scrim { position: fixed; inset: 0; background: rgb(0 0 0 / .32); animation: fade 200ms; z-index: 10; }
  .dialog {
    position: fixed; z-index: 11; left: 50%; top: 50%; transform: translate(-50%, -50%);
    width: min(440px, calc(100vw - 48px)); padding: 24px; border-radius: 28px;
    background: var(--md-sys-color-surface-container-high); color: var(--md-sys-color-on-surface);
    display: flex; flex-direction: column; gap: 14px;
    animation: rise 400ms cubic-bezier(.2, 1.3, .4, 1);
  }
  :global(.dialog .hero) { --m3e-icon-size: 32px; color: var(--md-sys-color-secondary); align-self: center; }
  h2 { margin: 0; font-size: 24px; font-weight: 400; text-align: center; }
  p { margin: 0; font-size: 14px; line-height: 1.5; color: var(--md-sys-color-on-surface-variant); text-align: center; }
  .code {
    font: 500 30px/1 ui-monospace, "SF Mono", Menlo, monospace; letter-spacing: .06em; text-align: center;
    height: 64px; border-radius: 20px; border: 2px solid transparent; outline: 0;
    background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface);
  }
  .code:focus { border-color: var(--md-sys-color-primary); }
  .status { display: flex; flex-direction: column; align-items: center; gap: 10px; padding: 12px 0; text-align: center; }
  .status m3e-linear-progress-indicator { width: 100%; }
  .muted { font-size: 13px; color: var(--md-sys-color-on-surface-variant); }
  .error { padding: 10px 14px; border-radius: 14px; font-size: 13px; line-height: 1.5; background: var(--md-sys-color-error-container); color: var(--md-sys-color-on-error-container); }
  .actions { display: flex; justify-content: flex-end; gap: 8px; margin-top: 6px; }
  @keyframes fade { from { opacity: 0; } }
  @keyframes rise { from { opacity: 0; transform: translate(-50%, -46%) scale(.96); } }
</style>
