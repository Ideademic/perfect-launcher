<script lang="ts">
  import { enterPressesPrimary } from "../lib/dialogKeys";
  // Change an instance's Minecraft version, loader and loader version, and
  // move its content along: pick a target, check what happens to each item, apply.
  import { onDestroy, onMount, untrack } from "svelte";
  import { api, kindIcon, listen, loaderLabel, LOADER_ORDER, versionNote, openUrl, type LoaderVersionItem, type Instance, type LoaderKind, type RetargetAction, type RetargetItem,
    type RetargetPlan, type RetargetProgress, type RetargetResult, type VersionItem } from "../lib/api";
  import { app, refreshInstances, toast } from "../lib/state.svelte";
  import Choice from "./Choice.svelte";
  import Field from "./Field.svelte";

  let { instance, onclose }: { instance: Instance; onclose: () => void } = $props();

  let step = $state<"pick" | "checking" | "plan" | "applying" | "done">("pick");

  // ---------- target ----------
  let versions = $state<VersionItem[]>([]);
  let snapshots = $state(false);
  let minecraft = $state("");
  let kind = $state<LoaderKind>("vanilla");
  let loaderVersion = $state("");
  /** Loader versions per loader for the chosen Minecraft version; missing while loading. */
  let all = $state<Partial<Record<LoaderKind, LoaderVersionItem[]>>>({});
  let prereleases = $state(false);
  /** Offered versions per loader: stable ones, plus pre-releases when that's on (and always the instance's own). */
  let available = $derived(Object.fromEntries(Object.entries(all).map(([k, list]) => [k, list!.filter((v) => prereleases || !v.pre || (k === instance.loader.kind && v.version === instance.loader.version)).map((v) => v.version)])) as Partial<Record<LoaderKind, string[]>>);
  let loadingLoaders = $state(false);
  const LOADERS = LOADER_ORDER;

  onMount(async () => {
    minecraft = instance.minecraft;
    kind = instance.loader.kind;
    loaderVersion = instance.loader.version ?? "";
    try {
      versions = await api.listVersions();
      // Show snapshots from the start if the instance is on one.
      snapshots = !!app.settings?.show_snapshots || versions.some((v) => v.id === instance.minecraft && v.kind !== "release");
    } catch (e) { toast(String(e), true); }
  });

  let shown = $derived(versions.filter((v) => v.kind === "release" || snapshots || v.id === minecraft));

  $effect(() => {
    const mc = minecraft;
    if (!mc) return;
    loadingLoaders = true;
    all = {};
    Promise.all(LOADERS.filter((k) => k !== "vanilla").map((k) => api.loaderVersions(k, mc).then((v) => [k, v] as const).catch(() => [k, [] as LoaderVersionItem[]] as const)))
      .then((list) => {
        if (mc !== minecraft) return;
        all = Object.fromEntries([["vanilla", []], ...list]);
        // Keep the loader when it exists for this version; otherwise fall back to vanilla.
        if (kind !== "vanilla" && !(available[kind]?.length)) kind = "vanilla";
        pickLoaderVersion();
      })
      .finally(() => { if (mc === minecraft) loadingLoaders = false; });
  });
  // A different loader, or pre-releases toggled: pick its version again.
  $effect(() => { kind; available; untrack(pickLoaderVersion); });
  /** The instance's own loader version when it's still offered, else the newest. */
  function pickLoaderVersion() {
    const list = available[kind];
    if (!list) return; // still loading
    loaderVersion = kind === "vanilla" ? "" : list.includes(loaderVersion) && kind === instance.loader.kind && minecraft === instance.minecraft
      ? loaderVersion : (list[0] ?? "");
  }
  let loaderOptions = $derived(LOADERS.filter((k) => k === "vanilla" || loadingLoaders || available[k]?.length).map((k) => ({ value: k, label: loaderLabel[k] })));
  let missing = $derived(loadingLoaders ? [] : LOADERS.filter((k) => k !== "vanilla" && !available[k]?.length).map((k) => loaderLabel[k]));
  let unchanged = $derived(minecraft === instance.minecraft && kind === instance.loader.kind && (kind === "vanilla" || loaderVersion === instance.loader.version));
  const loader = () => ({ kind, version: kind === "vanilla" ? null : loaderVersion });
  const targetLabel = () => `${kind === "vanilla" ? "Minecraft" : loaderLabel[kind]} ${minecraft}`;

  // ---------- plan ----------
  let plan = $state<RetargetPlan | null>(null);
  let copy = $state<"copy" | "here">("copy");
  let incompatible = $state<"disable" | "remove">("disable");

  async function check() {
    step = "checking";
    try { plan = await api.retargetPlan(instance.id, minecraft, loader()); step = "plan"; }
    catch (e) { toast(String(e), true); step = "pick"; }
  }
  const order: Record<RetargetAction, number> = { update: 0, disable: 1, keep: 2, unknown: 3 };
  let sorted = $derived(plan ? [...plan.items].sort((a, b) => order[a.action] - order[b.action] || a.title.localeCompare(b.title, undefined, { sensitivity: "base" })) : []);
  let counts = $derived(plan ? Object.fromEntries((["update", "keep", "disable", "unknown"] as RetargetAction[]).map((a) => [a, plan!.items.filter((i) => i.action === a).length])) as Record<RetargetAction, number> : null);
  let lockedChanging = $derived(plan?.items.filter((i) => i.locked && i.action !== "keep" && i.action !== "unknown").length ?? 0);
  function status(i: RetargetItem): string {
    switch (i.action) {
      case "update": return `Will update to ${i.to_version}`;
      case "keep": return "Already compatible, stays";
      case "disable": return incompatible === "remove" ? "No compatible version: will be removed" : i.disabled ? "No compatible version: stays disabled" : "No compatible version: will be disabled";
      default: return i.source ? "Unknown: left as is" : "Local file: left as is";
    }
  }
  const statusIcon: Record<RetargetAction, string> = { update: "upgrade", keep: "check_circle", disable: "block", unknown: "help" };

  // ---------- apply ----------
  let progress = $state<RetargetProgress | null>(null);
  let result = $state<RetargetResult | null>(null);
  let unlisten: (() => void) | null = null;
  onMount(async () => {
    const off = await listen<RetargetProgress>("retarget-progress", (p) => { if (p.instance === instance.id) progress = p; });
    if (closed) off(); else unlisten = off;
  });
  let closed = false;
  onDestroy(() => { closed = true; unlisten?.(); });
  const stageText: Record<string, string> = {
    copy: "Copying the instance", check: "Checking content again", update: "Downloading new versions", disable: "Turning off what doesn't fit", save: "Saving",
  };
  let pct = $derived(progress && progress.total > 0 ? Math.round((progress.done / progress.total) * 100) : null);

  async function applyPlan() {
    step = "applying"; progress = null;
    try {
      result = await api.retargetApply(instance.id, minecraft, loader(), { copy: copy === "copy", remove_incompatible: incompatible === "remove" });
      await refreshInstances();
      step = "done";
    } catch (e) { toast(String(e), true); step = "plan"; }
  }
  function finish() {
    if (result) app.selected = result.instance.id;
    onclose();
  }
  const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;
  let busy = $derived(step === "checking" || step === "applying");
