<script lang="ts">
  import { onMount } from "svelte";
  import { api, openPath } from "../lib/api";
  import { app, saveSettings } from "../lib/state.svelte";
  import Choice from "../components/Choice.svelte";
  import Field from "../components/Field.svelte";

  const swatches = ["#3d7a4f", "#2f6db5", "#6750a4", "#b3261e", "#c25e00", "#a0522d", "#00796b", "#c2185b", "#5d6b7a"];
  let dataDir = $state("");
  onMount(async () => (dataDir = await api.dataDir()));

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
      <Field label="Default memory: {(s.memory_mb / 1024).toFixed(1)} GB" hint="4 GB is plenty for vanilla and light modpacks. Big modpacks like 6–8 GB.">
        <input type="range" class="range" min="1024" max="16384" step="512" value={s.memory_mb} onchange={(e) => saveSettings({ memory_mb: +(e.target as HTMLInputElement).value })} />
      </Field>
      <label class="row"><span>Hide Perfect Launcher while playing</span>
        <input type="checkbox" class="switch" checked={s.close_on_launch} onchange={(e) => saveSettings({ close_on_launch: (e.target as HTMLInputElement).checked })} /></label>
      <label class="row"><span>Show snapshots when creating instances</span>
        <input type="checkbox" class="switch" checked={s.show_snapshots} onchange={(e) => saveSettings({ show_snapshots: (e.target as HTMLInputElement).checked })} /></label>
    </section>

    <section>
      <h3>Storage</h3>
      <div class="row"><span class="path">{dataDir}</span><m3e-button variant="outlined" size="small" onclick={() => openPath(dataDir)}>Show in Finder</m3e-button></div>
    </section>

    <section>
      <button class="adv" onclick={() => (advanced = !advanced)}><m3e-icon variant="rounded" name={advanced ? "expand_less" : "expand_more"}></m3e-icon>Advanced</button>
      {#if advanced}
        <Field label="Java path" hint="Leave empty to use the right Java automatically (recommended).">
          <input value={s.java_path ?? ""} placeholder="Automatic" onchange={(e) => saveSettings({ java_path: (e.target as HTMLInputElement).value.trim() || null })} />
        </Field>
        <Field label="Parallel downloads">
          <input type="number" min="1" max="64" value={s.concurrency} onchange={(e) => saveSettings({ concurrency: Math.max(1, Math.min(64, +(e.target as HTMLInputElement).value || 24)) })} />
        </Field>
        <Field label="Microsoft app client ID" hint="The Azure app ID approved for Minecraft sign-in.">
          <input value={s.client_id ?? ""} placeholder="00000000-0000-0000-0000-000000000000" onchange={(e) => saveSettings({ client_id: (e.target as HTMLInputElement).value.trim() || null })} />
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
  .adv { display: flex; align-items: center; gap: 6px; font: inherit; font-weight: 600; font-size: 16px; background: none; border: 0; padding: 0; cursor: pointer; color: var(--md-sys-color-primary); }
</style>
