<script lang="ts">
  import { enterPressesPrimary } from "../lib/dialogKeys";
  import { renderInstanceIcon } from "../lib/iconRender";
  import { parseIcon } from "../lib/icons";
  import { onDestroy, onMount } from "svelte";
  import { SvelteMap, SvelteSet } from "svelte/reactivity";
  import { api, kindIcon, openUrl, pickSavePath, type ExportChoice, type ExportOptions, type Exported, type Instance } from "../lib/api";
  import SourceBadges from "./SourceBadges.svelte";
  import { toast } from "../lib/state.svelte";
  import { t, formatBytes } from "../lib/i18n/index.svelte";
  import { formatCode, newCode, share, type PeerState } from "../lib/p2p";
  import Field from "./Field.svelte";

  let { instance, mode, onclose }: { instance: Instance; mode: "mrpack" | "p2p"; onclose: () => void } = $props();

  let step = $state<"loading" | "choose" | "working" | "saved" | "sharing">("loading");
  let opts = $state<ExportOptions | null>(null);
  let name = $state(""), version = $state("");
  const files = new SvelteSet<string>();
  /** Per section and per content item: link, embed, or leave out. */
  const sectionChoice = new SvelteMap<string, ExportChoice>();
  const itemChoice = new SvelteMap<string, ExportChoice>();
  const open = new SvelteSet<string>();
  let result = $state<Exported | null>(null);

  onMount(async () => {
    try {
      const o = await api.exportOptions(instance.id);
      opts = o; name = o.name; version = o.version;
      for (const f of o.files) if (f.selected) files.add(f.path);
      for (const s of o.sections) sectionChoice.set(s.key, s.choice);
      for (const i of o.items) itemChoice.set(i.path, i.choice);
      step = "choose";
    } catch (e) { toast(String(e), true); onclose(); }
  });

  // Group override files by their top-level folder; single files stand alone.
  let groups = $derived.by(() => {
    const m = new Map<string, { path: string; size: number }[]>();
    for (const f of opts?.files ?? []) {
      const top = f.path.includes("/") ? f.path.split("/")[0] : "";
      if (!m.has(top)) m.set(top, []);
      m.get(top)!.push(f);
    }
    return [...m.entries()].sort(([a], [b]) => (a === "" ? 1 : b === "" ? -1 : a.localeCompare(b)));
  });
  const groupState = (list: { path: string }[]) => {
    const n = list.filter((f) => files.has(f.path)).length;
    return n === 0 ? "none" : n === list.length ? "all" : "some";
  };
  function toggleGroup(list: { path: string }[]) {
    const on = groupState(list) !== "all";
    for (const f of list) on ? files.add(f.path) : files.delete(f.path);
  }
  const toggle = (set: SvelteSet<string>, p: string) => (set.has(p) ? set.delete(p) : set.add(p));
  const size = (b: number) => formatBytes(b);
  const groupSize = (list: { size: number }[]) => size(list.reduce((s, f) => s + f.size, 0));

  const selection = () => ({ name: name.trim() || instance.name, version: version.trim() || "1.0.0", files: [...files],
    sections: Object.fromEntries(sectionChoice), items: Object.fromEntries(itemChoice) });
  /** The section's choice for every item in it. */
  function setSection(key: string, c: ExportChoice) {
    sectionChoice.set(key, c);
    for (const i of opts?.items ?? []) if (i.section === key) itemChoice.set(i.path, c);
  }
  const choiceLabel = (section: string, c: ExportChoice) => c === "skip" ? t("sources.export.skip")
    : c === "file" ? t("sources.export.file") : section.startsWith("custom:") ? t("sources.export.reference") : t("sources.export.include");

  /** The symbol icon as a PNG for the pack's icon.png (pictures are taken from the instance folder). */
  const symbolPng = () => (parseIcon(instance.icon).type === "symbol" ? renderInstanceIcon(instance, 256) : Promise.resolve(null));

  async function start() {
    if (mode === "mrpack") {
      const sel = selection();
      const path = await pickSavePath(`${sel.name} ${sel.version}.mrpack`.replace(/[\\/:*?"<>|]/g, "-"));
      if (!path) return;
      step = "working";
      try { result = await api.exportMrpack(instance.id, sel, path, await symbolPng()); step = "saved"; }
      catch (e) { toast(String(e), true); step = "choose"; }
    } else {
      step = "working";
      try {
        const sel = selection();
        result = await api.exportMrpack(instance.id, sel, null, await symbolPng());
        const bytes = new Uint8Array(await api.exportBytes(instance.id));
        code = newCode();
        const s = await share(code, bytes, { name: sel.name, size: bytes.length },
          (p) => peers.set(p.id, p), (msg) => (shareError = msg));
        if (closed) { s.stop(); return; }
        stopShare = s.stop;
        step = "sharing";
      } catch (e) { toast(String(e), true); step = "choose"; }
    }
  }

  // ---------- P2P ----------
  let code = $state("");
  const peers = new SvelteMap<string, PeerState>();
  let shareError = $state<string | null>(null);
  let stopShare: (() => Promise<void>) | null = null;
  let closed = false;
  function copyCode() { navigator.clipboard.writeText(code); toast(t("export.codeCopied")); }
  const peerLabel = (st: PeerState["status"]) => t(`export.peer.${st}`);

  function close() { closed = true; stopShare?.(); stopShare = null; onclose(); }
  onDestroy(() => { closed = true; stopShare?.(); });
</script>

<svelte:window onkeydown={(e) => { if (e.key === "Escape") { step !== "working" && close(); } else enterPressesPrimary(e, "ex-title"); }} />
<div class="scrim" onclick={() => step !== "working" && step !== "sharing" && close()} role="presentation"></div>
<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="ex-title">
  <h2 id="ex-title">{mode === "mrpack" ? t("export.titleMrpack") : t("export.titleP2p")}</h2>

  {#if step === "loading"}
    <div class="center"><m3e-loading-indicator></m3e-loading-indicator></div>
  {:else if step === "choose" && opts}
    <div class="two">
      <Field label={t("export.packName")}><input bind:value={name} /></Field>
      <Field label={t("common.version")}><input bind:value={version} placeholder="1.0.0" /></Field>
    </div>
    <p class="muted">{t("export.linkedNote")}</p>
    <div class="scroll">
      <div class="section">{t("export.configFiles")}</div>
      {#if groups.length === 0}
        <div class="muted pad">{t("export.noConfig")}</div>
      {/if}
      {#each groups as [top, list] (top)}
        {#if top === ""}
          {#each list as f (f.path)}
            <label class="row">
              <input type="checkbox" checked={files.has(f.path)} onchange={() => toggle(files, f.path)} />
              <m3e-icon variant="rounded" name="description"></m3e-icon>
              <span class="grow">{f.path}</span><span class="size">{size(f.size)}</span>
            </label>
          {/each}
        {:else}
          {@const st = groupState(list)}
          <div class="row">
            <input type="checkbox" checked={st === "all"} indeterminate={st === "some"} onchange={() => toggleGroup(list)} aria-label={t("export.include", { name: top })} />
            <button class="expander" onclick={() => toggle(open, top)} aria-expanded={open.has(top)}>
              <m3e-icon variant="rounded" name="folder" filled={open.has(top)}></m3e-icon>
              <span class="grow">{top}/</span>
              <span class="size">{t("export.selectedOf", { selected: list.filter((f) => files.has(f.path)).length, total: list.length })} · {groupSize(list)}</span>
              <m3e-icon variant="rounded" name={open.has(top) ? "expand_less" : "expand_more"}></m3e-icon>
            </button>
          </div>
          {#if open.has(top)}
            {#each list as f (f.path)}
              <label class="row child">
                <input type="checkbox" checked={files.has(f.path)} onchange={() => toggle(files, f.path)} />
                <span class="grow path">{f.path.slice(top.length + 1)}</span><span class="size">{size(f.size)}</span>
              </label>
            {/each}
          {/if}
        {/if}
      {/each}

      {#each opts.sections as sec (sec.key)}
        {@const list = opts.items.filter((i) => i.section === sec.key)}
        {@const mixed = list.some((i) => itemChoice.get(i.path) !== sectionChoice.get(sec.key))}
        <div class="section">{sec.key === "local" ? t("export.ownFiles") : sec.name}
          <span>{sec.key === "local" ? t("export.ownFilesHint") : sec.key.startsWith("custom:") ? t("sources.export.customHint") : t("sources.export.builtinHint", { name: sec.name })}</span></div>
        <div class="row">
          <button class="expander" onclick={() => toggle(open, `s:${sec.key}`)} aria-expanded={open.has(`s:${sec.key}`)}>
            {#if sec.key === "local"}<m3e-icon variant="rounded" name="folder_open"></m3e-icon>{:else}<SourceBadges keys={[sec.key]} />{/if}
            <span class="grow">{t("sources.export.items", { count: list.length })}</span>
            <m3e-icon variant="rounded" name={open.has(`s:${sec.key}`) ? "expand_less" : "expand_more"}></m3e-icon>
          </button>
          <select class="pick-choice" aria-label={t("sources.export.forAll", { name: sec.name })}
                  onchange={(e) => setSection(sec.key, (e.target as HTMLSelectElement).value as ExportChoice)}>
            {#if mixed}<option value="" disabled selected>{t("sources.export.mixed")}</option>{/if}
            {#each sec.choices as c}<option value={c} selected={!mixed && sectionChoice.get(sec.key) === c}>{choiceLabel(sec.key, c)}</option>{/each}
          </select>
        </div>
        {#if open.has(`s:${sec.key}`)}
          {#each list as it (it.path)}
            <div class="row child">
              <m3e-icon variant="rounded" name={kindIcon(it.kind)}></m3e-icon>
              <span class="grow">{it.title}<span class="sub">{it.path}</span></span>
              <select class="pick-choice small" aria-label={t("export.include", { name: it.title })}
                      onchange={(e) => itemChoice.set(it.path, (e.target as HTMLSelectElement).value as ExportChoice)}>
                {#each sec.choices as c}<option value={c} selected={itemChoice.get(it.path) === c}>{choiceLabel(sec.key, c)}</option>{/each}
              </select>
            </div>
          {/each}
        {/if}
      {/each}
    </div>
    <div class="actions">
      <m3e-button variant="text" onclick={close}>{t("common.cancel")}</m3e-button>
      <m3e-button variant="filled" onclick={start}>
        <m3e-icon variant="rounded" slot="icon" name={mode === "mrpack" ? "save" : "share"}></m3e-icon>{mode === "mrpack" ? t("export.export") : t("export.share")}
      </m3e-button>
    </div>
  {:else if step === "working"}
    <div class="center col">
      <m3e-loading-indicator></m3e-loading-indicator>
      <span class="muted">{t("export.building")}</span>
    </div>
  {:else if step === "saved" && result}
    <div class="center col">
      <m3e-icon variant="rounded" name="check_circle" class="hero"></m3e-icon>
      <span>{t("export.savedTo", { size: size(result.size) })}</span>
      <code>{result.path}</code>
    </div>
    {@render skippedNote()}
    <div class="actions"><m3e-button variant="filled" onclick={close}>{t("common.done")}</m3e-button></div>
  {:else if step === "sharing"}
    <p class="muted">{#each t("export.p2pIntro", { menu: "\u0000" }).split("\u0000") as part, i}{#if i}<strong>{t("export.p2pMenu")}</strong>{/if}{part}{/each}</p>
    <div class="code">
      <span>{formatCode(code)}</span>
      <m3e-icon-button onclick={copyCode} aria-label={t("export.copyCode")} title={t("export.copyCode")}><m3e-icon variant="rounded" name="content_copy"></m3e-icon></m3e-icon-button>
    </div>
    {#if shareError}<div class="error">{shareError}</div>{/if}
    <div class="peers">
      {#if peers.size === 0}
        <div class="muted center-row"><span class="live"></span>{t("export.waiting", { size: size(result?.size ?? 0) })}</div>
      {/if}
      {#each [...peers.values()] as p, n (p.id)}
        <div class="peer">
          <m3e-icon variant="rounded" name={p.status === "done" ? "check_circle" : p.status === "failed" || p.status === "left" ? "error" : "computer"}></m3e-icon>
          <div class="grow">
            <div>{t("export.computer", { n: n + 1 })} · {peerLabel(p.status)}{p.status === "sending" ? ` ${Math.round(p.progress * 100)}%` : ""}</div>
            {#if p.status === "sending" || p.status === "connecting"}
              <m3e-linear-progress-indicator mode={p.progress > 0 ? "determinate" : "indeterminate"} value={Math.round(p.progress * 100)}></m3e-linear-progress-indicator>
            {/if}
          </div>
        </div>
      {/each}
    </div>
    {@render skippedNote()}
    <p class="muted small">{t("export.keepOpen")}</p>
    <div class="actions"><m3e-button variant="filled" onclick={close}>{t("export.stopSharing")}</m3e-button></div>
  {/if}
</div>

{#snippet skippedNote()}
  {#if result?.skipped.length}
    <div class="skipped">
      <m3e-icon variant="rounded" name="info"></m3e-icon>
      <div>
        <strong>{t("export.skipped", { count: result.skipped.length })}</strong>
        {t("export.skippedHint", { count: result.skipped.length })}
        {#each result.skipped as s}
          <div class="skip">
            {#if s.url}<button class="link" onclick={() => openUrl(s.url!)}>{s.title}</button>{:else}{s.title}{/if}
            <span>· {s.reason}</span>
          </div>
        {/each}
      </div>
    </div>
  {/if}
{/snippet}

<style>
  .scrim { position: fixed; inset: 0; background: rgb(0 0 0 / .32); animation: fade 200ms; z-index: 10; }
  .dialog {
    position: fixed; z-index: 11; left: 50%; top: 50%; transform: translate(-50%, -50%);
    width: min(600px, calc(100vw - 48px)); max-height: calc(100vh - 64px); padding: 24px; border-radius: 28px;
    background: var(--md-sys-color-surface-container-high); color: var(--md-sys-color-on-surface);
    display: flex; flex-direction: column; gap: 16px;
    animation: rise 400ms cubic-bezier(.2, 1.3, .4, 1);
  }
  h2 { margin: 0; font-size: 24px; font-weight: 500; }
  .two { display: grid; grid-template-columns: 2fr 1fr; gap: 12px; }
  .muted { margin: 0; font-size: 13px; color: var(--md-sys-color-on-surface-variant); line-height: 1.5; }
  .small { font-size: 12px; }
  .pad { padding: 4px 12px; }
  .scroll { overflow: auto; min-height: 120px; margin: 0 -8px; padding: 0 8px; display: flex; flex-direction: column; gap: 2px; }
  .section { margin: 10px 4px 4px; font-size: 13px; font-weight: 600; }
  .section span { display: block; font-weight: 400; color: var(--md-sys-color-on-surface-variant); }
  .row { display: flex; align-items: center; gap: 10px; padding: 4px 10px; border-radius: 14px; font-size: 14px; min-height: 40px; cursor: pointer; }
  .row:hover { background: var(--md-sys-color-surface-container-highest); }
  .row.child { padding-left: 44px; min-height: 32px; font-size: 13px; }
  .row input[type="checkbox"]:not(.switch) { width: 18px; height: 18px; accent-color: var(--md-sys-color-primary); flex: none; margin: 0; }
  .expander { flex: 1; display: flex; align-items: center; gap: 10px; border: 0; background: none; color: inherit; font: inherit; padding: 0; cursor: pointer; text-align: left; min-height: 32px; }
  .pick-choice { font: inherit; font-size: 13px; height: 34px; padding: 0 10px; border-radius: 10px; border: 0; max-width: 46%;
    background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface); }
  .pick-choice.small { font-size: 12px; height: 30px; }
  .grow { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .path { font-family: ui-monospace, "SF Mono", Menlo, monospace; font-size: 12px; }
  .sub { display: block; font-size: 12px; color: var(--md-sys-color-on-surface-variant); overflow: hidden; text-overflow: ellipsis; }
  .size { font-size: 12px; color: var(--md-sys-color-on-surface-variant); white-space: nowrap; }
  .actions { display: flex; justify-content: flex-end; gap: 8px; }
  .center { display: grid; place-items: center; padding: 24px; }
  .col { display: flex; flex-direction: column; align-items: center; gap: 10px; text-align: center; }
  .col code { font-size: 12px; word-break: break-all; color: var(--md-sys-color-on-surface-variant); }
  :global(.dialog .hero) { --m3e-icon-size: 40px; color: var(--md-sys-color-primary); }
  .code {
    display: flex; align-items: center; justify-content: center; gap: 12px; padding: 18px; border-radius: 24px;
    background: var(--md-sys-color-primary-container); color: var(--md-sys-color-on-primary-container);
    --m3e-icon-button-icon-color: var(--md-sys-color-on-primary-container);
  }
  .code span { font: 500 40px/1 ui-monospace, "SF Mono", Menlo, monospace; letter-spacing: .06em; user-select: all; }
  .peers { display: flex; flex-direction: column; gap: 8px; }
  .peer { display: flex; align-items: center; gap: 12px; padding: 10px 14px; border-radius: 16px; background: var(--md-sys-color-surface-container); font-size: 14px; }
  .peer .grow { white-space: normal; display: flex; flex-direction: column; gap: 6px; }
  .center-row { display: flex; align-items: center; gap: 8px; justify-content: center; padding: 8px; }
  .live { width: 8px; height: 8px; border-radius: 50%; background: var(--md-sys-color-primary); animation: pulse 1.4s infinite; }
  @keyframes pulse { 50% { opacity: .3; } }
  .error { padding: 10px 14px; border-radius: 14px; font-size: 13px; background: var(--md-sys-color-error-container); color: var(--md-sys-color-on-error-container); }
  .skipped {
    display: flex; gap: 12px; align-items: flex-start; padding: 14px; border-radius: 20px; font-size: 13px; line-height: 1.5;
    background: var(--md-sys-color-tertiary-container); color: var(--md-sys-color-on-tertiary-container); max-height: 160px; overflow: auto;
  }
  .skip span { opacity: .8; }
  .link { font: inherit; color: inherit; font-weight: 600; background: none; border: 0; padding: 0; cursor: pointer; text-decoration: underline; }
  @keyframes fade { from { opacity: 0; } }
  @keyframes rise { from { opacity: 0; transform: translate(-50%, -46%) scale(.96); } }
</style>
