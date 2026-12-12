<script lang="ts">
  import { modalDialog } from "../lib/dialogKeys";
  // The unsaved changes: each one (with Discard), conflicts with GitHub (Keep mine / Take GitHub's), the commit
  // message, and "Save N changes to GitHub" (one commit). A sheet on the right of the editor.
  import { type PendingChange } from "../lib/api";
  import { formatAgo, t } from "../lib/i18n/index.svelte";
  import Modal from "../components/Modal.svelte";
  import ProblemList from "./ProblemList.svelte";
  import { commit, discard, rebase, resolve, tool } from "./store.svelte";

  let { onclose }: { onclose: () => void } = $props();
  const changes = $derived(tool.source?.changes ?? []);
  const conflicts = $derived(changes.filter((c) => c.conflict));
  let message = $state("");
  let refreshing = $state(false);
  /** The change being discarded, its "also delete uploaded files" choice, and what depends on it (once known). */
  let discarding = $state<{ change: PendingChange; files: boolean; dependents: PendingChange[] | null } | null>(null);

  const placeholder = $derived(changes.length === 0 ? "" : changes.length === 1 ? changes[0].message
    : t("sourceTool.changes.defaultMessage", { message: changes[0].message, count: changes.length - 1 }));
  const icon = (c: PendingChange) => (c.kind === "source" || c.kind === "init" ? "tune" : c.kind === "version" || c.kind === "delete_version" ? "deployed_code" : "inventory_2");
  const uploads = (c: PendingChange) => (discarding?.dependents ?? []).concat(c).reduce((n, x) => n + x.assets.length, 0);

  async function save() {
    if (await commit(message)) { message = ""; if (!(tool.source?.changes.length)) onclose(); }
  }
  async function refresh() {
    refreshing = true;
    try { await rebase(); } finally { refreshing = false; }
  }
  async function confirmDiscard() {
    if (!discarding) return;
    const d = discarding;
    const r = await discard(d.change.id, d.files, d.dependents !== null);
    if (!r) return;
    if (r.done) discarding = null;
    else discarding = { ...d, dependents: r.dependents };
  }
</script>

