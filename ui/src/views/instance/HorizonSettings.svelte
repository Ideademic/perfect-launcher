<script lang="ts">
  // A Horizon instance's game build (picker + newer-build update) and its native mods.
  import { api, buildLabel, type HorizonBuildList, type HorizonStatus, type Instance } from "../../lib/api";
  import { app, refreshInstances, toast } from "../../lib/state.svelte";
  import Field from "../../components/Field.svelte";
  import { formatGb, t } from "../../lib/i18n/index.svelte";

  let { instance }: { instance: Instance } = $props();
  let status = $state<HorizonStatus | null>(null);
  let list = $state<HorizonBuildList | null>(null);
  let saving = $state(false);
  const busy = $derived(app.running.includes(instance.id) || !!app.progress[instance.id]);

  async function load() {
    try { [status, list] = await Promise.all([api.horizonStatus(instance.id), api.horizonBuilds()]); }
    catch (e) { toast(String(e), true); }
  }
  load();

  async function setBuild(build: string) {
    if (!build || build === instance.loader.version) return;
    saving = true;
    try { await api.horizonSetBuild(instance.id, build); await refreshInstances(); await load(); }
    catch (e) { toast(String(e), true); }
    saving = false;
  }
  // The instance's own build stays listed even when Horizon no longer offers it.
  const options = $derived.by(() => {
    const builds = list?.builds ?? [];
    const own = instance.loader.version;
    return own && !builds.some((b) => b.id === own) ? [{ id: own, downloaded: status?.downloaded ?? false, online: false }, ...builds] : builds;
  });
</script>

<div class="version">
  <Field label={t("horizon.build")} hint={t("horizon.buildHint", { minecraft: instance.minecraft })}>
    <select value={instance.loader.version ?? ""} disabled={busy || saving || !list} onchange={(e) => setBuild((e.target as HTMLSelectElement).value)}>
      {#each options as b (b.id)}
        <option value={b.id}>{buildLabel(b.id)}{b.downloaded ? t("horizon.downloadedNote") : ""}{!b.online ? t("horizon.notOffered") : ""}</option>
      {/each}
    </select>
  </Field>
  {#if status?.newer}
    <div class="row">
      <span>{t("horizon.newerBuild", { build: buildLabel(status.newer.id) })}</span>
      <m3e-button variant="tonal" size="small" disabled={busy || saving} onclick={() => setBuild(status!.newer!.id)}>
        <m3e-icon variant="rounded" slot="icon" name="update"></m3e-icon>{t("common.update")}</m3e-button>
    </div>
  {/if}
  {#if list && !list.platform_supported}<p class="hint">{t("horizon.notForThisComputer")}</p>{/if}

  {#if status?.native.mods.length}
    {@const n = status.native}
    <div class="native">
      <div class="vlabel">{t("horizon.nativeMods")}</div>
      <ul>{#each n.mods as m (m.path)}<li>{m.title}</li>{/each}</ul>
      <p class="hint">
        {n.refusal ?? (n.built ? t("horizon.nativeBuilt") : t("horizon.nativeNotBuilt"))}
        {#if n.disk}{" "}{t("horizon.nativeDisk", { size: formatGb(n.disk / 1024 / 1024, 1) })}{/if}
      </p>
      {#if !n.built && !n.refusal}
        <m3e-button variant="tonal" size="small" disabled={busy} onclick={() => (app.nativeBuild = instance.id)}>
          <m3e-icon variant="rounded" slot="icon" name="build"></m3e-icon>{t("horizon.buildNow")}</m3e-button>
      {/if}
    </div>
  {/if}
</div>

<style>
  .version { display: flex; flex-direction: column; gap: 12px; padding: 14px 16px; border-radius: 20px; background: var(--md-sys-color-surface-container); }
  .row { display: flex; align-items: center; justify-content: space-between; gap: 12px; font-size: 14px; }
  .vlabel { font-size: 13px; font-weight: 500; color: var(--md-sys-color-on-surface-variant); }
  .native { display: flex; flex-direction: column; gap: 6px; align-items: flex-start; }
  ul { margin: 0; padding-left: 20px; font-size: 14px; }
  .hint { margin: 0; font-size: 13px; color: var(--md-sys-color-on-surface-variant); }
</style>
