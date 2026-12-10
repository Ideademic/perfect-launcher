<script lang="ts" module>
  import { api } from "../lib/api";
  // Pictures keyed by "<id>|<icon>", so a new picture gets a new key.
  const pictures = $state<Record<string, string | null>>({});
  const loading = new Set<string>();
  export function loadPicture(id: string, icon: string) {
    const key = `${id}|${icon}`;
    if (key in pictures || loading.has(key)) return;
    loading.add(key);
    api.instanceImage(id, icon).then((url) => (pictures[key] = url)).catch(() => (pictures[key] = null)).finally(() => loading.delete(key));
  }
  export function rememberPicture(id: string, icon: string, url: string) { pictures[`${id}|${icon}`] = url; }
</script>

<script lang="ts">
  import type { Instance } from "../lib/api";
  import { parseIcon, SHAPES, inkFor, loaderIcon } from "../lib/icons";

  // `icon` overrides instance.icon (used for the picker's live preview); `picture` likewise.
  let { instance, size = 56, icon, picture }: { instance: Instance; size?: number; icon?: string | null; picture?: string | null } = $props();
  let raw = $derived(icon === undefined ? instance.icon : icon);
  // No icon of its own: the loader's symbol, drawn (and tilting) like any symbol icon.
  let spec = $derived.by(() => { const s = parseIcon(raw); return s.type === "default" ? parseIcon(loaderIcon(instance.loader.kind)) : s; });
  $effect(() => { if (spec.type === "image" && picture === undefined && raw) loadPicture(instance.id, raw); });
  let src = $derived(picture ?? (raw ? pictures[`${instance.id}|${raw}`] : null));
</script>

{#if spec.type === "symbol"}
  <span class="gen" style:width="{size}px" style:height="{size}px" style:--ink={inkFor(spec.color)} style:--m3e-icon-size="{Math.round(size * 0.46)}px">
    <svg viewBox="0 0 100 100" aria-hidden="true"><path d={SHAPES[spec.shape].path} fill={spec.color} /></svg>
    <m3e-icon variant="rounded" name={spec.symbol} filled></m3e-icon>
  </span>
{:else if spec.type === "image"}
  <span class="frame" style:width="{size}px" style:height="{size}px" style:border-radius="{Math.round(size * 0.24)}px">
    {#if src}<img {src} alt="" draggable="false" />{/if}
  </span>
{/if}

<style>
  .gen { position: relative; display: grid; place-items: center; flex: none; }
  .gen svg { position: absolute; inset: 0; width: 100%; height: 100%; transition: transform 600ms cubic-bezier(.2, 1.4, .4, 1); }
  .gen m3e-icon { position: relative; color: var(--ink); }
  :global(.row:hover) .gen svg, :global(.icon-btn:hover) .gen svg { transform: rotate(24deg) scale(1.04); }
  .frame {
    display: block; flex: none; overflow: hidden; position: relative;
    background: var(--md-sys-color-surface-container-highest);
    transition: border-radius 400ms cubic-bezier(.2, 1.4, .4, 1);
  }
  .frame::after { content: ""; position: absolute; inset: 0; border-radius: inherit; box-shadow: inset 0 0 0 1px color-mix(in srgb, var(--md-sys-color-outline) 40%, transparent); }
  .frame img { width: 100%; height: 100%; object-fit: cover; display: block; }
</style>
