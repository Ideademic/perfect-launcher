<script lang="ts">
  // A plain dialog in the same style as ExportDialog: scrim, rounded surface, title, body, actions.
  import type { Snippet } from "svelte";
  import { focusFirst, isSubmitEnter } from "../lib/dialogKeys";
  // `onsubmit`: what Enter does (usually the main action).
  let { title, onclose, children, actions, width = 480, busy = false, onsubmit }: {
    title: string; onclose: () => void; children: Snippet; actions?: Snippet; width?: number; busy?: boolean; onsubmit?: () => void;
  } = $props();
  const id = `modal-${Math.random().toString(36).slice(2)}`;
</script>

<svelte:window onkeydown={(e) => {
  if (e.key === "Escape" && !busy) { e.stopPropagation(); onclose(); }
  else if (onsubmit && !busy && isSubmitEnter(e)) { e.preventDefault(); onsubmit(); }
}} />
<div class="scrim" onclick={() => !busy && onclose()} role="presentation"></div>
<div class="dialog" role="dialog" aria-modal="true" aria-labelledby={id} use:focusFirst style:width="min({width}px, calc(100vw - 48px))">
  <h2 {id}>{title}</h2>
  <div class="body">{@render children()}</div>
  {#if actions}<div class="actions">{@render actions()}</div>{/if}
</div>

<style>
  .scrim { position: fixed; inset: 0; background: rgb(0 0 0 / .32); animation: fade 200ms; z-index: 10; }
  .dialog {
    position: fixed; z-index: 11; left: 50%; top: 50%; transform: translate(-50%, -50%);
    max-height: calc(100vh - 64px); padding: 24px; border-radius: 28px;
    background: var(--md-sys-color-surface-container-high); color: var(--md-sys-color-on-surface);
    display: flex; flex-direction: column; gap: 16px;
    animation: rise 400ms cubic-bezier(.2, 1.3, .4, 1);
  }
  h2 { margin: 0; font-size: 24px; font-weight: 500; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .body { min-height: 0; overflow: auto; display: flex; flex-direction: column; gap: 12px; font-size: 14px; line-height: 1.5; margin: 0 -8px; padding: 0 8px; }
  .actions { display: flex; justify-content: flex-end; gap: 8px; flex-wrap: wrap; }
  @keyframes fade { from { opacity: 0; } }
  @keyframes rise { from { opacity: 0; transform: translate(-50%, -46%) scale(.96); } }
</style>
