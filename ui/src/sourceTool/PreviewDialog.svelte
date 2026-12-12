<script lang="ts">
  // "Preview as a friend": read the source the way Perfect Launcher does, with the read-only
  // token friends get, and try downloading a few files. It's what's saved on GitHub: unsaved changes aren't in it
  // ("Preview in Browse" shows those).
  import { api, type SourcePreview } from "../lib/api";
  import { t } from "../lib/i18n/index.svelte";
  import Field from "../components/Field.svelte";
  import Modal from "../components/Modal.svelte";
  import ProblemList from "./ProblemList.svelte";
  import { tool } from "./store.svelte";

  let { onclose }: { onclose: () => void } = $props();
  let key = $state("");
  let busy = $state(false);
  let result = $state<SourcePreview | null>(null);
  async function run() {
    if (busy) return;
    busy = true;
    try { result = await api.toolPreview(key.trim() || null); }
    catch (e) { result = { name: "", description: "", projects: 0, versions: 0, problems: [], error: String(e), files: [] }; }
    finally { busy = false; }
  }
</script>

<Modal title={t("sourceTool.preview.title")} {onclose} onsubmit={run} {busy} width={620}>
  <p class="st-note">{t("sourceTool.preview.intro")}</p>
  <p class="published"><m3e-icon variant="rounded" name="cloud_done"></m3e-icon><span>{t("sourceTool.changes.previewPublished")}</span></p>
  <Field label={t("sourceTool.preview.key")} hint={tool.source?.private ? t("sourceTool.preview.keyPrivate") : t("sourceTool.preview.keyPublic")}>
    <input type="password" bind:value={key} autocomplete="off" placeholder="github_pat_…" />
  </Field>
  {#if busy}<m3e-loading-indicator></m3e-loading-indicator>{/if}
  {#if result && !busy}
    {#if result.error}
      <div class="res bad"><m3e-icon variant="rounded" name="error"></m3e-icon><span>{result.error}</span></div>
    {:else}
      <div class="res good"><m3e-icon variant="rounded" name="check_circle"></m3e-icon>
        <span>{t("sourceTool.preview.ok", { name: result.name, projects: t("sourceTool.preview.projects", { count: result.projects }), versions: t("sourceTool.preview.versions", { count: result.versions }) })}</span></div>
      {#if result.files.length}
        <b>{t("sourceTool.preview.files")}</b>
        <ul>
          {#each result.files as f}
            <li class:bad={!f.ok}><m3e-icon variant="rounded" name={f.ok ? "download_done" : "file_download_off"}></m3e-icon>
              <span>{f.project} · <span class="st-mono">{f.filename}</span>{#if f.error}<br /><span class="err">{f.error}</span>{/if}</span></li>
          {/each}
        </ul>
      {/if}
      {#if result.problems.length}<b>{t("sourceTool.check.title", { count: result.problems.length })}</b><ProblemList problems={result.problems} />{/if}
      {#if !key.trim() && !tool.source?.private}<p class="st-note">{t("sourceTool.preview.cacheNote")}</p>{/if}
    {/if}
  {/if}
  {#snippet actions()}
    <m3e-button variant="text" onclick={onclose}>{t("common.close")}</m3e-button>
    <m3e-button variant="filled" disabled={busy} onclick={run}>{t("sourceTool.preview.run")}</m3e-button>
  {/snippet}
</Modal>

<style>
  .published { margin: 0; display: flex; gap: 8px; align-items: flex-start; font-size: 13px; padding: 10px 14px; border-radius: 14px; --m3e-icon-size: 18px;
    background: var(--md-sys-color-surface-container-high); color: var(--md-sys-color-on-surface-variant); }
  .res { display: flex; gap: 10px; align-items: flex-start; padding: 12px 14px; border-radius: 16px; user-select: text; }
  .good { background: var(--md-sys-color-secondary-container); color: var(--md-sys-color-on-secondary-container); }
  .res.bad { background: var(--md-sys-color-error-container); color: var(--md-sys-color-on-error-container); }
  ul { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 6px; font-size: 14px; }
  li { display: flex; gap: 8px; align-items: flex-start; --m3e-icon-size: 20px; }
  li.bad m3e-icon, .err { color: var(--md-sys-color-error); }
</style>
