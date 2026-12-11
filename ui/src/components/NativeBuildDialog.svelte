<script lang="ts">
  // Horizon native mods are compiled into the game before it runs. This asks first (like Java
  // downloads), shows what's needed on this computer, builds with progress, then starts the game.
  import { api, NEEDS_NATIVE_CONSENT, type HorizonStatus } from "../lib/api";
  import { app, launch, toast } from "../lib/state.svelte";
  import Modal from "./Modal.svelte";
  import { formatGb, t } from "../lib/i18n/index.svelte";

  let { id }: { id: string } = $props();
  const inst = $derived(app.instances.find((i) => i.id === id));
  let status = $state<HorizonStatus | null>(null);
  let consent = $state(false);
  let building = $state(false);
  let error = $state("");
  const progress = $derived(app.progress[id]);
  const close = () => { if (!building) app.nativeBuild = null; };

  async function load() {
    try { status = await api.horizonStatus(id); consent = status.native.consented; }
    catch (e) { error = String(e); }
  }
  load();

  async function build() {
    // Kept: closing the dialog clears the prop before the game starts.
    const instance = id;
    error = "";
    building = true;
    try {
      await api.nativeConsent(consent);
      await api.nativeBuild(instance);
      app.progress[instance] = undefined;
      building = false;
      app.nativeBuild = null;
      launch(instance);
      return;
    } catch (e) {
      error = String(e) === NEEDS_NATIVE_CONSENT ? t("horizon.consentNeeded") : String(e);
    }
    app.progress[id] = undefined;
    building = false;
    load();
  }
  async function installTools() {
    try { await api.installBuildTools(); toast(t("horizon.toolsInstalling")); }
    catch (e) { toast(String(e), true); }
  }
</script>

<Modal title={t("horizon.nativeTitle")} onclose={close} busy={building} width={520} onsubmit={() => status && !status.native.refusal && status.native.prerequisites.ok && consent && build()}>
  {#if !status}
    {#if error}<p class="error">{error}</p>{:else}<div class="center"><m3e-loading-indicator></m3e-loading-indicator></div>{/if}
  {:else}
    {@const n = status.native}
    <p>{t("horizon.nativeIntro", { name: inst?.name ?? "" })}</p>
    <ul>{#each n.mods as m (m.path)}<li>{m.title}</li>{/each}</ul>
    {#if n.refusal}
      <p class="error">{n.refusal}</p>
    {:else}
      <p class="muted">{t("horizon.nativeWhat")}{n.disk ? " " + t("horizon.nativeDisk", { size: formatGb(n.disk / 1024 / 1024, 1) }) : ""}</p>
      {#if !n.prerequisites.ok}
        <div class="missing">
          <m3e-icon variant="rounded" name="construction"></m3e-icon>
          <div>
            <p>{n.prerequisites.advice}</p>
            {#if n.prerequisites.missing.length}<p class="muted">{t("horizon.missingTools", { tools: n.prerequisites.missing.join(", ") })}</p>{/if}
            {#if n.prerequisites.action === "xcode-select"}
              <m3e-button variant="tonal" size="small" onclick={installTools}><m3e-icon variant="rounded" slot="icon" name="download"></m3e-icon>{t("horizon.installTools")}</m3e-button>
            {/if}
          </div>
        </div>
      {:else}
        <label class="row"><input type="checkbox" bind:checked={consent} disabled={building} /> {t("horizon.consent")}</label>
      {/if}
      {#if building}
        <div class="progress">
          <m3e-loading-indicator></m3e-loading-indicator>
          <span>{progress?.total ? t("horizon.buildingPct", { pct: String(Math.round((progress.done / progress.total) * 100)) }) : t("horizon.building")}</span>
        </div>
      {/if}
      {#if error}<p class="error">{error}</p>{/if}
    {/if}
  {/if}
  {#snippet actions()}
    <m3e-button variant="text" disabled={building} onclick={close}>{t("common.cancel")}</m3e-button>
    {#if status && !status.native.refusal && status.native.prerequisites.ok}
      <m3e-button variant="filled" disabled={building || !consent} onclick={build}><m3e-icon variant="rounded" slot="icon" name="build"></m3e-icon>{t("horizon.buildAndPlay")}</m3e-button>
    {:else if status?.native.prerequisites.action === "xcode-select" && !status.native.refusal}
      <m3e-button variant="filled" onclick={load}>{t("horizon.checkAgain")}</m3e-button>
    {/if}
  {/snippet}
</Modal>

<style>
  p { margin: 0; }
  ul { margin: 0; padding-left: 20px; }
  .muted { font-size: 13px; color: var(--md-sys-color-on-surface-variant); }
  .error { color: var(--md-sys-color-error); }
  .center { display: grid; place-items: center; padding: 16px; }
  .row { display: flex; align-items: center; gap: 8px; }
  .missing { display: flex; gap: 12px; padding: 12px 16px; border-radius: 16px; background: var(--md-sys-color-surface-container-highest); }
  .missing > div { display: flex; flex-direction: column; gap: 8px; align-items: flex-start; }
  .progress { display: flex; align-items: center; gap: 12px; --m3e-loading-indicator-size: 32px; }
</style>
