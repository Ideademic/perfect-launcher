<script lang="ts">
  // A new repository set up as a source: owner (you or an organization), name, public or private,
  // and the source's name, description and color.
  import { onMount } from "svelte";
  import { api } from "../lib/api";
  import { t } from "../lib/i18n/index.svelte";
  import Field from "../components/Field.svelte";
  import Modal from "../components/Modal.svelte";
  import Choice from "../components/Choice.svelte";
  import ColorPalette from "./ColorPalette.svelte";
  import { opened, tool, toast } from "./store.svelte";
  import { slugify } from "./slug";

  let { onclose }: { onclose: () => void } = $props();
  let owner = $state(tool.account?.login ?? "");
  let orgs = $state<string[]>([]);
  let name = $state(""), repoName = $state(""), description = $state("");
  let repoTouched = $state(false);
  let visibility = $state<"private" | "public">("private");
  let color = $state<string | null>(null);
  let busy = $state(false);
  let error = $state<string | null>(null);
  onMount(async () => { orgs = await api.toolOrgs().catch(() => []); });
  $effect(() => { if (!repoTouched) repoName = slugify(name) || ""; });

  async function create() {
    if (!name.trim() || !repoName.trim() || busy) return;
    busy = true; error = null;
    try {
      const s = await api.toolCreateRepo(owner === tool.account?.login ? null : owner, repoName.trim(), visibility === "private",
        { format: 1, name: name.trim(), description: description.trim(), color, homepage: null });
      opened(s);
      toast(t("sourceTool.repos.created", { repo: s.repo }));
      onclose();
    } catch (e) { error = String(e); }
    finally { busy = false; }
  }
</script>

<Modal title={t("sourceTool.repos.newTitle")} {onclose} onsubmit={create} {busy} width={560}>
  <Field label={t("sourceTool.source.name")} hint={t("sourceTool.source.nameHint")}><input bind:value={name} placeholder="Friends' Mods" /></Field>
  <Field label={t("sourceTool.source.description")}><input bind:value={description} /></Field>
  <div class="st-two">
    <Field label={t("sourceTool.repos.owner")}>
      <select bind:value={owner}>
        <option value={tool.account?.login ?? ""}>{tool.account?.login}</option>
        {#each orgs as o}<option value={o}>{o}</option>{/each}
      </select>
    </Field>
    <Field label={t("sourceTool.repos.repoName")}><input bind:value={repoName} oninput={() => (repoTouched = true)} spellcheck="false" /></Field>
  </div>
  <Choice bind:value={visibility} label={t("sourceTool.repos.visibility")} options={[{ value: "private", label: t("sourceTool.private") }, { value: "public", label: t("sourceTool.public") }]} />
  <p class="st-note">{visibility === "private" ? t("sourceTool.repos.privateNote") : t("sourceTool.repos.publicNote")}</p>
  <Field label={t("sourceTool.source.color")}><ColorPalette bind:value={color} /></Field>
  <p class="st-note">{t("sourceTool.repos.adminNote")}</p>
  {#if error}<p class="st-error">{error}</p>{/if}
  {#snippet actions()}
    <m3e-button variant="text" onclick={onclose}>{t("common.cancel")}</m3e-button>
    <m3e-button variant="filled" disabled={busy || !name.trim() || !repoName.trim()} onclick={create}>{busy ? t("sourceTool.repos.creating") : t("sourceTool.repos.create")}</m3e-button>
  {/snippet}
</Modal>
