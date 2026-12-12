<script lang="ts">
  // Horizon native mods are compiled into a game of their own before it runs, by Horizon's own build tools
  // (run headless by Perfect Launcher). This asks first (the mods run with the person's rights), shows what
  // the computer needs, how long it takes and what it downloads, builds with Horizon's progress (and Stop),
  // then starts the game. When the exact Rust Horizon needs isn't on this computer, the build stops with NEEDS_RUST
  // and this asks before Horizon's build tools download it.
  import { api, listen, NEEDS_NATIVE_CONSENT, parseNeedsJava, parseNeedsRust, type HorizonStatus, type NativeProgress, type RustFound, type RustNeed } from "../lib/api";
  import { app, launch, toast } from "../lib/state.svelte";
  import Modal from "./Modal.svelte";
  import { formatBytes, formatDuration, t } from "../lib/i18n/index.svelte";
  import { notify, startTask } from "../lib/inbox.svelte";

  let { id, rebuild = false }: { id: string; rebuild?: boolean } = $props();
  const inst = $derived(app.instances.find((i) => i.id === id));
  let status = $state<HorizonStatus | null>(null);
  let consent = $state(false);
  let building = $state(false);
  let stopping = $state(false);
  let error = $state("");
  /** Asking before Rust is downloaded. */
  let rust = $state<RustNeed | null>(null);
  let step = $state<NativeProgress | null>(null);
  let started = $state(0);
  let now = $state(Date.now());
  const close = () => { if (!building) app.nativeBuild = null; };
  const dur = (secs: number) => (secs < 90 ? t("horizon.seconds", { n: String(Math.max(1, Math.round(secs))) }) : formatDuration(secs));
  const pct = $derived(step?.fraction != null ? Math.round(step.fraction * 100) : null);
  const origin = (f: RustFound) =>
    f.origin === "rustup" ? t("horizon.rustOriginRustup") : f.origin === "homebrew" ? t("horizon.rustOriginHomebrew") : f.origin === "system" ? t("horizon.rustOriginSystem") : f.path;
  const rustSize = (n: RustNeed) => n.mingw ? t("horizon.rustSizeMingw", { download: formatBytes(n.download_bytes) })
    : n.disk_bytes ? t("horizon.rustSizeDisk", { download: formatBytes(n.download_bytes), disk: formatBytes(n.disk_bytes) })
    : t("horizon.rustSizeDownload", { download: formatBytes(n.download_bytes) });

  async function load() {
    try {
      status = await api.horizonStatus(id);
      consent = status.native.consented;
      if (status.native.building && !building) { building = true; started = Date.now(); }
    } catch (e) { error = String(e); }
  }
  load();

  $effect(() => {
    const off = listen<NativeProgress>("native-progress", (p) => { if (p.instance === id) step = p; });
    const tick = setInterval(() => (now = Date.now()), 1000);
    return () => { off.then((f) => f()); clearInterval(tick); };
  });

  async function build() {
    // Kept: closing the dialog clears the prop before the game starts.
    const instance = id;
    error = "";
    step = null;
    building = true;
    stopping = false;
    started = Date.now();
    const task = startTask();
    const name = inst?.name ?? instance;
    try {
      await api.nativeConsent(instance, consent);
      await api.nativeBuild(instance, rebuild);
      notify(task, "native-built", "downloads", { name, instance });
      app.progress[instance] = undefined;
      building = false;
      app.nativeBuild = null;
      if (!rebuild) launch(instance);
      else toast(t("horizon.rebuilt"));
      return;
    } catch (e) {
      const need = parseNeedsRust(e);
      if (need) { rust = need; app.progress[instance] = undefined; building = false; stopping = false; return; }
      const java = parseNeedsJava(instance, e);
      if (java) { building = false; app.progress[instance] = undefined; app.nativeBuild = null; app.needsJava = java; return; }
      error = String(e) === NEEDS_NATIVE_CONSENT ? t("horizon.consentNeeded") : String(e);
      if (!stopping) notify(task, "native-failed", "problems", { name, error, instance }, { failed: true });
    }
    app.progress[id] = undefined;
    building = false;
    stopping = false;
    load();
  }
  /** The person agreed to the download: remember it, then build (Horizon's build tools download Rust first). */
  async function downloadRust() {
    if (!rust) return;
    try { await api.rustConsent(rust.version, true); } catch (e) { error = String(e); return; }
    rust = null;
    build();
  }
  async function stop() {
    stopping = true;
    try { await api.nativeStop(id); } catch (e) { stopping = false; toast(String(e), true); }
  }
  async function installTools() {
    try { await api.installBuildTools(); toast(t("horizon.toolsInstalling")); }
    catch (e) { toast(String(e), true); }
  }
