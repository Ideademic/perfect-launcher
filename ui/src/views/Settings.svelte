<script lang="ts">
  import { onMount } from "svelte";
  import { api, INBOX_CATEGORIES, openPath, type InboxCategory, type SystemJava } from "../lib/api";
  import { app, saveSettings, toast } from "../lib/state.svelte";
  import Choice from "../components/Choice.svelte";
  import Field from "../components/Field.svelte";
  import JavaPicker, { systemJavas } from "../components/JavaPicker.svelte";
  import MemorySlider from "../components/MemorySlider.svelte";
  import WindowSize from "../components/WindowSize.svelte";
  import SourcesSettings from "../components/SourcesSettings.svelte";
  import HorizonToolsStorage from "../components/HorizonToolsStorage.svelte";
  import { archLabel, showInFiles, thisComputer } from "../lib/platform";
  import { updater, checkForUpdates, updateAndRestart, loadVersion } from "../lib/updates.svelte";
  import { t, LOCALES, LANGUAGE_NAMES, nativeName, setLanguage, systemLocale } from "../lib/i18n/index.svelte";

  const swatches = ["#3d7a4f", "#2f6db5", "#6750a4", "#b3261e", "#c25e00", "#a0522d", "#00796b", "#c2185b", "#5d6b7a"];
  let dataDir = $state("");
  let javas = $state<SystemJava[] | null>(null);
  onMount(async () => {
    loadVersion();
    dataDir = await api.dataDir();
    javas = await systemJavas();
  });

  let s = $derived(app.settings!);
  let scheme = $state(app.settings!.scheme);
  $effect(() => { if (scheme !== s.scheme) saveSettings({ scheme }); });
  let motion = $state(app.settings!.motion ?? "system");
  $effect(() => { if (motion !== s.motion) saveSettings({ motion }); });
  let contrast = $state(app.settings!.contrast ?? "system");
  $effect(() => { if (contrast !== s.contrast) saveSettings({ contrast }); });
  // Sharing's settings (friends, keys, relays) load when their tab opens.
  const loadSharing = () => import("../components/SharingSettings.svelte");
  const tabs = () => [
    { value: "general" as const, label: t("settings.tabGeneral") }, { value: "appearance" as const, label: t("settings.tabAppearance") },
    { value: "game" as const, label: t("settings.tabGame") }, { value: "sources" as const, label: t("settings.tabSources") },
    { value: "sharing" as const, label: t("settings.tabSharing") }, { value: "advanced" as const, label: t("settings.advanced") },
  ];
  const categoryLabel = (c: InboxCategory) => ({ friends: t("inbox.catFriends"), packs: t("inbox.catPacks"), downloads: t("inbox.catDownloads"),
    updates: t("inbox.catUpdates"), problems: t("inbox.catProblems") })[c];
  /** Show or hide an inbox category. */
  function setInboxShown(c: InboxCategory, shown: boolean) {
    const muted = (s.inbox_muted ?? []).filter((m) => m !== c);
    saveSettings({ inbox_muted: shown ? muted : [...muted, c] });
  }
  /** Switch the UI right away (the catalog loads first), then remember the choice. */
  async function chooseLanguage(v: string) {
    const language = v === "system" ? null : v;
    await setLanguage(language);
    saveSettings({ language });
  }
</script>

