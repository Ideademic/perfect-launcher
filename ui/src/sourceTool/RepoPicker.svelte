<script lang="ts">
  // Pick the repository to work on: recent ones, ones the token can write to, one typed by name,
  // or a new one.
  import { onMount } from "svelte";
  import { api, type GhRepo, type ToolDraftSummary, type ToolRecent } from "../lib/api";
  import { formatAgo, t } from "../lib/i18n/index.svelte";
  import AccountChip from "./AccountChip.svelte";
  import CreateRepoDialog from "./CreateRepoDialog.svelte";
  import { opened, tool, toast } from "./store.svelte";

  let repos = $state<GhRepo[] | null>(null);
  let recent = $state<ToolRecent[]>([]);
  /** Branches with unsaved changes on this computer. */
  let drafts = $state<ToolDraftSummary[]>([]);
  let filter = $state("");
  let typed = $state("");
  let opening = $state<string | null>(null);
  let creating = $state(false);
  let error = $state<string | null>(null);

  onMount(async () => {
    recent = await api.toolRecent().catch(() => []);
    drafts = await api.toolDrafts().catch(() => []);
    try { repos = await api.toolRepos(); } catch (e) { error = String(e); repos = []; }
  });

  async function open(repo: string, filesRepo: string | null = null, branch: string | null = null) {
    if (!repo.trim() || opening) return;
    opening = repo; error = null;
    try { opened(await api.toolOpen(repo.trim(), branch, filesRepo)); } catch (e) { error = String(e); toast(String(e), true); }
    finally { opening = null; }
  }
  /** Unsaved changes of a repository (one branch, or all of them). */
  const unsaved = (repo: string, branch: string | null = null) =>
    drafts.filter((d) => d.repo.toLowerCase() === repo.toLowerCase() && (branch === null || d.branch === branch)).reduce((n, d) => n + d.changes, 0);
  const shown = $derived((repos ?? []).filter((r) => r.full_name.toLowerCase().includes(filter.trim().toLowerCase())));
</script>

<header>
  <div class="title">
    <m3e-icon variant="rounded" name="deployed_code"></m3e-icon>
    <m3e-heading variant="headline" size="small" emphasized>Perfect Source Tool</m3e-heading>
  </div>
  <AccountChip />
</header>

