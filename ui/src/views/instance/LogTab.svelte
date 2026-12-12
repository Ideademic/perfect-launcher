<script lang="ts">
  import { api, openPath, type Instance } from "../../lib/api";
  import { app, toast, showLastCrash } from "../../lib/state.svelte";
  import { modKey } from "../../lib/platform";
  import { t } from "../../lib/i18n/index.svelte";
  import { rovingIndex } from "../../lib/a11y";

  let { instance }: { instance: Instance } = $props();
  let logEl = $state<HTMLElement>();
  let findEl = $state<HTMLInputElement>();
  let live = $derived(app.logs[instance.id] ?? []);
  let running = $derived(app.running.includes(instance.id) || !!app.progress[instance.id]);

  // When nothing was streamed this run, show the last session's logs/latest.log.
  let previous = $state<string[] | null>(null);
  $effect(() => {
    const id = instance.id;
    previous = null;
    if (live.length || running) return;
    api.previousLog(id).then((text) => { if (id === instance.id && text) previous = text.split(/\r?\n/).filter((l, n, a) => l || n < a.length - 1); }).catch(() => {});
  });
  let fromFile = $derived(!live.length && !!previous?.length);
  let lines = $derived(live.length ? live : previous ?? []);

  // ---------- filter and find ----------
  type Level = "all" | "warn" | "error";
  let level = $state<Level>("all");
  const isErr = (l: string) => /\bERROR\b|\bFATAL\b|^\[stderr\]|Exception|^\s+at /.test(l);
  const isWarn = (l: string) => /\bWARN(ING)?\b/.test(l);
  let shown = $derived(level === "all" ? lines : lines.filter((l) => isErr(l) || (level === "warn" && isWarn(l))));
  let finding = $state(false);
  let find = $state("");
  let hits = $derived(find ? shown.reduce<number[]>((a, l, n) => (l.toLowerCase().includes(find.toLowerCase()) ? (a.push(n), a) : a), []) : []);
  let hit = $state(0);
  $effect(() => { find; hit = 0; });
  function go(step: number) {
    if (!hits.length) return;
    hit = (hit + step + hits.length) % hits.length;
    follow = false;
    logEl?.querySelector(`[data-line="${hits[hit]}"]`)?.scrollIntoView({ block: "center" });
  }
  function openFind() { finding = true; queueMicrotask(() => { findEl?.focus(); findEl?.select(); }); }
  /** Split a line around the search term, for highlighting. */
  function parts(line: string): [string, boolean][] {
    if (!find) return [[line, false]];
    const out: [string, boolean][] = [];
    const lower = line.toLowerCase(), f = find.toLowerCase();
    let i = 0;
    for (let j = lower.indexOf(f); j >= 0; j = lower.indexOf(f, i)) { out.push([line.slice(i, j), false], [line.slice(j, j + f.length), true]); i = j + f.length; }
    out.push([line.slice(i), false]);
    return out;
  }

  // ---------- following the end ----------
  /** Keep scrolled to the newest line until the person scrolls up. */
  let follow = $state(true);
  function onScroll() {
    if (!logEl) return;
    follow = logEl.scrollHeight - logEl.scrollTop - logEl.clientHeight < 40;
  }
  function jumpToLatest() { follow = true; logEl?.scrollTo({ top: logEl.scrollHeight }); }
  $effect(() => { shown.length; if (follow && logEl && !find) queueMicrotask(() => logEl!.scrollTo({ top: logEl!.scrollHeight })); });

  function copyLog() { navigator.clipboard.writeText(shown.join("\n")); toast(level === "all" ? t("log.copied") : t("log.shownCopied")); }
  async function openFolder() { try { await openPath(await api.logsFolder(instance.id)); } catch (e) { toast(String(e), true); } }
  // One tab stop for the level buttons; arrow keys move between them (like Choice).
  const LEVELS: Level[] = ["all", "warn", "error"];
  function levelKey(e: KeyboardEvent) {
    const next = rovingIndex(e.key, LEVELS.indexOf(level), LEVELS.length);
    if (next === null) return;
    e.preventDefault();
    level = LEVELS[next];
    (e.currentTarget as HTMLElement).querySelectorAll<HTMLButtonElement>("button")[next]?.focus();
  }
</script>

<svelte:window onkeydown={(e) => {
  if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "f") { e.preventDefault(); openFind(); }
  else if (e.key === "Escape" && finding) { finding = false; find = ""; }
}} />

