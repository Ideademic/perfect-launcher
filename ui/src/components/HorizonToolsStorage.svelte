<script lang="ts">
  // What Perfect Launcher downloaded and made to build Horizon's native mods (Horizon's build tools, their Rust,
  // mod tools and caches, native builds), with a Remove button. Shown in Settings → Advanced and in a Horizon
  // instance's Settings tab. The person's own Rust is never counted as ours nor removed.
  import { api, type HorizonStorage, type RustFound } from "../lib/api";
  import { app, toast } from "../lib/state.svelte";
  import Prompt from "./Prompt.svelte";
  import { formatBytes, t } from "../lib/i18n/index.svelte";

  let { compact = false }: { compact?: boolean } = $props();
  let s = $state<HorizonStorage | null>(null);
  let asking = $state(false);
  let removing = $state(false);
  // A Horizon game or build in progress keeps them (the engine refuses too).
  const busy = $derived(
    removing || app.instances.some((i) => i.loader.kind === "horizon" && (app.running.includes(i.id) || !!app.progress[i.id])),
  );
  const origin = (f: RustFound) =>
    f.origin === "rustup" ? t("horizon.rustOriginRustup") : f.origin === "homebrew" ? t("horizon.rustOriginHomebrew") : f.origin === "system" ? t("horizon.rustOriginSystem") : f.path;

  async function load() {
    try { s = await api.horizonStorage(); } catch (e) { toast(String(e), true); }
  }
  load();
  // A native build changes what's there: read again once its dialog closes.
  let wasOpen = false;
  $effect(() => { const o = !!app.nativeBuild; if (wasOpen && !o) load(); wasOpen = o; });

  async function remove() {
    asking = false;
    removing = true;
    try { s = await api.horizonStorageRemove(); toast(t("horizon.toolsRemoved")); }
    catch (e) { toast(String(e), true); }
    removing = false;
  }
</script>

<div class="tools" class:compact>
  {#if !compact}<p class="note">{t("horizon.toolsIntro")}</p>{/if}
  {#if !s}
    <m3e-loading-indicator></m3e-loading-indicator>
  {:else if s.total === 0 && !s.rust_from}
    <p class="note">{t("horizon.toolsNone")}</p>
  {:else}
    <ul>
      {#if s.tool}<li><span>{t("horizon.toolsTool")}</span><span>{formatBytes(s.tool)}</span></li>{/if}
      {#if s.rust_from}
        <li><span>{t("horizon.toolsRustShared", { version: s.rust_from.version, origin: origin(s.rust_from) })}</span><span>{formatBytes(0)}</span></li>
      {:else if s.rust_version}
        <li><span>{t("horizon.toolsRust", { version: s.rust_version })}</span><span>{formatBytes(s.rust)}</span></li>
      {/if}
      {#if s.caches}<li><span>{t("horizon.toolsCaches")}</span><span>{formatBytes(s.caches)}</span></li>{/if}
      {#if s.builds}<li><span>{t("horizon.toolsBuilds")}</span><span>{formatBytes(s.builds)}</span></li>{/if}
    </ul>
    <div class="row">
      <span class="note">{t("horizon.toolsTotal", { size: formatBytes(s.total) })}</span>
      <m3e-button variant="outlined" size="small" disabled={busy} onclick={() => (asking = true)}>
        <m3e-icon variant="rounded" slot="icon" name="delete"></m3e-icon>{t("horizon.toolsRemove")}</m3e-button>
    </div>
  {/if}
</div>

{#if asking && s}
  <Prompt icon="delete" title={t("horizon.toolsRemoveQ")} onclose={() => (asking = false)} onsubmit={remove}>
    <p>{t("horizon.toolsRemoveBody", { size: formatBytes(s.total) })}</p>
    {#snippet actions()}
      <m3e-button variant="text" onclick={() => (asking = false)}>{t("common.cancel")}</m3e-button>
      <m3e-button variant="filled" onclick={remove}>{t("horizon.toolsRemove")}</m3e-button>
    {/snippet}
  </Prompt>
{/if}

<style>
  .tools { display: flex; flex-direction: column; gap: 10px; }
  .note { margin: 0; font-size: 14px; color: var(--md-sys-color-on-surface-variant); }
  .compact .note { font-size: 13px; }
  ul { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 4px; font-size: 14px; }
  .compact ul { font-size: 13px; }
  li { display: flex; justify-content: space-between; gap: 12px; }
  li span:last-child { color: var(--md-sys-color-on-surface-variant); white-space: nowrap; }
  .row { display: flex; align-items: center; justify-content: space-between; gap: 12px; }
</style>
