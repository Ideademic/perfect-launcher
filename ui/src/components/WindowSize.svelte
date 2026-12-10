<script lang="ts">
  import { t } from "../lib/i18n/index.svelte";
  // The game window's size: the default, or width × height.
  let { value, onchange, defaultLabel }: { value: [number, number] | null; onchange: (v: [number, number] | null) => void; defaultLabel: string } = $props();
  let w = $state(1280), h = $state(720);
  $effect.pre(() => { if (value) { w = value[0]; h = value[1]; } });
  const clamp = (n: number, lo: number) => Math.max(lo, Math.min(7680, Math.round(n) || lo));
  const commit = () => onchange([clamp(w, 320), clamp(h, 240)]);
</script>

<div class="ws">
  <label class="row"><span>{t("windowSize.label")}</span>
    <select value={value ? "custom" : "default"} onchange={(e) => ((e.target as HTMLSelectElement).value === "default" ? onchange(null) : commit())}>
      <option value="default">{defaultLabel}</option>
      <option value="custom">{t("windowSize.custom")}</option>
    </select>
  </label>
  {#if value}
    <div class="dims">
      <input type="number" min="320" max="7680" bind:value={w} onchange={commit} aria-label={t("windowSize.width")} />
      <span>×</span>
      <input type="number" min="240" max="7680" bind:value={h} onchange={commit} aria-label={t("windowSize.height")} />
      <span class="unit">{t("windowSize.pixels")}</span>
    </div>
  {/if}
</div>

<style>
  .ws { display: flex; flex-direction: column; gap: 10px; }
  .row { display: flex; align-items: center; justify-content: space-between; gap: 12px; font-size: 15px; }
  select, input {
    font: inherit; font-size: 14px; height: 40px; padding: 0 12px; border-radius: 12px; border: 0;
    background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface);
  }
  input { width: 96px; }
  .dims { display: flex; align-items: center; gap: 8px; justify-content: flex-end; color: var(--md-sys-color-on-surface-variant); }
  .unit { font-size: 13px; }
</style>
