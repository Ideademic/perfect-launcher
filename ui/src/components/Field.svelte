<script lang="ts">
  import type { Snippet } from "svelte";
  let { label, hint, children }: { label: string; hint?: string; children: Snippet } = $props();
</script>

<label class="field">
  <span class="label">{label}</span>
  {@render children()}
  {#if hint}<span class="hint">{hint}</span>{/if}
</label>

<style>
  .field { display: flex; flex-direction: column; gap: 6px; }
  .label { font-size: 13px; font-weight: 500; color: var(--md-sys-color-on-surface-variant); padding-left: 4px; }
  .hint { font-size: 12px; color: var(--md-sys-color-on-surface-variant); padding-left: 4px; }
  .field :global(input), .field :global(select) {
    font: inherit; font-size: 15px; height: 52px; padding: 0 16px; border-radius: 16px;
    border: 2px solid transparent; outline: 0;
    background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface);
    transition: border-color 150ms, border-radius 300ms cubic-bezier(.2, 1.4, .4, 1);
    appearance: none;
  }
  .field :global(select) {
    background-image: linear-gradient(45deg, transparent 50%, currentColor 50%), linear-gradient(135deg, currentColor 50%, transparent 50%);
    background-position: calc(100% - 22px) 50%, calc(100% - 16px) 50%;
    background-size: 6px 6px; background-repeat: no-repeat; padding-right: 40px;
  }
  .field :global(input:focus), .field :global(select:focus) { border-color: var(--md-sys-color-primary); border-radius: 12px; }
</style>
