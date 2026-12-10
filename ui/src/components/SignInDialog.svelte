<script lang="ts">
  // Microsoft sign-in with a device code: open the plain verification page (never a ?otc= link,
  // Microsoft rejects that for this app), copy the code, and wait for the person to finish.
  import { api, openUrl, type DeviceCode } from "../lib/api";
  import { app, toast } from "../lib/state.svelte";
  import Modal from "./Modal.svelte";

  let { onclose }: { onclose: () => void } = $props();
  let code = $state<DeviceCode | null>(null);
  let copied = $state(false);
  let closed = false;

  async function start() {
    try {
      const dc = await api.beginSignIn();
      if (closed) return;
      code = dc;
      await navigator.clipboard.writeText(dc.user_code).then(() => (copied = true)).catch(() => {});
      await openUrl(dc.verification_uri);
      const list = await api.finishSignIn(dc);
      if (closed) return;
      app.accounts = list;
      const who = list.accounts.find((a) => a.uuid === list.active);
      toast(who ? `Signed in as ${who.name}` : "Signed in");
      onclose();
    } catch (e) {
      if (!closed) { toast(String(e), true); onclose(); }
    }
  }
  start();
  function close() { closed = true; onclose(); }
</script>

<Modal title="Add a Microsoft account" onclose={close}>
  <div class="signin">
    {#if code}
      <m3e-loading-indicator variant="contained"></m3e-loading-indicator>
      <h3>Finish signing in in your browser</h3>
      <p>We opened microsoft.com/link. Paste this code there:</p>
      <button class="code" onclick={() => { navigator.clipboard.writeText(code!.user_code); copied = true; }}>{code.user_code}</button>
      <p class="muted">{copied ? "Copied to your clipboard." : "Click the code to copy it."} This updates by itself when you're done.</p>
      <m3e-button variant="text" onclick={() => openUrl(code!.verification_uri)}>Open the page again</m3e-button>
    {:else}
      <m3e-loading-indicator></m3e-loading-indicator>
      <p>Contacting Microsoft…</p>
    {/if}
    <p class="muted small">Sign-in happens on microsoft.com in your own browser. Perfect Launcher never sees your password and doesn't register any link handlers, so other apps' sign-ins keep working.</p>
  </div>
  {#snippet actions()}
    <m3e-button variant="text" onclick={close}>Cancel</m3e-button>
  {/snippet}
</Modal>

<style>
  .signin { display: flex; flex-direction: column; align-items: center; gap: 8px; text-align: center; }
  h3 { margin: 8px 0 0; font-size: 20px; font-weight: 500; }
  p { margin: 0; }
  .code {
    font: 600 32px/1 ui-monospace, "SF Mono", Menlo, monospace; letter-spacing: .12em; cursor: pointer;
    padding: 14px 24px; border: 0; border-radius: 20px; margin: 8px 0;
    background: var(--md-sys-color-surface); color: var(--md-sys-color-primary);
    transition: border-radius 300ms cubic-bezier(.2,1.4,.4,1);
  }
  .code:hover { border-radius: 32px; }
  .muted { color: var(--md-sys-color-on-surface-variant); }
  .small { font-size: 12px; max-width: 420px; margin-top: 8px; }
</style>
