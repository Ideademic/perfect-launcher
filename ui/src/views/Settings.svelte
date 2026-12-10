<script lang="ts">
  import { onMount } from "svelte";
  import { api, openPath, type SystemJava } from "../lib/api";
  import { app, saveSettings } from "../lib/state.svelte";
  import Choice from "../components/Choice.svelte";
  import Field from "../components/Field.svelte";
  import JavaPicker, { systemJavas } from "../components/JavaPicker.svelte";
  import MemorySlider from "../components/MemorySlider.svelte";
  import WindowSize from "../components/WindowSize.svelte";
  import { archLabel, showInFiles, thisComputer } from "../lib/platform";
  import { updater, checkForUpdates, updateAndRestart, loadVersion } from "../lib/updates.svelte";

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
  let advanced = $state(false);
</script>

<div class="page">
  <header data-tauri-drag-region><m3e-heading variant="headline" size="large" emphasized>Settings</m3e-heading></header>

  <div class="body">
    <section>
      <h3>Look</h3>
      <Field label="Accent color">
        <div class="swatches">
          {#each swatches as c}
            <button class="swatch" class:on={s.accent.toLowerCase() === c} style:background={c} aria-label="Accent {c}" onclick={() => saveSettings({ accent: c })}>
              {#if s.accent.toLowerCase() === c}<m3e-icon variant="rounded" name="check"></m3e-icon>{/if}
            </button>
          {/each}
          <label class="swatch custom" style:background={swatches.includes(s.accent.toLowerCase()) ? undefined : s.accent} title="Custom color">
            <m3e-icon variant="rounded" name="palette"></m3e-icon>
            <input type="color" value={s.accent} oninput={(e) => saveSettings({ accent: (e.target as HTMLInputElement).value })} />
          </label>
        </div>
      </Field>
      <Field label="Theme">
        <Choice bind:value={scheme} label="Theme" options={[{ value: "auto", label: "System" }, { value: "light", label: "Light" }, { value: "dark", label: "Dark" }]} />
      </Field>
    </section>

    <section>
      <h3>Game</h3>
      <MemorySlider label="Default memory" value={s.memory_mb} onchange={(v) => saveSettings({ memory_mb: v })}
                    hint="4 GB is plenty for vanilla and light modpacks. Big modpacks like 6–8 GB. Instances can use their own." />
      <WindowSize value={s.resolution} onchange={(v) => saveSettings({ resolution: v })} defaultLabel="Minecraft's default" />
      <label class="row"><span>Hide Perfect Launcher while playing</span>
        <input type="checkbox" class="switch" checked={s.close_on_launch} onchange={(e) => saveSettings({ close_on_launch: (e.target as HTMLInputElement).checked })} /></label>
      <label class="row"><span>Show snapshots when creating instances</span>
        <input type="checkbox" class="switch" checked={s.show_snapshots} onchange={(e) => saveSettings({ show_snapshots: (e.target as HTMLInputElement).checked })} /></label>
    </section>

    <section>
      <h3>Java</h3>
      <p class="note">Perfect Launcher uses the Java already on {thisComputer} when it fits the Minecraft version, and asks before downloading one.</p>
      <JavaPicker value={s.java_path} onchange={(v) => saveSettings({ java_path: v })} label="Java for every instance"
                  hint="Automatic is best: each Minecraft version needs a different Java. Instances can pick their own in their Settings." />
      {#if javas === null}
        <m3e-loading-indicator></m3e-loading-indicator>
      {:else if javas.length === 0}
        <p class="note">No Java installed. Perfect Launcher will offer to download the right one when you play.</p>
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
      <label class="row"><span>Download Java automatically when needed</span>
        <input type="checkbox" class="switch" checked={s.auto_download_java} onchange={(e) => saveSettings({ auto_download_java: (e.target as HTMLInputElement).checked })} /></label>
    </section>

    <section>
      <h3>Storage</h3>
      <div class="row"><span class="path">{dataDir}</span><m3e-button variant="outlined" size="small" onclick={() => openPath(dataDir)}>{showInFiles}</m3e-button></div>
    </section>

    <section>
      <h3>Updates</h3>
      <div class="row">
        <span>Perfect Launcher {updater.current}
          {#if updater.available}<span class="note"> · {updater.available.version} is available</span>{/if}</span>
        {#if updater.mode === "flatpak"}
          <span class="note">Updated by Flatpak (your software center, or <code>flatpak update</code>)</span>
        {:else if updater.mode === "package"}
          <span class="note">Updated by your package manager</span>
        {:else if updater.available}
          <m3e-button variant="filled" size="small" disabled={updater.phase !== "idle"} onclick={updateAndRestart}>
            {updater.phase === "downloading" ? "Downloading…" : updater.phase === "waiting" ? "Installs after the game closes" : updater.phase === "installing" ? "Installing…" : "Update and restart"}
          </m3e-button>
        {:else}
          <m3e-button variant="outlined" size="small" disabled={updater.checking} onclick={() => checkForUpdates()}>{updater.checking ? "Checking…" : "Check for updates"}</m3e-button>
        {/if}
      </div>
      {#if updater.mode === "auto"}<label class="row"><span>Check for updates automatically</span>
        <input type="checkbox" class="switch" checked={s.auto_check_updates} onchange={(e) => saveSettings({ auto_check_updates: (e.target as HTMLInputElement).checked })} /></label>{/if}
      {#if updater.available?.notes}
        <div class="notes"><b>What's new in {updater.available.version}</b>
          <div>{#each updater.available.notes.split("\n") as line}{#if /^#+\s/.test(line)}<strong>{line.replace(/^#+\s*/, "")}</strong>{:else}{line.replace(/^\s*[-*]\s+/, "• ")}{/if}{"\n"}{/each}</div></div>
      {/if}
    </section>

    <section>
      <button class="adv" onclick={() => (advanced = !advanced)}><m3e-icon variant="rounded" name={advanced ? "expand_less" : "expand_more"}></m3e-icon>Advanced</button>
      {#if advanced}
        <Field label="Extra Java arguments" hint="Added to every instance's game (before the instance's own). Most people never need these.">
          <input value={s.jvm_args.join(" ")} placeholder="-XX:+UseZGC" onchange={(e) => saveSettings({ jvm_args: (e.target as HTMLInputElement).value.split(/\s+/).filter(Boolean) })} />
        </Field>
        <Field label="Parallel downloads">
          <input type="number" min="1" max="64" value={s.concurrency} onchange={(e) => saveSettings({ concurrency: Math.max(1, Math.min(64, +(e.target as HTMLInputElement).value || 24)) })} />
        </Field>
        <Field label="Microsoft app client ID" hint="Leave empty to use Perfect Launcher's own.">
          <input value={s.client_id ?? ""} placeholder="Built-in" onchange={(e) => saveSettings({ client_id: (e.target as HTMLInputElement).value.trim() || null })} />
        </Field>
        <Field label="CurseForge API key">
          <input type="password" value={s.curseforge_key ?? ""} onchange={(e) => saveSettings({ curseforge_key: (e.target as HTMLInputElement).value.trim() || null })} />
        </Field>
      {/if}
    </section>
  </div>
</div>

<style>
  .page { height: 100%; overflow: auto; }
  header { padding: 28px 28px 12px; }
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
  .adv { display: flex; align-items: center; gap: 6px; font: inherit; font-weight: 600; font-size: 16px; background: none; border: 0; padding: 0; cursor: pointer; color: var(--md-sys-color-primary); }
</style>
