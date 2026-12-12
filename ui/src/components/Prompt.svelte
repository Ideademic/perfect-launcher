<script lang="ts">
  import type { Snippet } from "svelte";

  // A small modal: icon, title, any content, and a row of actions.
  import { isSubmitEnter, modalDialog } from "../lib/dialogKeys";
  // `onsubmit`: what Enter does (usually the main action).
  let { icon, title, children, actions, onclose, onsubmit }: {
    icon?: string; title: string; children: Snippet; actions: Snippet; onclose: () => void; onsubmit?: () => void;
  } = $props();
  const id = `prompt-${Math.random().toString(36).slice(2)}`;
</script>

<div class="scrim" onclick={onclose} role="presentation"></div>
<div class="dialog" role="dialog" aria-modal="true" aria-labelledby={id}
     use:modalDialog={{ onescape: onclose, onkey: (e) => { if (onsubmit && isSubmitEnter(e)) { e.preventDefault(); onsubmit(); } } }}>
  {#if icon}<m3e-icon variant="rounded" name={icon} class="hero"></m3e-icon>{/if}
  <h2 {id}>{title}</h2>
  <div class="body">{@render children()}</div>
  <div class="actions">{@render actions()}</div>
</div>

<style>
  .scrim { position: fixed; inset: 0; background: rgb(0 0 0 / .32); animation: fade 200ms; z-index: 10; }
  .dialog {
    position: fixed; z-index: 11; left: 50%; top: 50%; transform: translate(-50%, -50%);
    width: min(500px, calc(100vw - 48px)); max-height: calc(100vh - 64px); padding: 24px; border-radius: 28px;
    background: var(--md-sys-color-surface-container-high); color: var(--md-sys-color-on-surface);
    display: flex; flex-direction: column; gap: 14px;
    animation: rise 400ms cubic-bezier(.2, 1.3, .4, 1);
  }
  .hero { --m3e-icon-size: 32px; color: var(--md-sys-color-secondary); align-self: center; }
  h2 { margin: 0; font-size: 24px; font-weight: 400; text-align: center; }
  .body {
    overflow: auto; min-height: 0; font-size: 14px; line-height: 1.5; color: var(--md-sys-color-on-surface-variant);
    display: flex; flex-direction: column; gap: 10px; user-select: text;
  }
  .body :global(p) { margin: 0; }
  .body :global(ul) { margin: 0; padding-left: 20px; }
  .body :global(strong) { color: var(--md-sys-color-on-surface); font-weight: 600; }
  .actions { display: flex; justify-content: flex-end; gap: 8px; margin-top: 6px; }
  @keyframes fade { from { opacity: 0; } }
  @keyframes rise { from { opacity: 0; transform: translate(-50%, -46%) scale(.96); } }
</style>
