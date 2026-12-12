<script lang="ts">
  // 3D player preview (skinview3d): drag to rotate, scroll to zoom.
  import { onDestroy, onMount } from "svelte";
  import { IdleAnimation, SkinViewer, WalkingAnimation } from "skinview3d";
  import type { SkinVariant } from "../lib/api";
  import { t } from "../lib/i18n/index.svelte";

  let { skin, variant, cape = null, animation = "idle", width = 300, height = 400, back = false, reduced = false }:
    { skin: string | null; variant: SkinVariant; cape?: string | null; animation?: "idle" | "walk" | "none"; width?: number; height?: number; back?: boolean;
      /** Reduced motion: turning to the back snaps instead of easing. */ reduced?: boolean } = $props();

  let canvas: HTMLCanvasElement;
  let viewer = $state<SkinViewer | null>(null);
  let failed = $state(false);

  onMount(() => {
    try {
      const v = new SkinViewer({ canvas, width, height, pixelRatio: "match-device" });
      v.fov = 40; v.zoom = 0.85;
      v.controls.enablePan = false;
      v.controls.minDistance = 20; v.controls.maxDistance = 120;
      viewer = v;
    } catch { failed = true; }
  });
  onDestroy(() => viewer?.dispose());

  $effect(() => {
    const v = viewer;
    if (!v) return;
    if (skin) v.loadSkin(skin, { model: variant === "slim" ? "slim" : "default" }).catch(() => {});
    else v.loadSkin(null);
  });
  $effect(() => {
    const v = viewer;
    if (!v) return;
    if (cape) v.loadCape(cape).catch(() => {});
    else v.loadCape(null);
  });
  $effect(() => {
    const v = viewer;
    if (!v) return;
    v.animation = animation === "walk" ? new WalkingAnimation() : animation === "idle" ? new IdleAnimation() : null;
    if (v.animation && animation === "walk") v.animation.speed = 0.8;
  });
  $effect(() => { viewer?.setSize(width, height); });

  // Turn the model (eased) to show its back, e.g. while previewing a cape.
  const FRONT = 0.45;
  let raf = 0;
  $effect(() => {
    const v = viewer;
    if (!v) return;
    const target = back ? FRONT + Math.PI : FRONT;
    cancelAnimationFrame(raf);
    if (reduced) { v.playerWrapper.rotation.y = target; return; }
    const step = () => {
      const r = v.playerWrapper.rotation;
      const d = target - r.y;
      if (Math.abs(d) < 0.01) { r.y = target; return; }
      r.y += d * 0.18;
      raf = requestAnimationFrame(step);
    };
    step();
    return () => cancelAnimationFrame(raf);
  });

  // Arrow keys turn the model when the preview has focus (dragging is mouse-only).
  function keydown(e: KeyboardEvent) {
    const v = viewer;
    if (!v || (e.key !== "ArrowLeft" && e.key !== "ArrowRight")) return;
    e.preventDefault();
    cancelAnimationFrame(raf);
    v.playerWrapper.rotation.y += e.key === "ArrowLeft" ? -Math.PI / 8 : Math.PI / 8;
  }

  export function resetView() { viewer?.resetCameraPose(); if (viewer) { viewer.zoom = 0.85; viewer.playerWrapper.rotation.y = back ? FRONT + Math.PI : FRONT; } }
</script>

<div class="viewer" style:width="{width}px" style:height="{height}px">
  <canvas bind:this={canvas} tabindex="0" aria-label={t("skins.viewerLabel")} onkeydown={keydown}></canvas>
  {#if failed}<div class="fail">{t("skins.viewerFailed")}</div>{/if}
</div>

<style>
  .viewer { position: relative; cursor: grab; }
  .viewer:active { cursor: grabbing; }
  canvas { display: block; border-radius: 24px; }
  canvas:focus-visible { outline: 2px solid var(--md-sys-color-secondary); outline-offset: 2px; }
  .fail { position: absolute; inset: 0; display: grid; place-items: center; text-align: center; padding: 24px; font-size: 13px; color: var(--md-sys-color-on-surface-variant); }
</style>
