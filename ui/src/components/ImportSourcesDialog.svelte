<script lang="ts">
  // After an import (or "Try again" on a waiting file in the Content tab): offer to add the custom
  // sources the pack uses, take an API key for private ones, and try failed downloads again.
  // Closing leaves the instance as it is; waiting files stay in its Content tab.
  import { onMount, untrack } from "svelte";
  import { SvelteMap } from "svelte/reactivity";
  import { api, type PackSource, type Pending } from "../lib/api";
  import { t } from "../lib/i18n/index.svelte";
  import { app } from "../lib/state.svelte";
  import { loadSources } from "../lib/sources.svelte";
  import Modal from "./Modal.svelte";

  let { review, onclose }: { review: { instance: string; name: string; pending: Pending[]; missing: PackSource[] }; onclose: () => void } = $props();

  const norm = (u: string) => u.trim().replace(/\/+$/, "").replace(/\.git$/, "").toLowerCase();
  interface Group { id: string; source: PackSource | null }
  // One group per source (sources with nothing pending too: adding them still brings updates), then the rest.
  const groups: Group[] = (() => {
    const out: Group[] = [];
    const add = (s: PackSource | null) => {
      const id = s ? norm(s.url) + "#" + (s.git_ref ?? "") : "";
      if (!out.some((g) => g.id === id)) out.push({ id, source: s });
    };
    for (const s of review.missing) add(s);
    for (const p of review.pending) add(p.source);
    return out.sort((a, b) => (a.source ? 0 : 1) - (b.source ? 0 : 1));
  })();
  const groupOf = (p: Pending) => (p.source ? norm(p.source.url) + "#" + (p.source.git_ref ?? "") : "");

  // A working copy: the dialog shows what's still waiting as retries succeed.
  let pending = $state<Pending[]>(untrack(() => [...review.pending]));
  /** Source key ("custom:<id>") of each group's source once it's added. */
  const added = new SvelteMap<string, string | null>();
  const keys = new SvelteMap<string, string>();
  const errors = new SvelteMap<string, string>();
  let busy = $state<string | null>(null);

  onMount(async () => {
    for (const g of groups) if (g.source) added.set(g.id, await api.hasPackSource(g.source).catch(() => null));
  });

  const filesOf = (g: Group) => pending.filter((p) => groupOf(p) === g.id);
  const fileName = (p: string) => p.split("/").pop() ?? p;

  async function go(g: Group) {
    busy = g.id; errors.delete(g.id);
    const key = keys.get(g.id)?.trim() || null;
    try {
      if (g.source && !added.get(g.id)) {
        const info = await api.addSource(g.source.url, g.source.git_ref ?? null, g.source.host ?? null, g.source.name, null, key);
        added.set(g.id, info.key);
        await loadSources();
      } else if (g.source && key) {
        await api.setSourceKey(added.get(g.id)!.replace(/^custom:/, ""), key);
        await loadSources();
      }
      const paths = filesOf(g).map((p) => p.path);
      if (paths.length) {
        const left = await api.retryPending(review.instance, paths);
        pending = [...pending.filter((p) => !paths.includes(p.path)), ...left.filter((p) => paths.includes(p.path))];
        app.contentAdded[review.instance] = (app.contentAdded[review.instance] ?? 0) + 1;
        const still = left.find((p) => paths.includes(p.path));
        if (still) errors.set(g.id, still.error);
      }
    } catch (e) { errors.set(g.id, String(e)); }
    finally { busy = null; }
  }

  let allDone = $derived(pending.length === 0 && groups.every((g) => !g.source || added.get(g.id)));
</script>