<div class="scrim" onclick={onclose} role="presentation"></div>
<div class="sheet" role="dialog" aria-modal="true" aria-labelledby="changes-title" use:modalDialog={{ onescape: onclose }}>
  <div class="head">
    <h2 id="changes-title">{t("sourceTool.changes.title")}</h2>
    <m3e-icon-button onclick={onclose} aria-label={t("common.close")}><m3e-icon variant="rounded" name="close"></m3e-icon></m3e-icon-button>
  </div>
  <div class="body">
    {#if conflicts.length}
      <div class="conflicts">
        <m3e-icon variant="rounded" name="sync_problem"></m3e-icon>
        <span>{t("sourceTool.changes.conflictsNote", { count: conflicts.length })}</span>
      </div>
    {/if}
    {#if !changes.length}
      <p class="st-note">{t("sourceTool.changes.none")}</p>
    {:else}
      <ul>
        {#each changes as c (c.id)}
          <li class:bad={!!c.conflict}>
            <span class="kind {c.state}" title={t(`sourceTool.changes.state.${c.state}`)}><m3e-icon variant="rounded" name={icon(c)}></m3e-icon></span>
            <div class="text">
              <span class="msg">{c.message}</span>
              <span class="sub">{formatAgo(c.at)}{#if c.assets.length} · {t("sourceTool.changes.uploads", { count: c.assets.length })}{/if}{#if c.assets_to_delete.length} · {t("sourceTool.changes.filesLater", { count: c.assets_to_delete.length })}{/if}</span>
              {#if c.conflict}
                <span class="reason"><m3e-icon variant="rounded" name="sync_problem"></m3e-icon>{c.conflict.reason}</span>
                <div class="resolve">
                  {#if c.conflict.can_keep}<m3e-button variant="tonal" size="small" disabled={tool.saving} onclick={() => resolve(c.id, true)}>{t("sourceTool.changes.keepMine")}</m3e-button>{/if}
                  <m3e-button variant="text" size="small" disabled={tool.saving} onclick={() => resolve(c.id, false)}>{t("sourceTool.changes.takeTheirs")}</m3e-button>
                </div>
              {/if}
            </div>
            {#if !c.conflict}
              <m3e-icon-button aria-label={t("sourceTool.changes.discardThis", { message: c.message })} title={t("sourceTool.changes.discard")} disabled={tool.saving}
                onclick={() => (discarding = { change: c, files: true, dependents: null })}><m3e-icon variant="rounded" name="undo"></m3e-icon></m3e-icon-button>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
    {#if tool.commitBlocked?.length}
      <div class="blocked"><b>{t("sourceTool.changes.notSavedAll")}</b><ProblemList problems={tool.commitBlocked} /></div>
    {/if}
  </div>
  <div class="foot">
    {#if changes.length}
      <label class="field">
        <span>{t("sourceTool.changes.message")}</span>
        <input bind:value={message} placeholder={placeholder} maxlength="200" onkeydown={(e) => { if (e.key === "Enter" && !conflicts.length) save(); }} />
      </label>
    {/if}
    <div class="buttons">
      <m3e-button variant="text" disabled={refreshing || tool.committing} onclick={refresh} title={t("sourceTool.changes.refreshHint")}>
        <m3e-icon variant="rounded" slot="icon" name="sync"></m3e-icon>{t("sourceTool.changes.refresh")}</m3e-button>
      <m3e-button variant="filled" disabled={!changes.length || conflicts.length > 0 || tool.committing || tool.saving} onclick={save}>
        <m3e-icon variant="rounded" slot="icon" name="cloud_upload"></m3e-icon>{tool.committing ? t("sourceTool.saving") : t("sourceTool.changes.saveAll", { count: changes.length })}
      </m3e-button>
    </div>
  </div>
</div>

{#if discarding}
  {@const d = discarding}
  <Modal title={t("sourceTool.changes.discardQ", { message: d.change.message })} onclose={() => (discarding = null)} onsubmit={confirmDiscard} busy={tool.saving}>
    <p class="st-note">{t("sourceTool.changes.discardText")}</p>
    {#if d.dependents?.length}
      <p class="st-note">{t("sourceTool.changes.dependentsIntro")}</p>
      <ul class="deps">{#each d.dependents as x (x.id)}<li>{x.message}</li>{/each}</ul>
    {/if}
    {#if uploads(d.change)}
      <!-- svelte-ignore a11y_label_has_associated_control -->
      <label class="st-check"><m3e-checkbox checked={d.files} onchange={(e: Event) => (d.files = (e.currentTarget as HTMLInputElement).checked)}></m3e-checkbox>{t("sourceTool.changes.alsoDeleteUploads", { count: uploads(d.change) })}</label>
    {/if}
    {#snippet actions()}
      <m3e-button variant="text" onclick={() => (discarding = null)}>{t("common.cancel")}</m3e-button>
      <m3e-button variant="filled" disabled={tool.saving} onclick={confirmDiscard}>
        {d.dependents?.length ? t("sourceTool.changes.discardAll", { count: d.dependents.length + 1 }) : t("sourceTool.changes.discard")}
      </m3e-button>
    {/snippet}
  </Modal>
{/if}

<style>
  .scrim { position: fixed; inset: 0; background: rgb(0 0 0 / .32); z-index: 20; animation: fade 200ms; }
  .sheet {
    position: fixed; z-index: 21; top: 8px; right: 8px; bottom: 8px; width: min(460px, calc(100vw - 32px)); border-radius: 28px;
    background: var(--md-sys-color-surface-container-low); color: var(--md-sys-color-on-surface); display: flex; flex-direction: column;
    box-shadow: 0 8px 32px rgb(0 0 0 / .25); animation: slide 350ms cubic-bezier(.2, 1, .4, 1);
  }
  .head { display: flex; align-items: center; justify-content: space-between; padding: 16px 12px 8px 24px; }
  h2 { margin: 0; font-size: 20px; font-weight: 500; }
  .body { flex: 1; overflow: auto; padding: 4px 16px 12px; display: flex; flex-direction: column; gap: 12px; }
  .conflicts { display: flex; gap: 10px; align-items: flex-start; padding: 12px 14px; border-radius: 16px; font-size: 14px;
    background: var(--md-sys-color-error-container); color: var(--md-sys-color-on-error-container); }
  ul { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 4px; }
  li { display: flex; align-items: flex-start; gap: 12px; padding: 10px 6px 10px 10px; border-radius: 18px; background: var(--md-sys-color-surface-container); }
  li.bad { background: color-mix(in srgb, var(--md-sys-color-error-container) 55%, var(--md-sys-color-surface-container)); }
  .kind { width: 36px; height: 36px; border-radius: 12px; flex: none; display: grid; place-items: center; --m3e-icon-size: 20px;
    background: var(--md-sys-color-secondary-container); color: var(--md-sys-color-on-secondary-container); }
  .kind.new { background: var(--md-sys-color-tertiary-container); color: var(--md-sys-color-on-tertiary-container); }
  .kind.deleted { background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface-variant); }
  .text { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 2px; }
  .msg { font-size: 14px; font-weight: 500; overflow-wrap: anywhere; }
  .sub { font-size: 12px; color: var(--md-sys-color-on-surface-variant); }
  .reason { display: flex; gap: 6px; align-items: center; font-size: 13px; color: var(--md-sys-color-error); --m3e-icon-size: 16px; margin-top: 4px; }
  .resolve { display: flex; gap: 6px; flex-wrap: wrap; margin-top: 4px; }
  .blocked { padding: 12px 16px; border-radius: 20px; background: var(--md-sys-color-error-container); color: var(--md-sys-color-on-error-container); font-size: 14px; }
  .foot { padding: 12px 16px 16px; display: flex; flex-direction: column; gap: 10px; border-top: 1px solid var(--md-sys-color-outline-variant); }
  .field { display: flex; flex-direction: column; gap: 6px; font-size: 13px; font-weight: 500; color: var(--md-sys-color-on-surface-variant); }
  .field input { font: inherit; font-size: 14px; font-weight: 400; height: 44px; padding: 0 14px; border-radius: 14px; border: 2px solid transparent; outline: 0;
    background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface); }
  .field input:focus { border-color: var(--md-sys-color-primary); }
  .buttons { display: flex; justify-content: flex-end; gap: 8px; flex-wrap: wrap; }
  .deps { margin: 0; padding-left: 20px; list-style: disc; font-size: 14px; }
  .deps li { display: list-item; background: none; padding: 0; }
  @keyframes fade { from { opacity: 0; } }
  @keyframes slide { from { transform: translateX(40px); opacity: 0; } }
</style>
