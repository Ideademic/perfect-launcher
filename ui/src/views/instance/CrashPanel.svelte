<script lang="ts">
  // What the crash helper found for an instance's last crash, with one-click fixes.
  import { api, openPath, type CrashInfo, type Instance, type Suspect } from "../../lib/api";
  import { app, launch, toast } from "../../lib/state.svelte";

  let { instance, crash, onchange }: { instance: Instance; crash: CrashInfo; onchange?: () => void } = $props();

  let icons = $state<Record<string, string>>({});
  $effect(() => { const id = instance.id; api.contentIcons(id).then((m) => { if (id === instance.id) icons = m; }).catch(() => {}); });

  /** What happened to each suspect here: its new path when disabled, or removed. */
  let done = $state<Record<string, { disabled?: string; removed?: boolean }>>({});
  let confirmRemove = $state<string | null>(null);
  let busy = $state(false);
  $effect(() => {
    crash; done = {}; confirmRemove = null;
    // A suspect may already be disabled or gone since the crash (e.g. reopened from "Last crash").
    const id = instance.id;
    api.listContent(id).then((c) => {
      if (id !== instance.id) return;
      const paths = new Set([...c.items.map((i) => i.path), ...c.local.map((f) => f.path)]);
      for (const s of crash.suspects) {
        if (!s.path || paths.has(s.path)) continue;
        done[s.path] = paths.has(`${s.path}.disabled`) ? { disabled: `${s.path}.disabled` } : { removed: true };
      }
    }).catch(() => {});
  });

  const heading: Record<CrashInfo["kind"], string> = {
    game: "Minecraft crashed", native: "Minecraft crashed (Java stopped in native code)", launch: "Minecraft couldn't start", unknown: "Minecraft crashed",
  };
  const confLabel = { high: "Likely", medium: "Possible", low: "Less likely" } as const;
  const actionable = (s: Suspect) => !!s.path && !done[s.path];
  // Disable the likely ones when there are any; otherwise every suspect.
  let targets = $derived.by(() => {
    const open = crash.suspects.filter(actionable);
    const likely = open.filter((s) => s.confidence !== "low");
    return likely.length ? likely : open;
  });

  async function disable(s: Suspect) {
    try {
      const np = await api.setContentEnabled(instance.id, s.path, false);
      done[s.path] = { disabled: np };
      onchange?.();
    } catch (e) { toast(String(e), true); }
  }
  async function enable(s: Suspect) {
    const np = done[s.path]?.disabled;
    if (!np) return;
    try { await api.setContentEnabled(instance.id, np, true); delete done[s.path]; onchange?.(); } catch (e) { toast(String(e), true); }
  }
  async function remove(s: Suspect) {
    confirmRemove = null;
    try { await api.removeContentFile(instance.id, s.path); done[s.path] = { removed: true }; toast(`Removed ${s.title}`); onchange?.(); }
    catch (e) { toast(String(e), true); }
  }
  async function disableAllAndPlay() {
    busy = true;
    try {
      for (const s of targets) await disable(s);
      app.crashOpen[instance.id] = false;
      await launch(instance.id);
    } finally { busy = false; }
  }

  async function openReport() {
    if (!crash.file) return;
    try { await openPath((await api.crashFile(instance.id, crash.file)).path); } catch (e) { toast(String(e), true); }
  }
  async function copyReport() {
    const lines = [`${heading[crash.kind]}: ${instance.name}`, crash.summary, ""];
    if (crash.suspects.length) {
      lines.push("Likely causes:");
      for (const s of crash.suspects) lines.push(`- ${s.title}${s.path ? ` (${s.path})` : ""}: ${s.reason} [${s.confidence}]`);
      lines.push("");
    }
    if (crash.details.length) { lines.push("Details:", ...crash.details.map((d) => `- ${d}`), ""); }
    if (crash.file) {
      try { lines.push(`----- ${crash.file} -----`, (await api.crashFile(instance.id, crash.file)).text); }
      catch { lines.push(`(${crash.file} couldn't be read)`); }
    }
    try { await navigator.clipboard.writeText(lines.join("\n")); toast("Crash report copied"); } catch (e) { toast(String(e), true); }
  }
</script>