<Modal title={t("sources.import.title", { name: review.name })} {onclose} width={560} busy={busy !== null}>
  <p class="muted">{allDone ? t("sources.import.allDone") : t("sources.import.intro")}</p>
  {#each groups as g (g.id)}
    {@const files = filesOf(g)}
    {@const isAdded = !!added.get(g.id)}
    {#if g.source || files.length}
      <div class="card">
        <div class="head">
          <m3e-icon variant="rounded" name={g.source ? "deployed_code" : "cloud_off"}></m3e-icon>
          <div class="grow">
            <div class="name">{g.source ? g.source.name : t("sources.import.otherFiles")}</div>
            {#if g.source}<div class="sub" title={g.source.url}>{g.source.url}{g.source.git_ref ? ` · ${g.source.git_ref}` : ""}</div>{/if}
          </div>
          {#if g.source}<span class="state" class:ok={isAdded}>{isAdded ? t("sources.import.added") : t("sources.import.notAdded")}</span>{/if}
        </div>
        {#if files.length}
          <div class="files">
            <span class="sub">{t("sources.import.filesFailed", { count: files.length })}</span>
            {#each files.slice(0, 6) as p (p.path)}<span class="file" title={p.error}>{fileName(p.path)}</span>{/each}
            {#if files.length > 6}<span class="sub">{t("sources.import.andMore", { count: files.length - 6 })}</span>{/if}
          </div>
        {/if}
        {#if errors.get(g.id)}<div class="error">{errors.get(g.id)}</div>{:else if files[0]}<div class="sub">{files[0].error}</div>{/if}
        {#if g.source && (!isAdded || files.length)}
          <div class="row">
            <input type="password" placeholder={t("sources.import.apiKey")} value={keys.get(g.id) ?? ""} oninput={(e) => keys.set(g.id, (e.target as HTMLInputElement).value)}
                   aria-label={t("sources.import.apiKey")} data-no-submit />
            <m3e-button variant="filled" size="small" disabled={busy !== null} onclick={() => go(g)}>
              {busy === g.id ? t("common.loading") : !isAdded ? (files.length ? t("sources.import.addAndRetry") : t("sources.import.addSource")) : t("common.retry")}
            </m3e-button>
          </div>
        {:else if files.length}
          <div class="row end"><m3e-button variant="tonal" size="small" disabled={busy !== null} onclick={() => go(g)}>{busy === g.id ? t("common.loading") : t("common.retry")}</m3e-button></div>
        {/if}
      </div>
    {/if}
  {/each}
  <p class="muted small">{t("sources.import.keyNote")}</p>
  {#snippet actions()}
    <m3e-button variant={allDone ? "filled" : "text"} onclick={onclose}>{allDone ? t("common.done") : t("sources.import.later")}</m3e-button>
  {/snippet}
</Modal>

<style>
  .muted { margin: 0; color: var(--md-sys-color-on-surface-variant); }
  .small { font-size: 12px; }
  .card { display: flex; flex-direction: column; gap: 8px; padding: 14px; border-radius: 20px; background: var(--md-sys-color-surface-container); }
  .head { display: flex; align-items: center; gap: 10px; }
  .grow { flex: 1; min-width: 0; }
  .name { font-weight: 600; }
  .sub { font-size: 12px; color: var(--md-sys-color-on-surface-variant); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .state { font-size: 12px; padding: 2px 8px; border-radius: 8px; background: var(--md-sys-color-surface-container-highest); white-space: nowrap; }
  .state.ok { background: var(--md-sys-color-primary-container); color: var(--md-sys-color-on-primary-container); }
  .files { display: flex; flex-wrap: wrap; gap: 6px; align-items: center; }
  .files .sub { width: 100%; }
  .file { font: 12px ui-monospace, Menlo, monospace; padding: 2px 8px; border-radius: 8px; background: var(--md-sys-color-surface-container-highest); }
  .row { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  .row.end { justify-content: flex-end; }
  .row input { flex: 1; min-width: 160px; font: inherit; height: 40px; padding: 0 14px; border-radius: 12px; border: 2px solid transparent; outline: 0;
    background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface); }
  .row input:focus { border-color: var(--md-sys-color-primary); }
  .error { padding: 8px 12px; border-radius: 12px; font-size: 13px; background: var(--md-sys-color-error-container); color: var(--md-sys-color-on-error-container); }
</style>