<div class="page">
  <header data-tauri-drag-region><m3e-heading variant="headline" size="large" emphasized>{t("settings.title")}</m3e-heading></header>

  <div class="tabs"><Choice bind:value={app.settingsTab} label={t("settings.section")} options={tabs()} /></div>

  <div class="body">
    {#if app.settingsTab === "general"}
      <section>
        <Field label={t("settings.language")} hint={t("settings.languageHint")}>
          <select value={s.language ?? "system"} onchange={(e) => chooseLanguage((e.target as HTMLSelectElement).value)}>
            <option value="system">{t("settings.languageSystem", { name: nativeName(systemLocale()) })}</option>
            {#each LOCALES as l}
              <option value={l} lang={l}>{nativeName(l)}{l === "en-US" ? "" : ` · ${LANGUAGE_NAMES[l].english}`}</option>
            {/each}
          </select>
        </Field>
      </section>
      <section>
        <h3>{t("inbox.settingsTitle")}</h3>
        <p class="note">{t("inbox.settingsHint")}</p>
        {#each INBOX_CATEGORIES as c}
          <label class="row"><span>{categoryLabel(c)}</span>
            <input type="checkbox" class="switch" checked={!(s.inbox_muted ?? []).includes(c)} onchange={(e) => setInboxShown(c, (e.target as HTMLInputElement).checked)} /></label>
        {/each}
        <p class="note small">{t("inbox.noSystem")}</p>
      </section>
      <section>
        <h3>{t("settings.storage")}</h3>
        <div class="row"><span class="path">{dataDir}</span><m3e-button variant="outlined" size="small" onclick={() => openPath(dataDir)}>{showInFiles()}</m3e-button></div>
      </section>
      <section>
        <h3>{t("settings.updates")}</h3>
        <div class="row">
          <span>Perfect Launcher {updater.current}
            {#if updater.available}<span class="note"> · {t("settings.versionAvailable", { version: updater.available.version })}</span>{/if}</span>
          {#if updater.mode === "flatpak"}
            <span class="note">{#each t("settings.updatedByFlatpak", { command: "\u0000" }).split("\u0000") as part, i}{#if i}<code>flatpak update</code>{/if}{part}{/each}</span>
          {:else if updater.mode === "package"}
            <span class="note">{t("settings.updatedByPackageManager")}</span>
          {:else if updater.available}
            <m3e-button variant="filled" size="small" disabled={updater.phase !== "idle"} onclick={updateAndRestart}>
              {updater.phase === "downloading" ? t("settings.downloading") : updater.phase === "waiting" ? t("settings.installsAfterGame") : updater.phase === "installing" ? t("settings.installing") : t("settings.updateAndRestart")}
            </m3e-button>
          {:else}
            <m3e-button variant="outlined" size="small" disabled={updater.checking} onclick={() => checkForUpdates()}>{updater.checking ? t("settings.checking") : t("settings.checkForUpdates")}</m3e-button>
          {/if}
        </div>
        {#if updater.mode === "auto"}<label class="row"><span>{t("settings.autoCheckUpdates")}</span>
          <input type="checkbox" class="switch" checked={s.auto_check_updates} onchange={(e) => saveSettings({ auto_check_updates: (e.target as HTMLInputElement).checked })} /></label>{/if}
        {#if updater.available?.notes}
          <div class="notes"><b>{t("settings.whatsNew", { version: updater.available.version })}</b>
            <div>{#each updater.available.notes.split("\n") as line}{#if /^#+\s/.test(line)}<strong>{line.replace(/^#+\s*/, "")}</strong>{:else}{line.replace(/^\s*[-*]\s+/, "• ")}{/if}{"\n"}{/each}</div></div>
        {/if}
      </section>
    {:else if app.settingsTab === "appearance"}
      <section>
        <h3>{t("settings.look")}</h3>
        <Field label={t("settings.accentColor")}>
          <div class="swatches">
            {#each swatches as c}
              <button class="swatch" class:on={s.accent.toLowerCase() === c} style:background={c} aria-label={t("settings.accentSwatch", { color: c })} onclick={() => saveSettings({ accent: c })}>
                {#if s.accent.toLowerCase() === c}<m3e-icon variant="rounded" name="check"></m3e-icon>{/if}
              </button>
            {/each}
            <label class="swatch custom" style:background={swatches.includes(s.accent.toLowerCase()) ? undefined : s.accent} title={t("settings.customColor")}>
              <m3e-icon variant="rounded" name="palette"></m3e-icon>
              <input type="color" value={s.accent} oninput={(e) => saveSettings({ accent: (e.target as HTMLInputElement).value })} />
            </label>
          </div>
        </Field>
        <Field label={t("settings.theme")}>
          <Choice bind:value={scheme} label={t("settings.theme")} options={[{ value: "auto", label: t("settings.themeSystem") }, { value: "light", label: t("settings.themeLight") }, { value: "dark", label: t("settings.themeDark") }]} />
        </Field>
        <Field label={t("settings.motion")} hint={t("settings.motionHint")}>
          <Choice bind:value={motion} label={t("settings.motion")} options={[{ value: "system", label: t("settings.motionSystem") }, { value: "reduced", label: t("settings.motionReduced") }, { value: "full", label: t("settings.motionFull") }]} />
        </Field>
        <Field label={t("settings.contrast")} hint={t("settings.contrastHint")}>
          <Choice bind:value={contrast} label={t("settings.contrast")} options={[{ value: "system", label: t("settings.contrastSystem") }, { value: "standard", label: t("settings.contrastStandard") }, { value: "high", label: t("settings.contrastHigh") }]} />
        </Field>
      </section>
    {:else if app.settingsTab === "game"}
      <section>
        <h3>{t("settings.game")}</h3>
        <MemorySlider label={t("settings.defaultMemory")} value={s.memory_mb} onchange={(v) => saveSettings({ memory_mb: v })}
                      hint={t("settings.memoryHint")} />
        <WindowSize value={s.resolution} onchange={(v) => saveSettings({ resolution: v })} defaultLabel={t("settings.minecraftDefault")} />
        <label class="row"><span>{t("settings.hideWhilePlaying")}</span>
          <input type="checkbox" class="switch" checked={s.close_on_launch} onchange={(e) => saveSettings({ close_on_launch: (e.target as HTMLInputElement).checked })} /></label>
        <label class="row"><span class="tool"><span>{t("modProblems.setting")}</span><span class="note small">{t("modProblems.settingHint")}</span></span>
          <input type="checkbox" class="switch" checked={s.check_mods_before_launch ?? true} onchange={(e) => saveSettings({ check_mods_before_launch: (e.target as HTMLInputElement).checked })} /></label>
        <label class="row"><span>{t("settings.showSnapshots")}</span>
          <input type="checkbox" class="switch" checked={s.show_snapshots} onchange={(e) => saveSettings({ show_snapshots: (e.target as HTMLInputElement).checked })} /></label>
      </section>
      <section>
        <h3>{t("settings.java")}</h3>
        <p class="note">{t("settings.javaNote", { computer: thisComputer() })}</p>
        <JavaPicker value={s.java_path} onchange={(v) => saveSettings({ java_path: v })} label={t("settings.javaForAll")}
                    hint={t("settings.javaForAllHint")} />
        {#if javas === null}
          <m3e-loading-indicator></m3e-loading-indicator>
        {:else if javas.length === 0}
          <p class="note">{t("settings.noJava")}</p>
        {:else}
          <ul class="javas">
            {#each javas as j}
              <li>
                <span class="major">{j.major}</span>
                <span class="jinfo"><b>{j.vendor ?? "Java"} {j.version}</b> <span class="arch">{archLabel(j.arch)}</span><span class="path">{j.home}</span></span>
              </li>
            {/each}
          </ul>
        {/if}
        <label class="row"><span>{t("settings.autoDownloadJava")}</span>
          <input type="checkbox" class="switch" checked={s.auto_download_java} onchange={(e) => saveSettings({ auto_download_java: (e.target as HTMLInputElement).checked })} /></label>
      </section>
    {:else if app.settingsTab === "sources"}
      <SourcesSettings />
    {:else if app.settingsTab === "sharing"}
      {#await loadSharing()}
        <m3e-loading-indicator></m3e-loading-indicator>
      {:then { default: SharingSettings }}
        <SharingSettings />
      {/await}
    {:else}
      <section>
        <h3>{t("settings.advanced")}</h3>
        <Field label={t("settings.extraJavaArgs")} hint={t("settings.extraJavaArgsHint")}>
          <input value={s.jvm_args.join(" ")} placeholder="-XX:+UseZGC" onchange={(e) => saveSettings({ jvm_args: (e.target as HTMLInputElement).value.split(/\s+/).filter(Boolean) })} />
        </Field>
        <Field label={t("settings.parallelDownloads")}>
          <input type="number" min="1" max="64" value={s.concurrency} onchange={(e) => saveSettings({ concurrency: Math.max(1, Math.min(64, +(e.target as HTMLInputElement).value || 24)) })} />
        </Field>
        <Field label={t("settings.clientId")} hint={t("settings.clientIdHint")}>
          <input value={s.client_id ?? ""} placeholder={t("settings.builtIn")} onchange={(e) => saveSettings({ client_id: (e.target as HTMLInputElement).value.trim() || null })} />
        </Field>
        <div class="row">
          <span class="tool"><span>{t("settings.sourceTool")}</span><span class="note">{t("settings.sourceToolHint")}</span></span>
          <m3e-button variant="outlined" size="small" onclick={() => api.openSourceTool().catch((e) => toast(String(e), true))}>{t("common.open")}</m3e-button>
        </div>
      </section>
      <section>
        <h3>{t("horizon.toolsTitle")}</h3>
        <HorizonToolsStorage />
      </section>
    {/if}
  </div>
</div>

<style>
  .page { height: 100%; overflow: auto; }
  header { padding: 28px 28px 12px; }
  .tabs { padding: 0 28px 16px; max-width: 680px; }
  .body { padding: 0 28px 40px; display: flex; flex-direction: column; gap: 16px; max-width: 680px; }
  section { display: flex; flex-direction: column; gap: 18px; padding: 20px; border-radius: 28px; background: var(--md-sys-color-surface-container-low); }
  h3 { margin: 0; font-size: 16px; font-weight: 600; color: var(--md-sys-color-primary); }
  .swatches { display: flex; gap: 10px; flex-wrap: wrap; }
  .swatch {
    width: 44px; height: 44px; border-radius: 14px; border: 0; cursor: pointer; display: grid; place-items: center; color: white;
    transition: border-radius 350ms cubic-bezier(.2,1.4,.4,1), transform 200ms; position: relative;
  }
  .swatch:hover { transform: scale(1.06); }
  .swatch.on { border-radius: 50%; }
  .custom { background: conic-gradient(red, yellow, lime, cyan, blue, magenta, red); }
  .custom input { position: absolute; inset: 0; opacity: 0; cursor: pointer; }
  .row { display: flex; align-items: center; justify-content: space-between; gap: 12px; font-size: 15px; }
  .path { font: 13px ui-monospace, Menlo, monospace; color: var(--md-sys-color-on-surface-variant); overflow: hidden; text-overflow: ellipsis; user-select: text; }
  .note { margin: 0; font-size: 14px; color: var(--md-sys-color-on-surface-variant); }
  .javas { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 8px; }
  .javas li { display: flex; align-items: center; gap: 12px; padding: 10px 12px; border-radius: 16px; background: var(--md-sys-color-surface-container); }
  .major { min-width: 40px; height: 40px; border-radius: 12px; display: grid; place-items: center; font-weight: 600; background: var(--md-sys-color-secondary-container); color: var(--md-sys-color-on-secondary-container); }
  .jinfo { display: flex; flex-direction: column; min-width: 0; font-size: 14px; gap: 2px; }
  .jinfo b { font-weight: 500; }
  .arch { font-size: 12px; color: var(--md-sys-color-on-surface-variant); }
  .jinfo .path { font-size: 12px; white-space: nowrap; }
  .notes { font-size: 14px; padding: 12px 14px; border-radius: 16px; background: var(--md-sys-color-surface-container); max-height: 240px; overflow: auto; }
  .notes div { white-space: pre-wrap; margin-top: 6px; color: var(--md-sys-color-on-surface-variant); user-select: text; }
  .tool { display: flex; flex-direction: column; gap: 2px; min-width: 0; }
  .note.small { font-size: 13px; }
</style>
