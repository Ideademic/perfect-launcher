<script lang="ts">
  // Player face drawn straight from the Mojang skin texture: face + hat layer.
  // Works for 64×64 skins and the old 64×32 ones (same face position, half the height).
  let { skin, size = 40 }: { skin: string | null; size?: number } = $props();
  // Mojang hands out http:// texture URLs; the app only loads https images.
  let src = $derived(skin?.replace(/^http:\/\//, "https://") ?? null);
  /** Height / width of the texture: 1 for modern skins, 0.5 for legacy ones. */
  let ratio = $state(1);
  $effect(() => {
    const url = src;
    ratio = 1;
    if (!url) return;
    const img = new Image();
    img.onload = () => { if (src === url && img.naturalWidth) ratio = img.naturalHeight / img.naturalWidth; };
    img.src = url;
  });
  // The face is the 8×8 square at (8, 8); the hat the one at (40, 8).
  let rows = $derived(ratio <= 0.5 ? 4 : 8);
  let y = $derived(`${(8 / (rows * 8 - 8)) * 100}%`);
</script>

{#if src}
  <span class="head" style:width="{size}px" style:height="{size}px">
    <span class="layer" style:background-image="url({src})" style:background-size="800% {rows * 100}%" style:background-position="14.2857% {y}"></span>
    <span class="layer hat" style:background-image="url({src})" style:background-size="800% {rows * 100}%" style:background-position="71.4286% {y}"></span>
  </span>
{:else}
  <span class="head fallback" style:width="{size}px" style:height="{size}px"><m3e-icon variant="rounded" name="person"></m3e-icon></span>
{/if}

<style>
  .head { position: relative; display: inline-block; flex: none; }
  .layer { position: absolute; inset: 0; image-rendering: pixelated; }
  .hat { transform: scale(1.12); }
  .fallback { display: grid; place-items: center; background: var(--md-sys-color-secondary-container); color: var(--md-sys-color-on-secondary-container); }
</style>
