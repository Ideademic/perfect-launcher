<script lang="ts" generics="T extends string">
  // Connected button group (M3 Expressive): the selected option morphs to a pill.
  let { options, value = $bindable(), label }: { options: { value: T; label: string }[]; value: T; label?: string } = $props();
</script>

<div class="group" role="radiogroup" aria-label={label}>
  {#each options as o}
    <button role="radio" aria-checked={value === o.value} class:on={value === o.value} onclick={() => (value = o.value)}>
      {#if value === o.value}<m3e-icon variant="rounded" name="check"></m3e-icon>{/if}{o.label}
    </button>
  {/each}
</div>

<style>
  .group { display: flex; gap: 2px; flex-wrap: wrap; }
  button {
    font: inherit; font-size: 14px; font-weight: 500; height: 40px; padding: 0 16px; cursor: pointer;
    border: 0; border-radius: 8px; display: inline-flex; align-items: center; gap: 6px;
    background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface-variant);
    transition: border-radius 350ms cubic-bezier(.2, 1.4, .4, 1), background 200ms;
    --m3e-icon-size: 18px;
  }
  button:first-child { border-radius: 20px 8px 8px 20px; }
  button:last-child { border-radius: 8px 20px 20px 8px; }
  button.on { border-radius: 20px; background: var(--md-sys-color-secondary); color: var(--md-sys-color-on-secondary); }
  button:hover:not(.on) { background: var(--md-sys-color-surface-container-high); }
</style>
