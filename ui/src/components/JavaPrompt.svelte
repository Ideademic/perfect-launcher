<script lang="ts">
  import { enterPressesPrimary } from "../lib/dialogKeys";
  import type { NeedsJava } from "../lib/api";
  import { app, downloadJavaAndLaunch, saveSettings } from "../lib/state.svelte";
  import { isMac, thisComputer } from "../lib/platform";

  let { need }: { need: NeedsJava } = $props();
  let always = $state(false);
  const close = () => (app.needsJava = null);
  async function download() {
    if (always) await saveSettings({ auto_download_java: true });
    downloadJavaAndLaunch(need);
  }
  function openSettings() { close(); app.view = "settings"; }
</script>

<svelte:window onkeydown={(e) => { if (e.key === "Escape") { close(); } else enterPressesPrimary(e, "jp-title"); }} />
<div class="scrim" onclick={close} role="presentation"></div>
<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="jp-title">
  <m3e-icon variant="rounded" name="coffee" class="hero"></m3e-icon>
  <h2 id="jp-title">Minecraft {need.minecraft} needs Java {need.major}</h2>
  <p>
    Perfect Launcher didn't find a Java {need.major}{need.intel && isMac ? " for Intel" : ""} it can use on {thisComputer()}.
    It can download one from Mojang (about 100 MB, kept inside Perfect Launcher's folder).
  </p>
  <p class="muted">
    Prefer your own? Install Java {need.major} (for example Temurin) and press Play again, or pick a Java in
    <button class="link" onclick={openSettings}>Settings</button>.
  </p>
  <label class="row"><input type="checkbox" bind:checked={always} /> Download Java automatically from now on</label>
  <div class="actions">
    <m3e-button variant="text" onclick={close}>Cancel</m3e-button>
    <m3e-button variant="filled" onclick={download}>Download Java {need.major}</m3e-button>
  </div>
</div>

<style>
  .scrim { position: fixed; inset: 0; background: rgb(0 0 0 / .32); animation: fade 200ms; z-index: 10; }
  .dialog {
    position: fixed; z-index: 11; left: 50%; top: 50%; transform: translate(-50%, -50%);
    width: min(480px, calc(100vw - 48px)); padding: 24px; border-radius: 28px;
    background: var(--md-sys-color-surface-container-high); color: var(--md-sys-color-on-surface);
    display: flex; flex-direction: column; gap: 14px;
    animation: rise 400ms cubic-bezier(.2, 1.3, .4, 1);
  }
  :global(.dialog .hero) { --m3e-icon-size: 32px; color: var(--md-sys-color-secondary); align-self: center; }
  h2 { margin: 0; font-size: 24px; font-weight: 400; text-align: center; }
  p { margin: 0; font-size: 14px; line-height: 1.5; color: var(--md-sys-color-on-surface-variant); }
  .muted { font-size: 13px; }
  .link { font: inherit; color: var(--md-sys-color-primary); background: none; border: 0; padding: 0; cursor: pointer; text-decoration: underline; }
  .row { display: flex; align-items: center; gap: 8px; font-size: 14px; }
  .actions { display: flex; justify-content: flex-end; gap: 8px; margin-top: 6px; }
  @keyframes fade { from { opacity: 0; } }
  @keyframes rise { from { opacity: 0; transform: translate(-50%, -46%) scale(.96); } }
</style>
