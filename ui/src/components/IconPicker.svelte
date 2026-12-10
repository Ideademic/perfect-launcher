<script lang="ts">
  import { enterPressesPrimary } from "../lib/dialogKeys";
  import { onMount, untrack } from "svelte";
  import { api, type Instance } from "../lib/api";
  import { refreshInstances, toast } from "../lib/state.svelte";
  import { parseIcon, loaderIcon, symbolIcon, SHAPES, SWATCHES, SUGGESTED, allSymbols, inkFor } from "../lib/icons";
  import InstanceIcon, { rememberPicture } from "./InstanceIcon.svelte";
  import Choice from "./Choice.svelte";
  import { t } from "../lib/i18n/index.svelte";
  import type en from "../lib/i18n/en-US";
  type ShapeId = keyof typeof en.iconPicker.shapes;
  /** A shape's name in the active language (icons.ts keeps the English one). */
  const shapeLabel = (id: string, fallback: string) => (id in SHAPES ? t(`iconPicker.shapes.${id as ShapeId}`) : fallback);

  let { instance, onclose }: { instance: Instance; onclose: () => void } = $props();

  // The dialog edits a copy of the icon as it was when opened.
  const start = untrack(() => parseIcon(instance.icon));
  const startLoader = untrack(() => instance.loader.kind);
  // The symbol tab starts from the current symbol, else the last one used; the picture tab from the last picture.
  const lastSymbol = untrack(() => (start.type === "symbol" ? start : parseIcon(instance.symbol_icon)));
  const lastPicture = untrack(() => (start.type === "image" ? instance.icon : parseIcon(instance.picture_icon).type === "image" ? instance.picture_icon : null));
  let mode = $state<"symbol" | "picture" | "default">(start.type === "image" ? "picture" : start.type === "symbol" ? "symbol" : "default");
  // With no symbol of its own yet, start from the loader's symbol.
  const base = untrack(() => parseIcon(loaderIcon(startLoader)));
  const from = lastSymbol.type === "symbol" ? lastSymbol : base.type === "symbol" ? base : null;
  let shape = $state(from?.shape ?? "cookie9");
  let color = $state(from?.color ?? "#3d7a4f");
  let symbol = $state(from?.symbol ?? "grass");
  let picture = $state<string | null>(null); // a newly chosen picture, as a PNG data URL
  let query = $state("");
  let names = $state<string[]>([]);
  let busy = $state(false);
  let fileInput = $state<HTMLInputElement>();

  onMount(() => { allSymbols().then((n) => (names = n)); });

  let matches = $derived.by(() => {
    const q = query.trim().toLowerCase().replace(/\s+/g, "_");
    if (!q) return SUGGESTED.filter((s) => !names.length || names.includes(s));
    const starts = names.filter((n) => n.startsWith(q)), inside = names.filter((n) => !n.startsWith(q) && n.includes(q));
    return [...starts, ...inside].slice(0, 240);
  });

  let previewIcon = $derived(
    mode === "symbol" ? symbolIcon(shape, color, symbol)
    : mode === "picture" ? (picture ? "image:new" : lastPicture)
    : null,
  );

  async function choose(e: Event) {
    const file = (e.target as HTMLInputElement).files?.[0];
    (e.target as HTMLInputElement).value = "";
    if (!file) return;
    try {
      const bmp = await createImageBitmap(file);
      const side = Math.min(bmp.width, bmp.height), out = 256;
      const c = document.createElement("canvas");
      c.width = c.height = out;
      const g = c.getContext("2d")!;
      // Keep small pixel art (like a pack.png) crisp instead of blurring it up.
      g.imageSmoothingEnabled = side >= out;
      g.imageSmoothingQuality = "high";
      g.drawImage(bmp, (bmp.width - side) / 2, (bmp.height - side) / 2, side, side, 0, 0, out, out);
      picture = c.toDataURL("image/png");
    } catch { toast(t("iconPicker.notPicture"), true); }
  }

  async function save() {
    busy = true;
    try {
      if (mode === "picture") {
        if (picture) {
          const inst = await api.setInstanceImage(instance.id, picture.slice(picture.indexOf(",") + 1));
          if (inst.icon) rememberPicture(inst.id, inst.icon, picture);
        } else if (lastPicture && start.type !== "image") {
          // Back to the picture used before.
          await api.updateInstance({ ...($state.snapshot(instance) as Instance), icon: lastPicture });
        } else if (!lastPicture) { toast(t("iconPicker.choosePictureFirst"), true); busy = false; return; }
      } else {
        const icon = mode === "symbol" ? symbolIcon(shape, color, symbol) : null;
        await api.updateInstance({ ...($state.snapshot(instance) as Instance), icon });
      }
      await refreshInstances();
      onclose();
    } catch (e) { toast(String(e), true); }
    busy = false;
  }