</script>

<svelte:window onkeydown={(e) => { if (e.key === "Escape") { !busy && (step === "done" ? finish() : onclose()); } else enterPressesPrimary(e, "rt-title"); }} />
<div class="scrim" onclick={() => !busy && (step === "done" ? finish() : onclose())} role="presentation"></div>
<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="rt-title">
  <h2 id="rt-title">{step === "done" ? "Version changed" : "Change version"}</h2>

  {#if step === "pick" || step === "checking"}
    <p class="muted">Now on {instance.loader.kind === "vanilla" ? "Minecraft" : loaderLabel[instance.loader.kind]} {instance.minecraft}{instance.loader.version ? ` (loader ${instance.loader.version})` : ""}.
      Mods, resource packs and shaders are moved to versions made for the new choice where they exist.</p>
    <div class="two">
      <Field label="Minecraft version">
        <select bind:value={minecraft} disabled={busy}>
          {#each shown as v (v.id)}<option value={v.id}>{v.id}{versionNote(v)}{v.id === instance.minecraft ? " (current)" : ""}</option>{/each}
        </select>
      </Field>
      <label class="row snap"><span>Snapshots &amp; April Fools</span><input type="checkbox" class="switch" bind:checked={snapshots} disabled={busy} /></label>
      <label class="row snap"><span>Loader pre-releases</span><input type="checkbox" class="switch" bind:checked={prereleases} disabled={busy} /></label>
    </div>
    <Field label="Mod loader" hint={loadingLoaders ? "Checking which loaders support this version…" : missing.length ? `Not available for ${minecraft}: ${missing.join(", ")}${!prereleases && missing.some((m) => all[LOADERS.find((k) => loaderLabel[k] === m)!]?.length) ? " (some only as pre-releases)" : ""}` : undefined}>
      <Choice bind:value={kind} label="Mod loader" options={loaderOptions} />
    </Field>
    {#if kind !== "vanilla"}
      <Field label="{loaderLabel[kind]} version">
        <select bind:value={loaderVersion} disabled={busy || loadingLoaders}>
          {#if loadingLoaders}<option value={loaderVersion}>Loading…</option>{/if}
          {#each available[kind] ?? [] as v, n (v)}<option value={v}>{v}{all[kind]?.find((x) => x.version === v)?.pre ? " (pre-release)" : ""}{n === 0 ? " (latest)" : ""}{v === instance.loader.version && kind === instance.loader.kind ? " (current)" : ""}</option>{/each}
        </select>
      </Field>
    {/if}
    <div class="actions">
      <m3e-button variant="text" onclick={onclose} disabled={busy}>Cancel</m3e-button>
      <m3e-button variant="filled" disabled={busy || loadingLoaders || !minecraft || unchanged || (kind !== "vanilla" && !loaderVersion)} onclick={check}>
        {#if step === "checking"}<m3e-icon variant="rounded" slot="icon" name="progress_activity" class="spin"></m3e-icon>Checking…{:else}Check{/if}
      </m3e-button>
    </div>

  {:else if step === "plan" && plan && counts}
    <div class="target">
      <span class="chip">{instance.minecraft} {loaderLabel[instance.loader.kind]}</span>
      <m3e-icon variant="rounded" name="arrow_forward"></m3e-icon>
      <span class="chip on">{targetLabel()}{kind !== "vanilla" ? ` · ${loaderVersion}` : ""}</span>
    </div>
    <div class="summary">
      <span class="count update"><m3e-icon variant="rounded" name="upgrade"></m3e-icon>{counts.update} will update</span>
      <span class="count keep"><m3e-icon variant="rounded" name="check_circle"></m3e-icon>{counts.keep} already compatible</span>
      <span class="count disable"><m3e-icon variant="rounded" name="block"></m3e-icon>{counts.disable} no compatible version</span>
      <span class="count unknown"><m3e-icon variant="rounded" name="help"></m3e-icon>{counts.unknown} left as is</span>
    </div>
    {#each plan.warnings as w}<div class="warning"><m3e-icon variant="rounded" name="warning"></m3e-icon><span>{w}</span></div>{/each}
    {#if lockedChanging}
      <div class="note"><m3e-icon variant="rounded" name="lock"></m3e-icon><span>{plural(lockedChanging, "locked item")} must change anyway: the lock is ignored for this, and {lockedChanging === 1 ? "it stays" : "they stay"} locked afterwards.</span></div>
    {/if}
    <div class="list">
      {#if sorted.length === 0}<div class="muted pad">This instance has no mods, resource packs or shaders. Only the version changes.</div>{/if}
      {#each sorted as i (i.path)}
        <div class="item {i.action}">
          <span class="kicon"><m3e-icon variant="rounded" name={kindIcon(i.kind)}></m3e-icon></span>
          <div class="itext">
            <div class="ititle">{i.title}{#if i.locked}<m3e-icon variant="rounded" name="lock" filled class="lock" title="Locked"></m3e-icon>{/if}
              {#if i.dependency}<span class="tag">Dependency</span>{/if}</div>
            <div class="isub">{i.current}{#if i.action === "update"} <span class="arrow">→</span> <span class="newver">{i.to_version}</span>{/if}</div>
            {#if i.note && i.action !== "disable"}<div class="isub note-text">{i.note}</div>{/if}
          </div>
          <span class="status {i.action}" title={i.note ?? ""}><m3e-icon variant="rounded" name={statusIcon[i.action]}></m3e-icon>{status(i)}</span>
        </div>
      {/each}
    </div>
    <Field label="Apply to">
      <Choice bind:value={copy} label="Apply to" options={[{ value: "copy", label: "Make a copy and change the copy" }, { value: "here", label: "Change this instance" }]} />
    </Field>
    {#if counts.disable}
      <Field label="Content with no compatible version">
        <Choice bind:value={incompatible} label="Content with no compatible version" options={[{ value: "disable", label: "Disable them" }, { value: "remove", label: "Remove them" }]} />
      </Field>
    {/if}
    <div class="actions">
      <m3e-button variant="text" onclick={() => (step = "pick")}><m3e-icon variant="rounded" slot="icon" name="arrow_back"></m3e-icon>Back</m3e-button>
      <span class="grow"></span>
      <m3e-button variant="text" onclick={onclose}>Cancel</m3e-button>
      <m3e-button variant="filled" onclick={applyPlan}>{copy === "copy" ? "Copy and change" : "Change"}</m3e-button>
    </div>

  {:else if step === "applying"}
    <div class="working">
      <div>{progress ? stageText[progress.stage] ?? progress.stage : "Starting"}{pct !== null ? ` · ${progress!.done} of ${progress!.total}` : "…"}</div>
      <m3e-linear-progress-indicator mode={pct === null ? "indeterminate" : "determinate"} value={pct ?? 0}></m3e-linear-progress-indicator>
      <p class="muted">Keep the launcher open until this finishes.</p>
    </div>

  {:else if step === "done" && result}
    <p>{result.instance.name} is now on {targetLabel()}.{#if copy === "copy"}{" "}The original instance is unchanged.{/if}{" "}The loader is installed the next time you play.</p>
    <div class="summary">
      <span class="count update"><m3e-icon variant="rounded" name="upgrade"></m3e-icon>{result.updated.length} updated</span>
      <span class="count keep"><m3e-icon variant="rounded" name="check_circle"></m3e-icon>{result.kept} unchanged</span>
      {#if result.disabled.length}<span class="count disable"><m3e-icon variant="rounded" name="block"></m3e-icon>{result.disabled.length} disabled</span>{/if}
      {#if result.removed.length}<span class="count disable"><m3e-icon variant="rounded" name="delete"></m3e-icon>{result.removed.length} removed</span>{/if}
      {#if result.unknown}<span class="count unknown"><m3e-icon variant="rounded" name="help"></m3e-icon>{result.unknown} left as is</span>{/if}
    </div>
    {#each result.notices as n}<div class="warning"><m3e-icon variant="rounded" name="warning"></m3e-icon><span>{n}</span></div>{/each}
    <div class="list">
      {#if result.failed.length}
        <div class="section err">Couldn't update</div>
        {#each result.failed as f}<div class="item"><div class="itext"><div class="ititle">{f.title}</div><div class="isub">{f.error}</div></div></div>{/each}
      {/if}
      {#if result.manual.length}
        <div class="section">Download by hand <span>The author only allows downloads from CurseForge's website. Download {result.manual.length === 1 ? "it" : "them"} and drop {result.manual.length === 1 ? "it" : "them"} into the instance's folder.</span></div>
        <div class="links">{#each result.manual as m}<m3e-button variant="text" size="small" onclick={() => openUrl(m.url)}>{m.name}</m3e-button>{/each}</div>
      {/if}
      {#if result.updated.length}
        <div class="section">Updated</div>
        {#each result.updated as u}<div class="item"><div class="itext"><div class="ititle">{u.title}</div><div class="isub">{u.from} <span class="arrow">→</span> <span class="newver">{u.to}</span></div></div></div>{/each}
      {/if}
      {#if result.disabled.length || result.removed.length}
        <div class="section">{result.removed.length ? "Removed" : "Disabled"} <span>No version for {targetLabel()}.{#if result.disabled.length}{" "}Turn them back on from the Content tab if a version comes out.{/if}</span></div>
        {#each [...result.disabled, ...result.removed] as t}<div class="item"><div class="itext"><div class="ititle">{t}</div></div></div>{/each}
      {/if}
    </div>
    <div class="actions"><m3e-button variant="filled" onclick={finish}>{copy === "copy" ? "Open the copy" : "Done"}</m3e-button></div>
  {/if}
</div>

<style>
  .scrim { position: fixed; inset: 0; background: rgb(0 0 0 / .32); animation: fade 200ms; z-index: 10; }
  .dialog {
    position: fixed; z-index: 11; left: 50%; top: 50%; transform: translate(-50%, -50%);
    width: min(720px, calc(100vw - 48px)); max-height: calc(100vh - 48px); padding: 24px; border-radius: 28px; box-sizing: border-box;
    background: var(--md-sys-color-surface-container-high); color: var(--md-sys-color-on-surface);
    display: flex; flex-direction: column; gap: 16px;
    animation: rise 400ms cubic-bezier(.2, 1.3, .4, 1);
  }
  h2 { margin: 0; font-size: 24px; font-weight: 500; }
  p { margin: 0; }
  .muted { color: var(--md-sys-color-on-surface-variant); font-size: 14px; }
  .pad { padding: 12px; }
  .two { display: grid; grid-template-columns: 1fr auto; gap: 16px; align-items: end; }
  .row { display: flex; align-items: center; gap: 12px; font-size: 14px; }
  .snap { height: 52px; }
  .actions { display: flex; justify-content: flex-end; align-items: center; gap: 8px; }
  .grow { flex: 1; }
  .target { display: flex; align-items: center; gap: 8px; }
  .chip { font-size: 13px; font-weight: 500; padding: 6px 12px; border-radius: 10px; background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface-variant); }
  .chip.on { background: var(--md-sys-color-primary-container); color: var(--md-sys-color-on-primary-container); }
  .summary { display: flex; flex-wrap: wrap; gap: 8px; }
  .count { display: inline-flex; align-items: center; gap: 6px; font-size: 13px; font-weight: 500; padding: 6px 12px 6px 8px; border-radius: 999px; --m3e-icon-size: 18px; }
  .count.update, .status.update { background: var(--md-sys-color-primary-container); color: var(--md-sys-color-on-primary-container); }
  .count.keep, .status.keep { background: var(--md-sys-color-secondary-container); color: var(--md-sys-color-on-secondary-container); }
  .count.disable, .status.disable { background: var(--md-sys-color-error-container); color: var(--md-sys-color-on-error-container); }
  .count.unknown, .status.unknown { background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface-variant); }
  .warning, .note { display: flex; gap: 10px; align-items: flex-start; padding: 12px 14px; border-radius: 16px; font-size: 14px; }
  .warning { background: var(--md-sys-color-tertiary-container); color: var(--md-sys-color-on-tertiary-container); }
  .note { background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface-variant); }
  .list { flex: 1 1 auto; min-height: 80px; overflow: auto; display: flex; flex-direction: column; gap: 2px; border-radius: 20px; padding: 6px; background: var(--md-sys-color-surface-container-low); }
  .item { display: flex; align-items: center; gap: 12px; padding: 8px 10px; border-radius: 14px; }
  .item:hover { background: var(--md-sys-color-surface-container); }
  .kicon { width: 32px; height: 32px; border-radius: 10px; display: grid; place-items: center; flex: none; --m3e-icon-size: 18px;
    background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface-variant); }
  .itext { flex: 1; min-width: 0; }
  .ititle { font-size: 14px; display: flex; align-items: center; gap: 6px; }
  .isub { font-size: 12px; color: var(--md-sys-color-on-surface-variant); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .note-text { white-space: normal; }
  .lock { --m3e-icon-size: 14px; color: var(--md-sys-color-outline); }
  .tag { font-size: 11px; color: var(--md-sys-color-on-surface-variant); }
  .arrow { opacity: .7; }
  .newver { color: var(--md-sys-color-primary); font-weight: 600; }
  .status { flex: none; display: inline-flex; align-items: center; gap: 4px; font-size: 12px; font-weight: 500; padding: 4px 10px 4px 6px; border-radius: 8px; max-width: 46%; --m3e-icon-size: 16px; }
  .item.disable .ititle, .item.unknown .ititle { color: var(--md-sys-color-on-surface-variant); }
  .section { margin: 10px 10px 2px; font-size: 13px; font-weight: 600; }
  .section span { display: block; font-weight: 400; color: var(--md-sys-color-on-surface-variant); }
  .section.err { color: var(--md-sys-color-error); }
  .links { display: flex; flex-wrap: wrap; gap: 4px; padding: 0 6px; }
  .working { display: flex; flex-direction: column; gap: 12px; padding: 12px 0; }
  .spin { animation: spin 1s linear infinite; }
  @keyframes spin { to { transform: rotate(360deg); } }
  @keyframes fade { from { opacity: 0; } }
  @keyframes rise { from { opacity: 0; transform: translate(-50%, -46%) scale(.96); } }
</style>
