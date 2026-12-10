<script lang="ts">
  // The 18 source colors (Rust's PALETTE); clicking the chosen one clears it.
  import { ON_PALETTE, PALETTE } from "../lib/sources.svelte";
  import { t } from "../lib/i18n/index.svelte";
  let { value = $bindable() }: { value: string | null } = $props();
</script>

<div class="palette" role="radiogroup" aria-label={t("sourceTool.source.color")}>
  {#each Object.entries(PALETTE) as [n, hex] (n)}
    <button type="button" class="sw" class:on={value === n} style:background={hex} title={n} aria-label={n} role="radio" aria-checked={value === n}
            onclick={() => (value = value === n ? null : n)}>{#if value === n}<m3e-icon variant="rounded" name="check" style:color={ON_PALETTE}></m3e-icon>{/if}</button>
  {/each}
</div>

<style>
  .palette { display: flex; flex-wrap: wrap; gap: 8px; }
  .sw { width: 32px; height: 32px; border-radius: 10px; border: 0; cursor: pointer; display: grid; place-items: center; --m3e-icon-size: 18px; transition: border-radius 300ms cubic-bezier(.2,1.4,.4,1); }
  .sw.on { border-radius: 50%; box-shadow: 0 0 0 2px var(--md-sys-color-on-surface); }
</style>