<section class="crash" aria-label="Crash details">
  <div class="top">
    <span class="badge"><m3e-icon variant="rounded" name="bug_report" filled></m3e-icon></span>
    <div class="head">
      <h3>{heading[crash.kind]}</h3>
      {#if crash.summary}<div class="summary" title={crash.summary}>{crash.summary}</div>{/if}
    </div>
    <m3e-icon-button aria-label="Dismiss" title="Dismiss (it stays under Log → Last crash)" onclick={() => (app.crashOpen[instance.id] = false)}>
      <m3e-icon variant="rounded" name="close"></m3e-icon>
    </m3e-icon-button>
  </div>

  <div class="scroll">
    {#if crash.suspects.length}
      <div class="label">{crash.suspects.length === 1 ? "Likely cause" : "Likely causes"}</div>
      {#each crash.suspects as s (s.path + s.title)}
        {@const d = s.path ? done[s.path] : undefined}
        <div class="suspect" class:off={!!d}>
          {#if s.path && icons[s.path]}<img class="sicon" src={icons[s.path]} alt="" loading="lazy" />
          {:else}<span class="sicon sym"><m3e-icon variant="rounded" name="extension"></m3e-icon></span>{/if}
          <div class="stext">
            <div class="stitle">{s.title} <span class="conf {s.confidence}">{confLabel[s.confidence]}</span></div>
            <div class="reason">{s.reason}{#if d?.disabled}{" · Disabled"}{:else if d?.removed}{" · Removed"}{/if}</div>
          </div>
          {#if !s.path}
            <span class="na" title="This mod isn't an enabled file in this instance, so there's nothing to disable here">Not installed</span>
          {:else if d?.disabled}
            <m3e-button variant="text" size="small" onclick={() => enable(s)}>Undo</m3e-button>
          {:else if !d}
            {#if confirmRemove === s.path}
              <m3e-button variant="text" size="small" onclick={() => (confirmRemove = null)}>Keep</m3e-button>
              <m3e-button variant="filled" size="small" class="danger" onclick={() => remove(s)}>Delete file</m3e-button>
            {:else}
              <m3e-button variant="tonal" size="small" onclick={() => disable(s)}><m3e-icon variant="rounded" slot="icon" name="toggle_off"></m3e-icon>Disable</m3e-button>
              <m3e-button variant="text" size="small" onclick={() => (confirmRemove = s.path)}><m3e-icon variant="rounded" slot="icon" name="delete"></m3e-icon>Remove</m3e-button>
            {/if}
          {/if}
        </div>
      {/each}
    {:else}
      <div class="none">No mod could be singled out from what the game left behind.</div>
    {/if}
    {#if crash.details.length}
      <ul class="details">
        {#each crash.details as line}<li><m3e-icon variant="rounded" name="info"></m3e-icon><span>{line}</span></li>{/each}
      </ul>
    {/if}
  </div>

  <div class="actions">
    {#if targets.length}
      <m3e-button variant="filled" size="small" class="fix" disabled={busy || !!app.progress[instance.id] || app.running.includes(instance.id)} onclick={disableAllAndPlay}>
        <m3e-icon variant="rounded" slot="icon" name="play_arrow" filled></m3e-icon>
        {targets.length === crash.suspects.filter(actionable).length ? (targets.length === 1 ? `Disable ${targets[0].title} and play again` : "Disable all suspects and play again") : `Disable ${targets.length} likely suspects and play again`}
      </m3e-button>
    {/if}
    {#if crash.file}
      <m3e-button variant="outlined" size="small" onclick={openReport}><m3e-icon variant="rounded" slot="icon" name="description"></m3e-icon>Open crash report</m3e-button>
    {/if}
    <m3e-button variant="text" size="small" onclick={copyReport}><m3e-icon variant="rounded" slot="icon" name="content_copy"></m3e-icon>Copy report</m3e-button>
  </div>
</section>

<style>
  .crash {
    display: flex; flex-direction: column; gap: 10px; padding: 16px; border-radius: 24px; flex: none; max-height: 48%; min-height: 0;
    background: var(--md-sys-color-error-container); color: var(--md-sys-color-on-error-container);
    --m3e-icon-button-icon-color: var(--md-sys-color-on-error-container);
    animation: drop 400ms cubic-bezier(.2, 1.3, .4, 1);
  }
  @keyframes drop { from { opacity: 0; transform: translateY(-12px) scale(.98); } }
  .top { display: flex; gap: 12px; align-items: flex-start; }
  .badge {
    width: 40px; height: 40px; border-radius: 14px; display: grid; place-items: center; flex: none;
    background: var(--md-sys-color-error); color: var(--md-sys-color-on-error);
  }
  .head { flex: 1; min-width: 0; }
  h3 { margin: 2px 0 4px; font-size: 18px; font-weight: 600; }
  .summary {
    font: 12px/1.45 ui-monospace, "SF Mono", Menlo, monospace; user-select: text; word-break: break-word;
    display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; overflow: hidden;
  }
  .scroll { overflow: auto; min-height: 0; display: flex; flex-direction: column; gap: 4px; }
  .label { font-size: 12px; font-weight: 600; text-transform: uppercase; letter-spacing: .06em; opacity: .8; margin: 2px 4px; }
  .suspect {
    display: flex; align-items: center; gap: 12px; padding: 8px 8px 8px 10px; border-radius: 16px; flex-wrap: wrap;
    background: color-mix(in srgb, var(--md-sys-color-surface) 70%, transparent); color: var(--md-sys-color-on-surface);
  }
  .suspect.off .sicon { filter: grayscale(1); opacity: .45; }
  .suspect.off .stitle { color: var(--md-sys-color-on-surface-variant); }
  .sicon { width: 36px; height: 36px; border-radius: 10px; flex: none; object-fit: cover; image-rendering: pixelated; }
  .sicon.sym { display: grid; place-items: center; background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface-variant); }
  .stext { flex: 1; min-width: 180px; }
  .stitle { font-size: 15px; font-weight: 500; display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
  .reason { font-size: 12px; color: var(--md-sys-color-on-surface-variant); }
  .conf { font-size: 11px; font-weight: 600; padding: 2px 8px; border-radius: 6px; }
  .conf.high { background: var(--md-sys-color-error); color: var(--md-sys-color-on-error); }
  .conf.medium { background: var(--md-sys-color-tertiary-container); color: var(--md-sys-color-on-tertiary-container); }
  .conf.low { background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface-variant); }
  .na { font-size: 12px; color: var(--md-sys-color-on-surface-variant); padding: 0 8px; }
  .none { font-size: 14px; margin: 0 4px; }
  .details { list-style: none; margin: 4px 0 0; padding: 0; display: flex; flex-direction: column; gap: 6px; font-size: 13px; }
  .details li { display: flex; gap: 8px; align-items: flex-start; --m3e-icon-size: 18px; word-break: break-word; user-select: text; }
  .details m3e-icon { flex: none; margin-top: 1px; }
  .actions {
    display: flex; gap: 8px; flex-wrap: wrap; align-items: center;
    /* Outlined and text buttons on the error container: on-error-container in every state. */
    --m3e-outlined-button-label-text-color: var(--md-sys-color-on-error-container);
    --m3e-outlined-button-icon-color: var(--md-sys-color-on-error-container);
    --m3e-outlined-button-outline-color: var(--md-sys-color-on-error-container);
    --m3e-outlined-button-hover-outline-color: var(--md-sys-color-on-error-container);
    --m3e-outlined-button-focus-outline-color: var(--md-sys-color-on-error-container);
    --m3e-outlined-button-pressed-outline-color: var(--md-sys-color-on-error-container);
    --m3e-outlined-button-hover-state-layer-color: var(--md-sys-color-on-error-container);
    --m3e-outlined-button-focus-state-layer-color: var(--md-sys-color-on-error-container);
    --m3e-outlined-button-pressed-state-layer-color: var(--md-sys-color-on-error-container);
    --m3e-text-button-hover-state-layer-color: var(--md-sys-color-on-error-container);
    --m3e-text-button-focus-state-layer-color: var(--md-sys-color-on-error-container);
    --m3e-text-button-pressed-state-layer-color: var(--md-sys-color-on-error-container);
    --m3e-outlined-button-hover-label-text-color: var(--md-sys-color-on-error-container);
    --m3e-outlined-button-hover-icon-color: var(--md-sys-color-on-error-container);
    --m3e-outlined-button-focus-label-text-color: var(--md-sys-color-on-error-container);
    --m3e-outlined-button-focus-icon-color: var(--md-sys-color-on-error-container);
    --m3e-outlined-button-pressed-label-text-color: var(--md-sys-color-on-error-container);
    --m3e-outlined-button-pressed-icon-color: var(--md-sys-color-on-error-container);
    --m3e-text-button-label-text-color: var(--md-sys-color-on-error-container);
    --m3e-text-button-icon-color: var(--md-sys-color-on-error-container);
    --m3e-text-button-hover-label-text-color: var(--md-sys-color-on-error-container);
    --m3e-text-button-hover-icon-color: var(--md-sys-color-on-error-container);
    --m3e-text-button-focus-label-text-color: var(--md-sys-color-on-error-container);
    --m3e-text-button-focus-icon-color: var(--md-sys-color-on-error-container);
    --m3e-text-button-pressed-label-text-color: var(--md-sys-color-on-error-container);
    --m3e-text-button-pressed-icon-color: var(--md-sys-color-on-error-container);
  }
  /* The main fix: error-toned, so it reads on the panel (on-error on error). */
  .actions .fix {
    /* The label text inherits the host's color here, so set it too. */
    color: var(--md-sys-color-on-error);
    --m3e-filled-button-container-color: var(--md-sys-color-error);
    --m3e-filled-button-label-text-color: var(--md-sys-color-on-error);
    --m3e-filled-button-icon-color: var(--md-sys-color-on-error);
    --m3e-filled-button-hover-label-text-color: var(--md-sys-color-on-error);
    --m3e-filled-button-hover-icon-color: var(--md-sys-color-on-error);
    --m3e-filled-button-focus-label-text-color: var(--md-sys-color-on-error);
    --m3e-filled-button-focus-icon-color: var(--md-sys-color-on-error);
    --m3e-filled-button-pressed-label-text-color: var(--md-sys-color-on-error);
    --m3e-filled-button-pressed-icon-color: var(--md-sys-color-on-error);
  }
  .danger { --m3e-filled-button-container-color: var(--md-sys-color-error); --m3e-filled-button-label-text-color: var(--md-sys-color-on-error); color: var(--md-sys-color-on-error); }
</style>
