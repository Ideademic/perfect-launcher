<script lang="ts">
  import { skinFront } from "../lib/skinRender";
  import type { SkinVariant } from "../lib/api";
  let { src, variant, height = 96 }: { src: string; variant: SkinVariant; height?: number } = $props();
  let img = $state<string | null>(null);
  $effect(() => { const s = src, v = variant; skinFront(s, v).then((r) => { if (s === src && v === variant) img = r; }).catch(() => (img = null)); });
</script>

<span class="front" style:height="{height}px" style:width="{height / 2}px">
  {#if img}<img src={img} alt="" />{/if}
</span>

<style>
  .front { display: inline-block; flex: none; }
  img { width: 100%; height: 100%; image-rendering: pixelated; display: block; filter: drop-shadow(0 2px 3px rgb(0 0 0 / .25)); }
</style>
