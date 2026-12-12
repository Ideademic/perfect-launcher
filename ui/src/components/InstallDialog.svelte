<script lang="ts">
  import { modalDialog } from "../lib/dialogKeys";
  // Install a project (or one version of it) without an instance picked: every instance that can use it,
  // with the version each would get, plus "New instance with this". One instance at a time, like Modrinth.
  import { api, kindIcon, loaderLabel, type Compatibility, type FileRef, type Hit, type Kind, type LoaderKind } from "../lib/api";
  import { app } from "../lib/state.svelte";
  import { browseUi, installInto, newInstanceTarget, newInstanceWith, refsOf } from "../lib/browseActions.svelte";
  import { t } from "../lib/i18n/index.svelte";
  import InstanceIcon from "./InstanceIcon.svelte";
  import SourceBadges from "./SourceBadges.svelte";

  let { hit, kind, version = null, onclose }: { hit: Hit; kind: Kind; version?: FileRef | null; onclose: () => void } = $props();

  let data = $state<Compatibility | null>(null);
  let error = $state("");
  let busy = $state<string | null>(null);
  let target = $state<{ minecraft: string; loader: LoaderKind; file: FileRef } | null>(null);

  $effect(() => {
    browseUi.installs; // reload after installs
    api.compatibleInstances(kind, refsOf(hit), version).then(async (c) => {
      data = c;
      target = await newInstanceTarget(kind, version, c.versions).catch(() => null);
    }).catch((e) => (error = String(e)));
  });

  const fits = $derived((data?.instances ?? []).filter((f) => f.file).map((f) => ({ fit: f, inst: app.instances.find((i) => i.id === f.instance) })).filter((x) => x.inst));
  const cannot = $derived((data?.instances ?? []).filter((f) => !f.file).length);

  async function install(id: string, f: FileRef) {
    busy = id;
    await installInto(id, hit, kind, f);
    busy = null;
  }
  async function makeNew() {
    if (!target) return;
    busy = "\u0000new";
    if (await newInstanceWith(hit, kind, target)) onclose();
    busy = null;
  }
  const loaderText = (l: LoaderKind, mc: string) => (l === "vanilla" ? t("install.vanillaTarget", { minecraft: mc }) : l === "horizon" ? t("horizon.target", { minecraft: mc }) : t("install.loaderTarget", { minecraft: mc, loader: loaderLabel[l] }));
</script>

