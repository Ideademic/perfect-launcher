<script lang="ts">
  import { enterPressesPrimary, modalDialog } from "../lib/dialogKeys";
  // Change an instance's Minecraft version, loader and loader version, and
  // move its content along: pick a target, check what happens to each item, apply.
  import { onDestroy, onMount, untrack } from "svelte";
  import { api, kindIcon, listen, loaderLabel, JAVA_LOADERS, versionNote, openUrl, type LoaderVersionItem, type Instance, type LoaderKind, type RetargetAction, type RetargetItem,
    type RetargetPlan, type RetargetProgress, type RetargetResult, type VersionItem } from "../lib/api";
  import { app, refreshInstances, toast } from "../lib/state.svelte";
  import { t } from "../lib/i18n/index.svelte";
  import { notify, startTask } from "../lib/inbox.svelte";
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
  const LOADERS = JAVA_LOADERS;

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
      case "update": return t("retarget.statusUpdate", { version: i.to_version ?? "" });
      case "keep": return t("retarget.statusKeep");
      case "disable": return incompatible === "remove" ? t("retarget.statusRemove") : i.disabled ? t("retarget.statusStaysDisabled") : t("retarget.statusDisable");
      default: return i.source ? t("retarget.statusUnknown") : t("retarget.statusLocal");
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
  const stageText = (stage: string): string =>
    stage === "copy" ? t("retarget.stageCopy") : stage === "check" ? t("retarget.stageCheck") : stage === "update" ? t("retarget.stageUpdate")
      : stage === "disable" ? t("retarget.stageDisable") : stage === "save" ? t("retarget.stageSave") : stage;
  let pct = $derived(progress && progress.total > 0 ? Math.round((progress.done / progress.total) * 100) : null);

  async function applyPlan() {
    step = "applying"; progress = null;
    const task = startTask();
    const target = `${kind === "vanilla" ? "Minecraft" : loaderLabel[kind]} ${minecraft}`;
    try {
      result = await api.retargetApply(instance.id, minecraft, loader(), { copy: copy === "copy", remove_incompatible: incompatible === "remove" });
      await refreshInstances();
      step = "done";
      notify(task, "retargeted", "downloads", { name: result.instance.name, target, instance: result.instance.id });
    } catch (e) {
      toast(String(e), true); step = "plan";
      notify(task, "retarget-failed", "problems", { name: instance.name, error: String(e), instance: instance.id }, { failed: true });
    }
  }
  function finish() {
    if (result) app.selected = result.instance.id;
    onclose();
  }
  let busy = $derived(step === "checking" || step === "applying");
</script>

