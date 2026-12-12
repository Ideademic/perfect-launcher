<script lang="ts">
  // The source's details (source.json) and where release files go. `mode="init"` sets a repository
  // up as a source (inline in the editor, before it has a source.json).
  import { api, type GhRepo } from "../lib/api";
  import { t } from "../lib/i18n/index.svelte";
  import Field from "../components/Field.svelte";
  import Modal from "../components/Modal.svelte";
  import Choice from "../components/Choice.svelte";
  import ColorPalette from "./ColorPalette.svelte";
  import ProblemList from "./ProblemList.svelte";
  import { opened, setUp, stage, tool, toast } from "./store.svelte";

  let { mode, inline = false, onclose = () => {} }: { mode: "init" | "edit"; inline?: boolean; onclose?: () => void } = $props();
  const s = tool.source!;
  const m = s.draft.meta;
  let name = $state(m.name), description = $state(m.description ?? ""), homepage = $state(m.homepage ?? ""), color = $state<string | null>(m.color ?? null);
  let where = $state<"same" | "other">(s.files_repo === s.repo ? "same" : "other");
  let other = $state(s.files_repo === s.repo ? "" : s.files_repo);
  let repos = $state<GhRepo[]>([]);
  let busy = $state(false);
  let error = $state<string | null>(null);
  $effect(() => { if (where === "other" && !repos.length) api.toolRepos().then((r) => (repos = r)).catch(() => {}); });

  async function submit() {
    if (busy || !name.trim()) return;
    busy = true; error = null;
    try {
      const meta = { ...m, format: 1, name: name.trim(), description: description.trim(), homepage: homepage.trim() || null, color };
      const changed = mode === "init" || meta.name !== m.name || meta.description !== (m.description ?? "") || meta.homepage !== (m.homepage ?? null) || meta.color !== (m.color ?? null);
      if (changed && !(await (mode === "init" ? setUp({ kind: "init", meta }) : stage({ kind: "source", meta })))) return;
      const files = where === "same" ? null : other.trim() || null;
      if (mode === "edit" && (files ?? s.repo) !== tool.source!.files_repo) {
        opened(await api.toolSetFilesRepo(files));
        toast(t("sourceTool.source.filesSaved", { repo: tool.source!.files_repo }));
      }
      onclose();
    } catch (e) { error = String(e); }
    finally { busy = false; }
  }
</script>

{#snippet form()}
  <Field label={t("sourceTool.source.name")} hint={t("sourceTool.source.nameHint")}><input bind:value={name} /></Field>
  <Field label={t("sourceTool.source.description")}><input bind:value={description} /></Field>
  <Field label={t("sourceTool.source.homepage")}><input bind:value={homepage} placeholder="https://" spellcheck="false" /></Field>
  <Field label={t("sourceTool.source.color")} hint={t("sourceTool.source.colorHint")}><ColorPalette bind:value={color} /></Field>
  {#if mode === "edit"}
    <div class="files">
      <b>{t("sourceTool.source.filesTitle")}</b>
      <p class="st-note">{t("sourceTool.source.filesIntro")}</p>
      <Choice bind:value={where} label={t("sourceTool.source.filesTitle")} options={[{ value: "same", label: t("sourceTool.source.filesSame") }, { value: "other", label: t("sourceTool.source.filesOther") }]} />
      {#if where === "other"}
        <Field label={t("sourceTool.source.filesRepo")} hint={t("sourceTool.source.filesRepoHint")}>
          <input bind:value={other} list="tool-repo-list" placeholder="owner/mod-files" spellcheck="false" />
        </Field>
        <datalist id="tool-repo-list">{#each repos as r}<option value={r.full_name}></option>{/each}</datalist>
      {/if}
    </div>
  {/if}
  {#if tool.blocked[""]?.length}<ProblemList problems={tool.blocked[""]} />{/if}
  {#if error}<p class="st-error">{error}</p>{/if}
{/snippet}

{#if inline}
  <form class="inline" onsubmit={(e) => { e.preventDefault(); submit(); }}>
    {@render form()}
    <div class="actions"><m3e-button variant="filled" disabled={busy || !name.trim()} onclick={submit}>{busy ? t("sourceTool.saving") : t("sourceTool.setup.button")}</m3e-button></div>
  </form>
{:else}
  <Modal title={t("sourceTool.source.title")} {onclose} onsubmit={submit} {busy} width={600}>
    {@render form()}
    {#snippet actions()}
      <m3e-button variant="text" onclick={onclose}>{t("common.cancel")}</m3e-button>
      <m3e-button variant="filled" disabled={busy || !name.trim()} onclick={submit}>{busy ? t("sourceTool.saving") : t("common.save")}</m3e-button>
    {/snippet}
  </Modal>
{/if}

<style>
  .inline { display: flex; flex-direction: column; gap: 14px; }
  .actions { display: flex; justify-content: flex-end; }
  .files { display: flex; flex-direction: column; gap: 10px; padding-top: 6px; }
</style>