<div class="scrim" onclick={onclose} role="presentation"></div>
<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="inst-title" use:modalDialog={{ onescape: onclose }}>
  <div class="head">
    {#if hit.icon}<img src={hit.icon} alt="" />{:else}<span class="ph"><m3e-icon variant="rounded" name={kindIcon(kind)}></m3e-icon></span>{/if}
    <div class="titles">
      <h2 id="inst-title">{version ? t("install.titleVersion", { title: hit.title, version: version.version_name }) : t("install.title", { title: hit.title })}</h2>
      <p>{version ? t("install.introVersion") : t("install.intro")}</p>
    </div>
    <m3e-icon-button onclick={onclose} aria-label={t("common.close")}><m3e-icon variant="rounded" name="close"></m3e-icon></m3e-icon-button>
  </div>

  {#if data?.notices.length || hit.native}<div class="notices">
    {#if hit.native}<div>{t("horizon.installNative")}</div>{/if}
    {#each data?.notices ?? [] as n}<div>{n}</div>{/each}
  </div>{/if}

  <div class="list">
    {#if error}
      <div class="empty">{error}</div>
    {:else if !data}
      <div class="empty"><m3e-loading-indicator></m3e-loading-indicator></div>
    {:else}
      {#if fits.length === 0}
        <div class="empty">{version ? t("install.noneVersion") : t("install.none", { title: hit.title })}</div>
      {/if}
      {#each fits as { fit, inst } (fit.instance)}
        {@const f = fit.file!}
        {@const current = fit.installed && fit.installed.source === f.source && fit.installed.version_id === f.version_id}
        <div class="row">
          <InstanceIcon instance={inst!} size={44} />
          <div class="text">
            <div class="name">{inst!.name}</div>
            <div class="meta">
              {loaderText(inst!.loader.kind, inst!.minecraft)}
              {#if app.running.includes(inst!.id)}· <span class="run">{t("install.running")}</span>{/if}
            </div>
            <div class="meta">
              <SourceBadges keys={[f.source]} small />
              <span class="ver" title={f.filename}>{fit.installed && !current ? t("install.updateFrom", { from: fit.installed.version_name, to: f.version_name }) : f.version_name}</span>
            </div>
          </div>
          {#if current}
            <m3e-button variant="tonal" size="small" disabled><m3e-icon variant="rounded" slot="icon" name="check"></m3e-icon>{t("common.installed")}</m3e-button>
          {:else}
            <m3e-button variant={fit.installed ? "tonal" : "filled"} size="small" disabled={busy !== null} onclick={() => install(inst!.id, f)}>
              {#if busy === inst!.id}{t("common.installing")}{:else}<m3e-icon variant="rounded" slot="icon" name={fit.installed ? "upgrade" : "download"}></m3e-icon>{fit.installed ? t("common.update") : t("common.install")}{/if}
            </m3e-button>
          {/if}
        </div>
      {/each}
      {#if cannot > 0}<div class="cannot">{t("install.cannot", { count: cannot })}</div>{/if}
    {/if}
  </div>

  {#if target}
    <div class="new">
      <span class="newicon"><m3e-icon variant="rounded" name="add"></m3e-icon></span>
      <div class="text">
        <div class="name">{t("install.newInstance")}</div>
        <div class="meta">{loaderText(target.loader, target.minecraft)} · {target.file.version_name}</div>
      </div>
      <m3e-button variant="outlined" size="small" disabled={busy !== null} onclick={makeNew}>
        {busy === "\u0000new" ? t("install.creating") : t("install.create")}
      </m3e-button>
    </div>
  {/if}
</div>

<style>
  .scrim { position: fixed; inset: 0; background: rgb(0 0 0 / .32); animation: fade 200ms; z-index: 12; }
  .dialog {
    position: fixed; z-index: 13; left: 50%; top: 50%; transform: translate(-50%, -50%);
    width: min(600px, calc(100vw - 48px)); max-height: calc(100vh - 64px); padding: 24px 16px 16px; border-radius: 28px;
    background: var(--md-sys-color-surface-container-high); color: var(--md-sys-color-on-surface);
    display: flex; flex-direction: column; gap: 12px;
    animation: rise 400ms cubic-bezier(.2, 1.3, .4, 1);
  }
  .head { display: flex; align-items: center; gap: 14px; padding: 0 8px; }
  .head img, .ph { width: 48px; height: 48px; border-radius: 12px; flex: none; object-fit: cover; background: var(--md-sys-color-surface-container-highest); }
  .ph { display: grid; place-items: center; color: var(--md-sys-color-on-surface-variant); }
  .titles { flex: 1; min-width: 0; }
  h2 { margin: 0; font-size: 22px; font-weight: 400; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .titles p { margin: 4px 0 0; font-size: 13px; color: var(--md-sys-color-on-surface-variant); }
  .notices { margin: 0 8px; padding: 8px 14px; border-radius: 14px; font-size: 13px; background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface-variant); }
  .list { flex: 1; min-height: 100px; overflow: auto; display: flex; flex-direction: column; gap: 2px; }
  .empty { display: grid; place-items: center; padding: 28px; text-align: center; color: var(--md-sys-color-on-surface-variant); font-size: 14px; }
  .row, .new { display: flex; align-items: center; gap: 14px; padding: 10px 10px 10px 12px; border-radius: 18px; transition: background 200ms; }
  .row:hover { background: var(--md-sys-color-surface-container-highest); }
  .text { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 2px; }
  .name { font-size: 15px; font-weight: 600; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .meta { font-size: 12px; color: var(--md-sys-color-on-surface-variant); display: flex; align-items: center; gap: 6px; min-width: 0; }
  .ver { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .run { color: var(--md-sys-color-primary); font-weight: 500; }
  .cannot { padding: 8px 12px; font-size: 12px; color: var(--md-sys-color-on-surface-variant); }
  .new { background: var(--md-sys-color-surface-container-highest); }
  .newicon { width: 44px; height: 44px; border-radius: 14px; flex: none; display: grid; place-items: center; background: var(--md-sys-color-primary-container); color: var(--md-sys-color-on-primary-container); }
  @keyframes fade { from { opacity: 0; } }
  @keyframes rise { from { opacity: 0; transform: translate(-50%, -46%) scale(.96); } }
</style>