<div class="bar">
  <div class="levels" role="radiogroup" aria-label={t("log.show")} tabindex="-1" onkeydown={levelKey}>
    {#each [["all", t("log.all")], ["warn", t("log.warnings")], ["error", t("log.errors")]] as [v, label] (v)}
      <button role="radio" aria-checked={level === v} tabindex={level === v ? 0 : -1} class:on={level === v} onclick={() => (level = v as Level)}>{label}</button>
    {/each}
  </div>
  {#if finding}
    <div class="find">
      <m3e-icon variant="rounded" name="search"></m3e-icon>
      <input bind:this={findEl} bind:value={find} placeholder={t("log.find")} aria-label={t("log.find")}
             onkeydown={(e) => { if (e.key === "Enter") { e.preventDefault(); go(e.shiftKey ? -1 : 1); } }} />
      <span class="count">{find ? (hits.length ? t("log.matchOf", { n: hit + 1, total: hits.length }) : t("log.noMatches")) : ""}</span>
      <button class="mini" aria-label={t("log.previousMatch")} onclick={() => go(-1)} disabled={!hits.length}><m3e-icon variant="rounded" name="keyboard_arrow_up"></m3e-icon></button>
      <button class="mini" aria-label={t("log.nextMatch")} onclick={() => go(1)} disabled={!hits.length}><m3e-icon variant="rounded" name="keyboard_arrow_down"></m3e-icon></button>
      <button class="mini" aria-label={t("log.closeFind")} onclick={() => { finding = false; find = ""; }}><m3e-icon variant="rounded" name="close"></m3e-icon></button>
    </div>
  {:else}
    <span class="grow"></span>
    <m3e-icon-button aria-label={t("log.find")} title={t("log.findShortcut", { key: `${modKey}F` })} onclick={openFind}><m3e-icon variant="rounded" name="search"></m3e-icon></m3e-icon-button>
  {/if}
</div>
{#if fromFile}<div class="from">{t("log.fromLastSession", { file: "logs/latest.log" })}</div>{/if}

<div class="logwrap">
  <div class="log" bind:this={logEl} onscroll={onScroll}>
    {#if lines.length === 0}
      <div class="nolog">{t("log.empty")}</div>
    {:else if shown.length === 0}
      <div class="nolog">{level === "error" ? t("log.noErrors") : t("log.noWarnings")}</div>
    {:else}
      {#each shown as line, n}<div data-line={n} class:err={isErr(line)} class:warn={isWarn(line)} class:cur={hits.length && hits[hit] === n}>{#each parts(line) as [seg, m]}{#if m}<mark>{seg}</mark>{:else}{seg}{/if}{/each}</div>{/each}
    {/if}
  </div>
  {#if !follow && lines.length}
    <button class="latest" onclick={jumpToLatest}><m3e-icon variant="rounded" name="arrow_downward"></m3e-icon>{t("log.jumpToLatest")}</button>
  {/if}
</div>
<div class="logbar">
  {#if !app.crashOpen[instance.id]}
    <m3e-button variant="text" size="small" onclick={() => showLastCrash(instance.id)}><m3e-icon variant="rounded" slot="icon" name="bug_report"></m3e-icon>{t("log.lastCrash")}</m3e-button>
  {/if}
  <m3e-button variant="text" size="small" onclick={openFolder}><m3e-icon variant="rounded" slot="icon" name="folder_open"></m3e-icon>{t("log.openFolder")}</m3e-button>
  {#if shown.length}<m3e-button variant="text" size="small" onclick={copyLog}><m3e-icon variant="rounded" slot="icon" name="content_copy"></m3e-icon>{t("log.copy")}</m3e-button>{/if}
</div>

<style>
  .bar { display: flex; align-items: center; gap: 8px; margin-top: -4px; }
  .grow { flex: 1; }
  .levels { display: flex; gap: 2px; }
  .levels button {
    font: inherit; font-size: 13px; font-weight: 500; height: 32px; padding: 0 12px; border: 0; cursor: pointer; border-radius: 6px;
    background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface-variant);
    transition: border-radius 300ms cubic-bezier(.2, 1.4, .4, 1);
  }
  .levels button:first-child { border-radius: 16px 6px 6px 16px; }
  .levels button:last-child { border-radius: 6px 16px 16px 6px; }
  .levels button.on { border-radius: 16px; background: var(--md-sys-color-secondary); color: var(--md-sys-color-on-secondary); }
  .find {
    flex: 1; display: flex; align-items: center; gap: 4px; height: 36px; padding: 0 4px 0 12px; border-radius: 18px; min-width: 0;
    background: var(--md-sys-color-surface-container-high); color: var(--md-sys-color-on-surface-variant); --m3e-icon-size: 18px;
  }
  .find input { flex: 1; min-width: 60px; border: 0; outline: 0; background: transparent; color: var(--md-sys-color-on-surface); font: inherit; font-size: 14px; }
  .count { font-size: 12px; white-space: nowrap; }
  .mini { border: 0; background: none; color: inherit; width: 28px; height: 28px; border-radius: 14px; display: grid; place-items: center; cursor: pointer; }
  .mini:hover:not(:disabled) { background: var(--md-sys-color-surface-container-highest); }
  .mini:disabled { opacity: .4; cursor: default; }
  .from { font-size: 12px; color: var(--md-sys-color-on-surface-variant); margin: -8px 0 -8px 4px; }
  .logwrap { flex: 1; min-height: 0; position: relative; display: flex; }
  .log {
    flex: 1; overflow: auto; border-radius: 20px; padding: 12px 14px;
    background: var(--md-sys-color-surface-container-lowest);
    font: 12px/1.5 ui-monospace, "SF Mono", Menlo, monospace; user-select: text; white-space: pre-wrap; word-break: break-all;
  }
  .log .err { color: var(--md-sys-color-error); }
  .log .warn { color: var(--md-sys-color-tertiary); }
  .log .cur { background: color-mix(in srgb, var(--md-sys-color-primary) 12%, transparent); }
  .log mark { background: var(--md-sys-color-tertiary-container); color: var(--md-sys-color-on-tertiary-container); border-radius: 3px; }
  .latest {
    position: absolute; right: 16px; bottom: 16px; display: flex; align-items: center; gap: 6px; padding: 8px 14px 8px 10px; border: 0; cursor: pointer;
    border-radius: 18px; font: inherit; font-size: 13px; font-weight: 500; --m3e-icon-size: 18px; box-shadow: 0 3px 12px rgb(0 0 0 / .2);
    background: var(--md-sys-color-primary); color: var(--md-sys-color-on-primary);
  }
  .logbar { display: flex; flex-wrap: wrap; justify-content: flex-end; align-items: center; gap: 4px 8px; margin-top: -8px; }
</style>
