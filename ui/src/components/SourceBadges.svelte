<script lang="ts">
  // One chip per source, in priority order, in each source's color.
  import { byPriority, ON_PALETTE, sourceColor, sourceName } from "../lib/sources.svelte";
  let { keys, small = false }: { keys: string[]; small?: boolean } = $props();
  let ordered = $derived(byPriority(keys));
</script>

{#each ordered as k (k)}
  <span class="src" class:small style:background={sourceColor(k)} style:color={ON_PALETTE} title={sourceName(k)}>{sourceName(k)}</span>
{/each}

<style>
  .src { font-size: 11px; font-weight: 600; padding: 2px 8px; border-radius: 8px; white-space: nowrap; max-width: 160px; overflow: hidden; text-overflow: ellipsis; flex: none; }
  .small { font-size: 10px; padding: 1px 6px; }
</style>
