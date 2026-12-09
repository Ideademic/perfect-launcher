<script lang="ts">
  // Player face drawn straight from the Mojang skin texture: face + hat layer.
  let { skin, size = 40 }: { skin: string | null; size?: number } = $props();
  // Mojang hands out http:// texture URLs; the app only loads https images.
  let src = $derived(skin?.replace(/^http:\/\//, "https://") ?? null);
</script>

{#if src}
  <span class="head" style:width="{size}px" style:height="{size}px">
    <span class="layer" style:background-image="url({src})" style:background-position="14.2857% 14.2857%"></span>
    <span class="layer hat" style:background-image="url({src})" style:background-position="71.4286% 14.2857%"></span>
  </span>
{:else}
  <span class="head fallback" style:width="{size}px" style:height="{size}px"><m3e-icon variant="rounded" name="person"></m3e-icon></span>
{/if}

<style>
  .head { position: relative; display: inline-block; flex: none; }
  .layer { position: absolute; inset: 0; background-size: 800% 800%; image-rendering: pixelated; }
  .hat { transform: scale(1.12); }
  .fallback { display: grid; place-items: center; background: var(--md-sys-color-secondary-container); color: var(--md-sys-color-on-secondary-container); }
</style>