</script>

<svelte:window onkeydown={(e) => { if (e.key === "Escape") { onclose(); } else enterPressesPrimary(e, "ip-title"); }} />
<div class="scrim" onclick={onclose} role="presentation"></div>
<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="ip-title">
  <div class="top">
    <InstanceIcon {instance} size={88} icon={previewIcon} picture={mode === "picture" && picture ? picture : undefined} />
    <div>
      <h2 id="ip-title">{t("iconPicker.title")}</h2>
      <p>{instance.name}</p>
    </div>
  </div>

  <Choice bind:value={mode} label={t("iconPicker.type")} options={[{ value: "symbol", label: t("iconPicker.symbol") }, { value: "picture", label: t("iconPicker.picture") }, { value: "default", label: t("iconPicker.loader") }]} />

  {#if mode === "symbol"}
    <div class="body">
      <div class="label">{t("iconPicker.shape")}</div>
      <div class="shapes">
        {#each Object.entries(SHAPES) as [id, s]}
          <button class="shape" class:on={shape === id} onclick={() => (shape = id)} aria-label={shapeLabel(id, s.label)} title={shapeLabel(id, s.label)}>
            <svg viewBox="0 0 100 100"><path d={s.path} /></svg>
          </button>
        {/each}
      </div>

      <div class="label">{t("iconPicker.color")}</div>
      <div class="swatches">
        {#each SWATCHES as c}
          <button class="swatch" class:on={color === c} style:background={c} style:--ink={inkFor(c)} onclick={() => (color = c)} aria-label={t("iconPicker.colorValue", { color: c })}>
            {#if color === c}<m3e-icon variant="rounded" name="check"></m3e-icon>{/if}
          </button>
        {/each}
        <label class="swatch custom" class:on={!SWATCHES.includes(color)} style:background={SWATCHES.includes(color) ? undefined : color} title={t("settings.customColor")}>
          <m3e-icon variant="rounded" name="colorize" style:color={SWATCHES.includes(color) ? undefined : inkFor(color)}></m3e-icon>
          <input type="color" bind:value={color} aria-label={t("settings.customColor")} />
        </label>
      </div>

      <div class="label">{t("iconPicker.symbol")}</div>
      <div class="search">
        <m3e-icon variant="rounded" name="search"></m3e-icon>
        <input data-no-submit placeholder={names.length ? t("iconPicker.searchCount", { count: names.length }) : t("iconPicker.search")} bind:value={query} />
      </div>
      <div class="symbols">
        {#each matches as n (n)}
          <button class="sym" class:on={symbol === n} onclick={() => (symbol = n)} title={n.replaceAll("_", " ")} aria-label={n.replaceAll("_", " ")}>
            <m3e-icon variant="rounded" name={n}></m3e-icon>
          </button>
        {:else}
          <div class="none">{t("iconPicker.noMatch", { query })}</div>
        {/each}
      </div>
    </div>
  {:else if mode === "picture"}
    <div class="body picture">
      <p>{t("iconPicker.pictureHint")}</p>
      <div>
        <m3e-button variant="tonal" onclick={() => fileInput?.click()}>
          <m3e-icon variant="rounded" slot="icon" name="add_photo_alternate"></m3e-icon>{picture || lastPicture ? t("iconPicker.chooseAnother") : t("iconPicker.choose")}
        </m3e-button>
      </div>
      <input type="file" accept="image/png,image/jpeg,image/gif,image/webp,image/bmp" hidden bind:this={fileInput} onchange={choose} />
    </div>
  {:else}
    <div class="body picture"><p>{t("iconPicker.loaderHint")}</p></div>
  {/if}

  <div class="actions">
    <m3e-button variant="text" onclick={onclose}>{t("common.cancel")}</m3e-button>
    <m3e-button variant="filled" disabled={busy || (mode === "picture" && !picture && start.type !== "image")} onclick={save}>{t("common.save")}</m3e-button>
  </div>
</div>

<style>
  .scrim { position: fixed; inset: 0; background: rgb(0 0 0 / .32); animation: fade 200ms; z-index: 10; }
  .dialog {
    position: fixed; z-index: 11; left: 50%; top: 50%; transform: translate(-50%, -50%);
    width: min(600px, calc(100vw - 48px)); max-height: calc(100vh - 48px); padding: 24px; border-radius: 28px;
    background: var(--md-sys-color-surface-container-high); color: var(--md-sys-color-on-surface);
    display: flex; flex-direction: column; gap: 18px;
    animation: rise 400ms cubic-bezier(.2, 1.3, .4, 1);
  }
  .top { display: flex; align-items: center; gap: 18px; }
  h2 { margin: 0; font-size: 24px; font-weight: 500; }
  .top p { margin: 4px 0 0; color: var(--md-sys-color-on-surface-variant); }
  .body { display: flex; flex-direction: column; gap: 10px; min-height: 0; overflow: auto; margin: 0 -8px; padding: 0 8px; }
  .body.picture p { margin: 0; color: var(--md-sys-color-on-surface-variant); line-height: 1.45; }
  .label { font-size: 13px; font-weight: 500; color: var(--md-sys-color-on-surface-variant); padding-left: 4px; margin-top: 4px; }
  button { font: inherit; border: 0; cursor: pointer; padding: 0; color: inherit; }
  .shapes { display: grid; grid-template-columns: repeat(auto-fill, minmax(44px, 1fr)); gap: 6px; }
  .shape { height: 48px; border-radius: 14px; background: transparent; display: grid; place-items: center; transition: background 200ms, border-radius 300ms cubic-bezier(.2, 1.4, .4, 1); }
  .shape svg { width: 32px; height: 32px; fill: var(--md-sys-color-outline); transition: fill 200ms, transform 500ms cubic-bezier(.2, 1.4, .4, 1); }
  .shape:hover { background: var(--md-sys-color-surface-container-highest); }
  .shape:hover svg { transform: rotate(20deg); }
  .shape.on { background: var(--md-sys-color-secondary-container); border-radius: 24px; }
  .shape.on svg { fill: var(--md-sys-color-on-secondary-container); }
  .swatches { display: flex; flex-wrap: wrap; gap: 8px; }
  .swatch {
    width: 36px; height: 36px; border-radius: 50%; display: grid; place-items: center; position: relative; cursor: pointer;
    box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--md-sys-color-outline) 35%, transparent);
    transition: border-radius 300ms cubic-bezier(.2, 1.4, .4, 1), transform 200ms;
    --m3e-icon-size: 20px; color: var(--ink);
  }
  .swatch:hover { transform: scale(1.08); }
  .swatch.on { border-radius: 12px; }
  .swatch.custom { background: conic-gradient(from 90deg, #f44, #fd4, #4d6, #4cf, #66f, #e4e, #f44); color: #fff; }
  .swatch.custom input { position: absolute; inset: 0; opacity: 0; cursor: pointer; width: 100%; height: 100%; }
  .search {
    display: flex; align-items: center; gap: 8px; height: 48px; padding: 0 16px; border-radius: 24px; flex: none;
    background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface-variant);
  }
  .search input { border: 0; outline: 0; background: transparent; color: var(--md-sys-color-on-surface); font: inherit; width: 100%; }
  .symbols { display: grid; grid-template-columns: repeat(auto-fill, minmax(44px, 1fr)); gap: 4px; height: 196px; align-content: start; overflow: auto; }
  .sym { height: 44px; border-radius: 12px; background: transparent; display: grid; place-items: center; color: var(--md-sys-color-on-surface-variant); transition: background 150ms, border-radius 300ms cubic-bezier(.2, 1.4, .4, 1); }
  .sym:hover { background: var(--md-sys-color-surface-container-highest); }
  .sym.on { background: var(--md-sys-color-primary); color: var(--md-sys-color-on-primary); border-radius: 22px; }
  .none { grid-column: 1 / -1; padding: 12px 4px; color: var(--md-sys-color-on-surface-variant); }
  .actions { display: flex; justify-content: flex-end; gap: 8px; }
  @keyframes fade { from { opacity: 0; } }
  @keyframes rise { from { opacity: 0; transform: translate(-50%, -46%) scale(.96); } }
</style>