</script>

<Modal title={rebuild ? t("horizon.rebuildTitle") : t("horizon.nativeTitle")} onclose={close} busy={building} width={540}
  onsubmit={() => (rust ? downloadRust() : status && status.native.prerequisites.ok && consent && !building && build())}>
  {#if !status}
    {#if error}<p class="error">{error}</p>{:else}<div class="center"><m3e-loading-indicator></m3e-loading-indicator></div>{/if}
  {:else}
    {@const n = status.native}
    <p>{t("horizon.nativeIntro", { name: inst?.name ?? "" })}</p>
    <ul>{#each n.mods as m (m.path)}<li>{m.title}</li>{/each}</ul>
    <p class="muted">{t("horizon.nativeWhat")}</p>
    <p class="muted">
      {n.rust ? t("horizon.nativeLater", { time: dur(n.estimate_secs) }) : t("horizon.nativeFirst", { time: dur(n.estimate_secs) })}
      {#if n.disk}{" "}{t("horizon.nativeDisk", { size: formatBytes(n.disk) })}{/if}
    </p>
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
      <!-- svelte-ignore a11y_label_has_associated_control -->
      <label class="row"><m3e-checkbox checked={consent} disabled={building} onchange={(e: Event) => (consent = (e.currentTarget as HTMLInputElement).checked)}></m3e-checkbox> {t("horizon.consent")}</label>
    {/if}
    {#if building}
      <div class="progress">
        <m3e-linear-progress-indicator mode={pct === null ? "indeterminate" : "determinate"} value={pct ?? 0}></m3e-linear-progress-indicator>
        <div class="line">
          <span>{stopping ? t("horizon.stopping") : step?.label ?? t("horizon.building")}</span>
          <span class="muted">{pct !== null ? `${pct}% · ` : ""}{dur((now - started) / 1000)}</span>
        </div>
      </div>
    {/if}
    {#if rust}
      {@const need = rust}
      <div class="missing">
        <m3e-icon variant="rounded" name="download"></m3e-icon>
        <div>
          <p>{t("horizon.rustNeeds", { version: need.version, size: rustSize(need) })}
            {#if need.found.length}{" "}{t("horizon.rustWrong", { version: need.version, found: need.found.map((f) => t("horizon.rustFound", { version: f.version, origin: origin(f) })).join(", ") })}{/if}</p>
          <p class="muted">{t("horizon.rustWhere")}</p>
        </div>
      </div>
    {/if}
    {#if error}<p class="error">{error}</p>{/if}
  {/if}
  {#snippet actions()}
    {#if building}
      <m3e-button variant="text" disabled={stopping} onclick={stop}><m3e-icon variant="rounded" slot="icon" name="stop"></m3e-icon>{t("horizon.stop")}</m3e-button>
    {:else}
      <m3e-button variant="text" onclick={close}>{t("common.cancel")}</m3e-button>
    {/if}
    {#if rust && !building}
      <m3e-button variant="filled" onclick={downloadRust}>
        <m3e-icon variant="rounded" slot="icon" name="download"></m3e-icon>{t("horizon.rustDownload", { version: rust.version })}</m3e-button>
    {:else if status?.native.prerequisites.ok}
      <m3e-button variant="filled" disabled={building || !consent} onclick={build}>
        <m3e-icon variant="rounded" slot="icon" name="build"></m3e-icon>{rebuild ? t("horizon.rebuild") : t("horizon.buildAndPlay")}</m3e-button>
    {:else if status?.native.prerequisites.action === "xcode-select"}
      <m3e-button variant="filled" onclick={load}>{t("horizon.checkAgain")}</m3e-button>
    {/if}
  {/snippet}
</Modal>

<style>
  p { margin: 0; }
  ul { margin: 0; padding-left: 20px; }
  .muted { font-size: 13px; color: var(--md-sys-color-on-surface-variant); }
  .error { color: var(--md-sys-color-error); white-space: pre-wrap; }
  .center { display: grid; place-items: center; padding: 16px; }
  .row { display: flex; align-items: center; gap: 8px; }
  .missing { display: flex; gap: 12px; padding: 12px 16px; border-radius: 16px; background: var(--md-sys-color-surface-container-highest); }
  .missing > div { display: flex; flex-direction: column; gap: 8px; align-items: flex-start; }
  .progress { display: flex; flex-direction: column; gap: 8px; }
  .line { display: flex; justify-content: space-between; gap: 12px; font-size: 13px; }
</style>