<div class="page">
  <section class="hero">
    <div>
      <h3>{t("sourceTool.repos.title")}</h3>
      <p class="st-note">{t("sourceTool.repos.intro")}</p>
    </div>
    <m3e-button variant="filled" onclick={() => (creating = true)}><m3e-icon variant="rounded" slot="icon" name="add"></m3e-icon>{t("sourceTool.repos.new")}</m3e-button>
  </section>

  {#if error}<p class="st-error">{error}</p>{/if}

  {#if recent.length}
    <section>
      <h3>{t("sourceTool.repos.recent")}</h3>
      <ul>
        {#each recent as r (r.repo)}
          <li><button class="repo" disabled={!!opening} onclick={() => open(r.repo, r.files_repo, r.branch)}>
            <m3e-icon variant="rounded" name="history"></m3e-icon>
            <span class="name">{r.repo}</span>
            {#if r.files_repo && r.files_repo !== r.repo}<span class="sub">{t("sourceTool.repos.filesIn", { repo: r.files_repo })}</span>{:else}<span class="sub"></span>{/if}
            {#if unsaved(r.repo, r.branch)}<span class="unsaved">{t("sourceTool.changes.count", { count: unsaved(r.repo, r.branch) })}</span>{/if}
            {#if opening === r.repo}<m3e-loading-indicator class="small"></m3e-loading-indicator>{/if}
          </button></li>
        {/each}
      </ul>
    </section>
  {/if}

  <section>
    <h3>{t("sourceTool.repos.openByName")}</h3>
    <form class="row" onsubmit={(e) => { e.preventDefault(); open(typed); }}>
      <input bind:value={typed} placeholder="owner/repository" spellcheck="false" autocomplete="off" aria-label={t("sourceTool.repos.openByName")} />
      <m3e-button variant="tonal" disabled={!typed.trim() || !!opening} onclick={() => open(typed)}>{t("sourceTool.repos.open")}</m3e-button>
    </form>
  </section>

  <section>
    <div class="head">
      <h3>{t("sourceTool.repos.writable")}</h3>
      <input class="filter" bind:value={filter} placeholder={t("sourceTool.repos.filter")} aria-label={t("sourceTool.repos.filter")} />
    </div>
    {#if repos === null}
      <m3e-loading-indicator></m3e-loading-indicator>
    {:else if !shown.length}
      <p class="st-note">{filter ? t("sourceTool.repos.noMatch") : t("sourceTool.repos.none")}</p>
    {:else}
      <ul>
        {#each shown as r (r.full_name)}
          <li><button class="repo" disabled={!!opening} onclick={() => open(r.full_name)}>
            <m3e-icon variant="rounded" name={r.private ? "lock" : "public"} title={r.private ? t("sourceTool.private") : t("sourceTool.public")}></m3e-icon>
            <span class="name">{r.full_name}</span>
            <span class="sub">{r.description ?? ""}</span>
            {#if unsaved(r.full_name)}<span class="unsaved">{t("sourceTool.changes.count", { count: unsaved(r.full_name) })}</span>{/if}
            {#if r.pushed_at}<span class="when">{formatAgo(r.pushed_at)}</span>{/if}
            {#if opening === r.full_name}<m3e-loading-indicator class="small"></m3e-loading-indicator>{/if}
          </button></li>
        {/each}
      </ul>
    {/if}
  </section>
</div>

{#if creating}<CreateRepoDialog onclose={() => (creating = false)} />{/if}

<style>
  header { display: flex; align-items: center; justify-content: space-between; gap: 12px; padding: 16px 24px; }
  .title { display: flex; align-items: center; gap: 10px; color: var(--md-sys-color-primary); --m3e-icon-size: 28px; }
  .page { overflow: auto; padding: 0 24px 40px; display: flex; flex-direction: column; gap: 16px; align-items: stretch; max-width: 860px; width: 100%; margin: 0 auto; }
  section { display: flex; flex-direction: column; gap: 12px; padding: 20px; border-radius: 28px; background: var(--md-sys-color-surface-container-low); }
  .hero { flex-direction: row; align-items: center; justify-content: space-between; flex-wrap: wrap; background: var(--md-sys-color-primary-container); color: var(--md-sys-color-on-primary-container); }
  .hero .st-note { color: inherit; opacity: .9; max-width: 520px; }
  h3 { margin: 0 0 4px; font-size: 16px; font-weight: 600; color: var(--md-sys-color-primary); }
  .hero h3 { color: inherit; }
  .head { display: flex; align-items: center; justify-content: space-between; gap: 12px; flex-wrap: wrap; }
  ul { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 4px; }
  .repo {
    width: 100%; display: flex; align-items: center; gap: 12px; padding: 10px 14px; border: 0; border-radius: 16px; cursor: pointer; text-align: left; font: inherit; min-height: 48px;
    background: var(--md-sys-color-surface-container); color: inherit; transition: border-radius 300ms cubic-bezier(.2,1.4,.4,1);
  }
  .repo:hover:not(:disabled) { border-radius: 24px; background: var(--md-sys-color-surface-container-high); }
  .repo:disabled { cursor: default; opacity: .7; }
  .name { font-weight: 500; white-space: nowrap; }
  .sub { flex: 1; min-width: 0; font-size: 13px; color: var(--md-sys-color-on-surface-variant); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .unsaved { font-size: 12px; font-weight: 600; padding: 2px 10px; border-radius: 10px; white-space: nowrap; flex: none;
    background: var(--md-sys-color-tertiary-container); color: var(--md-sys-color-on-tertiary-container); }
  .when { font-size: 12px; color: var(--md-sys-color-on-surface-variant); white-space: nowrap; }
  .small { --m3e-loading-indicator-size: 24px; }
  .row { display: flex; gap: 8px; align-items: center; }
  input { font: inherit; font-size: 15px; height: 44px; padding: 0 14px; border-radius: 14px; border: 2px solid transparent; outline: 0; background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface); flex: 1; min-width: 0; }
  input:focus { border-color: var(--md-sys-color-primary); }
  .filter { flex: 0 1 260px; height: 38px; font-size: 14px; }
</style>
