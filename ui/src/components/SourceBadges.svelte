<script lang="ts">
  // One chip per source, in priority order, in each source's color (names, colors and order from sourceLook).
  import { ON_PALETTE, ordered, sourceLook } from "../lib/sourceLook";
  let { keys, small = false }: { keys: string[]; small?: boolean } = $props();
  const look = sourceLook();
  let sorted = $derived(ordered(look, keys));
</script>

{#each sorted as k (k)}
  <span class="src" class:small style:background={look.color(k)} style:color={ON_PALETTE} title={look.name(k)}>{look.name(k)}</span>
{/each}

<style>
  .src { font-size: 11px; font-weight: 600; padding: 2px 8px; border-radius: 8px; white-space: nowrap; max-width: 160px; overflow: hidden; text-overflow: ellipsis; flex: none; }
  .small { font-size: 10px; padding: 1px 6px; }
</style>