<div class="scrim" onclick={() => !busy && (step === "done" ? finish() : onclose())} role="presentation"></div>
<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="rt-title" use:modalDialog={{ onescape: () => !busy && (step === "done" ? finish() : onclose()), onkey: (e) => enterPressesPrimary(e, "rt-title") }}>
  <h2 id="rt-title">{step === "done" ? t("retarget.titleDone") : t("retarget.title")}</h2>

  {#if step === "pick" || step === "checking"}
    <p class="muted">{instance.loader.version
        ? t("retarget.nowOnLoader", { target: instance.loader.kind === "vanilla" ? "Minecraft" : loaderLabel[instance.loader.kind], minecraft: instance.minecraft, loader: instance.loader.version })
        : t("retarget.nowOn", { target: instance.loader.kind === "vanilla" ? "Minecraft" : loaderLabel[instance.loader.kind], minecraft: instance.minecraft })}
      {t("retarget.intro")}</p>
    <div class="two">
      <Field label={t("common.minecraftVersion")}>
        <select bind:value={minecraft} disabled={busy}>
          {#each shown as v (v.id)}<option value={v.id}>{v.id}{versionNote(v)}{v.id === instance.minecraft ? t("retarget.current") : ""}</option>{/each}
        </select>
      </Field>
      <label class="row snap"><span>{t("retarget.snapshots")}</span><input type="checkbox" class="switch" bind:checked={snapshots} disabled={busy} /></label>
      <label class="row snap"><span>{t("retarget.loaderPre")}</span><input type="checkbox" class="switch" bind:checked={prereleases} disabled={busy} /></label>
    </div>
    <Field label={t("common.loader")} hint={loadingLoaders ? t("retarget.checkingLoaders") : missing.length ? (!prereleases && missing.some((m) => all[LOADERS.find((k) => loaderLabel[k] === m)!]?.length)
        ? t("retarget.notAvailablePre", { minecraft, loaders: missing.join(", ") }) : t("retarget.notAvailable", { minecraft, loaders: missing.join(", ") })) : undefined}>
      <Choice bind:value={kind} label={t("common.loader")} options={loaderOptions} />
    </Field>
    {#if kind !== "vanilla"}
      <Field label={t("retarget.loaderVersion", { loader: loaderLabel[kind] })}>
        <select bind:value={loaderVersion} disabled={busy || loadingLoaders}>
          {#if loadingLoaders}<option value={loaderVersion}>{t("common.loading")}</option>{/if}
          {#each available[kind] ?? [] as v, n (v)}<option value={v}>{v}{all[kind]?.find((x) => x.version === v)?.pre ? t("versionNote.preRelease") : ""}{n === 0 ? t("retarget.latest") : ""}{v === instance.loader.version && kind === instance.loader.kind ? t("retarget.current") : ""}</option>{/each}
        </select>
      </Field>
    {/if}
    <div class="actions">
      <m3e-button variant="text" onclick={onclose} disabled={busy}>{t("common.cancel")}</m3e-button>
      <m3e-button variant="filled" disabled={busy || loadingLoaders || !minecraft || unchanged || (kind !== "vanilla" && !loaderVersion)} onclick={check}>
        {#if step === "checking"}<m3e-icon variant="rounded" slot="icon" name="progress_activity" class="spin"></m3e-icon>{t("retarget.checking")}{:else}{t("retarget.check")}{/if}
      </m3e-button>
    </div>

  {:else if step === "plan" && plan && counts}
    <div class="target">
      <span class="chip">{instance.minecraft} {loaderLabel[instance.loader.kind]}</span>
      <m3e-icon variant="rounded" name="arrow_forward"></m3e-icon>
      <span class="chip on">{targetLabel()}{kind !== "vanilla" ? ` · ${loaderVersion}` : ""}</span>
    </div>
    <div class="summary">
      <span class="count update"><m3e-icon variant="rounded" name="upgrade"></m3e-icon>{t("retarget.countUpdate", { count: counts.update })}</span>
      <span class="count keep"><m3e-icon variant="rounded" name="check_circle"></m3e-icon>{t("retarget.countKeep", { count: counts.keep })}</span>
      <span class="count disable"><m3e-icon variant="rounded" name="block"></m3e-icon>{t("retarget.countDisable", { count: counts.disable })}</span>
      <span class="count unknown"><m3e-icon variant="rounded" name="help"></m3e-icon>{t("retarget.countUnknown", { count: counts.unknown })}</span>
    </div>
    {#each plan.warnings as w}<div class="warning"><m3e-icon variant="rounded" name="warning"></m3e-icon><span>{w}</span></div>{/each}
    {#if lockedChanging}
      <div class="note"><m3e-icon variant="rounded" name="lock"></m3e-icon><span>{t("retarget.lockedChanging", { count: lockedChanging })}</span></div>
    {/if}
    <div class="list">
      {#if sorted.length === 0}<div class="muted pad">{t("retarget.noContent")}</div>{/if}
      {#each sorted as i (i.path)}
        <div class="item {i.action}">
          <span class="kicon"><m3e-icon variant="rounded" name={kindIcon(i.kind)}></m3e-icon></span>
          <div class="itext">
            <div class="ititle">{i.title}{#if i.locked}<m3e-icon variant="rounded" name="lock" filled class="lock" title={t("retarget.locked")}></m3e-icon>{/if}
              {#if i.dependency}<span class="tag">{t("retarget.dependency")}</span>{/if}</div>
            <div class="isub">{i.current}{#if i.action === "update"} <span class="arrow">→</span> <span class="newver">{i.to_version}</span>{/if}</div>
            {#if i.note && i.action !== "disable"}<div class="isub note-text">{i.note}</div>{/if}
          </div>
          <span class="status {i.action}" title={i.note ?? ""}><m3e-icon variant="rounded" name={statusIcon[i.action]}></m3e-icon>{status(i)}</span>
        </div>
      {/each}
    </div>
    <Field label={t("retarget.applyTo")}>
      <Choice bind:value={copy} label={t("retarget.applyTo")} options={[{ value: "copy", label: t("retarget.applyCopy") }, { value: "here", label: t("retarget.applyHere") }]} />
    </Field>
    {#if counts.disable}
      <Field label={t("retarget.incompatible")}>
        <Choice bind:value={incompatible} label={t("retarget.incompatible")} options={[{ value: "disable", label: t("retarget.disableThem") }, { value: "remove", label: t("retarget.removeThem") }]} />
      </Field>
    {/if}
    <div class="actions">
      <m3e-button variant="text" onclick={() => (step = "pick")}><m3e-icon variant="rounded" slot="icon" name="arrow_back"></m3e-icon>{t("common.back")}</m3e-button>
      <span class="grow"></span>
      <m3e-button variant="text" onclick={onclose}>{t("common.cancel")}</m3e-button>
      <m3e-button variant="filled" onclick={applyPlan}>{copy === "copy" ? t("retarget.copyAndChange") : t("common.change")}</m3e-button>
    </div>

  {:else if step === "applying"}
    <div class="working">
      <div>{progress ? stageText(progress.stage) : t("retarget.starting")}{pct !== null ? ` · ${t("retarget.progress", { done: progress!.done, total: progress!.total })}` : "…"}</div>
      <m3e-linear-progress-indicator mode={pct === null ? "indeterminate" : "determinate"} value={pct ?? 0}></m3e-linear-progress-indicator>
      <p class="muted">{t("retarget.keepOpen")}</p>
    </div>

  {:else if step === "done" && result}
    <p>{t("retarget.nowOnTarget", { name: result.instance.name, target: targetLabel() })}{#if copy === "copy"}{" "}{t("retarget.originalUnchanged")}{/if}{" "}{t("retarget.loaderNextPlay")}</p>
    <div class="summary">
      <span class="count update"><m3e-icon variant="rounded" name="upgrade"></m3e-icon>{t("retarget.countUpdated", { count: result.updated.length })}</span>
      <span class="count keep"><m3e-icon variant="rounded" name="check_circle"></m3e-icon>{t("retarget.countUnchanged", { count: result.kept })}</span>
      {#if result.disabled.length}<span class="count disable"><m3e-icon variant="rounded" name="block"></m3e-icon>{t("retarget.countDisabled", { count: result.disabled.length })}</span>{/if}
      {#if result.removed.length}<span class="count disable"><m3e-icon variant="rounded" name="delete"></m3e-icon>{t("retarget.countRemoved", { count: result.removed.length })}</span>{/if}
      {#if result.unknown}<span class="count unknown"><m3e-icon variant="rounded" name="help"></m3e-icon>{t("retarget.countUnknown", { count: result.unknown })}</span>{/if}
    </div>
    {#each result.notices as n}<div class="warning"><m3e-icon variant="rounded" name="warning"></m3e-icon><span>{n}</span></div>{/each}
    <div class="list">
      {#if result.failed.length}
        <div class="section err">{t("retarget.couldntUpdate")}</div>
        {#each result.failed as f}<div class="item"><div class="itext"><div class="ititle">{f.title}</div><div class="isub">{f.error}</div></div></div>{/each}
      {/if}
      {#if result.manual.length}
        <div class="section">{t("retarget.manualTitle")} <span>{t("retarget.manualText", { count: result.manual.length })}</span></div>
        <div class="links">{#each result.manual as m}<m3e-button variant="text" size="small" onclick={() => openUrl(m.url)}>{m.name}</m3e-button>{/each}</div>
      {/if}
      {#if result.updated.length}
        <div class="section">{t("retarget.updated")}</div>
        {#each result.updated as u}<div class="item"><div class="itext"><div class="ititle">{u.title}</div><div class="isub">{u.from} <span class="arrow">→</span> <span class="newver">{u.to}</span></div></div></div>{/each}
      {/if}
      {#if result.disabled.length || result.removed.length}
        <div class="section">{result.removed.length ? t("retarget.removed") : t("retarget.disabled")} <span>{t("retarget.noVersionFor", { target: targetLabel() })}{#if result.disabled.length}{" "}{t("retarget.turnBackOn")}{/if}</span></div>
        {#each [...result.disabled, ...result.removed] as gone}<div class="item"><div class="itext"><div class="ititle">{gone}</div></div></div>{/each}
      {/if}
    </div>
    <div class="actions"><m3e-button variant="filled" onclick={finish}>{copy === "copy" ? t("retarget.openCopy") : t("common.done")}</m3e-button></div>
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
  @keyframes fade { from { opacity: 0; } }
  @keyframes rise { from { opacity: 0; transform: translate(-50%, -46%) scale(.96); } }
</style>
