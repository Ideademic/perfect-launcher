<script lang="ts">
  // Perfect Source Tool: make and update Perfect Launcher sources on GitHub without writing JSON.
  // Token → repository → editor. Opened from Settings → Advanced in its own window.
  import { onMount } from "svelte";
  import { inTauri } from "../lib/api";
  import { t } from "../lib/i18n/index.svelte";
  import { looks } from "../lib/a11yPrefs.svelte";
  import { init, tool } from "./store.svelte";
  import TokenSetup from "./TokenSetup.svelte";
  import RepoPicker from "./RepoPicker.svelte";
  import Editor from "./Editor.svelte";

  let dragging = $state(false);
  const look = $derived(looks(tool.settings));
  onMount(async () => {
    await init();
    if (inTauri) {
      const { getCurrentWebview } = await import("@tauri-apps/api/webview");
      getCurrentWebview().onDragDropEvent((ev) => {
        const p = ev.payload;
        if (p.type === "enter" || p.type === "over") dragging = !!tool.source?.draft.initialized;
        else if (p.type === "leave") dragging = false;
        else if (p.type === "drop") { dragging = false; if (tool.source?.draft.initialized && p.paths.length) tool.dropped = p.paths; }
      });
    }
  });

  // Browser mock: dropped files are real File objects, kept under fake paths.
  async function browserDrop(e: DragEvent) {
    if (inTauri) return;
    e.preventDefault();
    dragging = false;
    const files = [...(e.dataTransfer?.files ?? [])];
    if (!files.length || !tool.source?.draft.initialized) return;
    const { registerMockFiles } = await import("../lib/mockSourceTool");
    tool.dropped = registerMockFiles(files);
  }
</script>

<svelte:window ondragover={(e) => { if (!inTauri && e.dataTransfer?.types.includes("Files")) { e.preventDefault(); dragging = !!tool.source?.draft.initialized; } }}
               ondragleave={(e) => { if (!inTauri && !e.relatedTarget) dragging = false; }} ondrop={browserDrop} />

<m3e-theme color={tool.settings?.accent ?? "#3d7a4f"} scheme={tool.settings?.scheme ?? "auto"} strong-focus
           motion={look.motion === "reduced" ? "standard" : "expressive"} contrast={look.contrast}
           data-motion={look.motion} data-contrast={look.contrast}>
  <div class="tool">
    {#if !tool.ready}
      <div class="center"><m3e-loading-indicator></m3e-loading-indicator></div>
    {:else if !tool.account}
      <TokenSetup />
    {:else if !tool.source}
      <RepoPicker />
    {:else}
      <Editor />
    {/if}
  </div>
  {#if dragging}
    <div class="drop"><div class="card"><m3e-icon variant="rounded" name="upload_file"></m3e-icon>{t("sourceTool.dropFiles")}</div></div>
  {/if}
  {#if tool.toast}
    <div class="toast" class:error={tool.toast.error} role={tool.toast.error ? "alert" : "status"}>
      <span>{tool.toast.text}</span>
      <m3e-icon-button onclick={() => (tool.toast = null)} aria-label={t("common.dismiss")}><m3e-icon variant="rounded" name="close"></m3e-icon></m3e-icon-button>
    </div>
  {/if}
</m3e-theme>

<style>
  .tool { height: 100vh; background: var(--md-sys-color-surface); color: var(--md-sys-color-on-surface); display: flex; flex-direction: column; overflow: hidden; }
  .center { flex: 1; display: grid; place-items: center; }
  .drop {
    position: fixed; inset: 16px; border-radius: 32px; border: 3px dashed var(--md-sys-color-primary); pointer-events: none; z-index: 30;
    background: color-mix(in srgb, var(--md-sys-color-primary-container) 55%, transparent); display: grid; place-content: center;
  }
  .card { display: flex; align-items: center; gap: 10px; padding: 18px 28px; border-radius: 28px; font-size: 18px; font-weight: 500;
    background: var(--md-sys-color-primary-container); color: var(--md-sys-color-on-primary-container); --m3e-icon-size: 32px; }
  .toast {
    position: fixed; left: 50%; bottom: 24px; transform: translateX(-50%); z-index: 40;
    display: flex; align-items: center; gap: 8px; max-width: min(640px, calc(100vw - 48px));
    padding: 6px 6px 6px 20px; border-radius: 16px; user-select: text;
    background: var(--md-sys-color-inverse-surface); color: var(--md-sys-color-inverse-on-surface);
    box-shadow: 0 6px 24px rgb(0 0 0 / .25); --m3e-icon-button-icon-color: var(--md-sys-color-inverse-on-surface);
  }
  .toast.error { background: var(--md-sys-color-error-container); color: var(--md-sys-color-on-error-container); }
</style>
