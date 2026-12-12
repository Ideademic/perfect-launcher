<script lang="ts">
  // An open source: its projects on the left (dots for unsaved changes), the selected project (or a new one) on the
  // right, and the source's tools in the top bar (unsaved changes, preview in Browse, check, preview as a friend,
  // share, history, details).
  import { api, kindIcon, openUrl, type SourceProblem } from "../lib/api";
  import { t } from "../lib/i18n/index.svelte";
  import { ON_PALETTE, PALETTE } from "../lib/sourceLook";
  import Modal from "../components/Modal.svelte";
  import AccountChip from "./AccountChip.svelte";
  import ProjectEditor from "./ProjectEditor.svelte";
  import SourceDialog from "./SourceDialog.svelte";
  import HistoryDialog from "./HistoryDialog.svelte";
  import PreviewDialog from "./PreviewDialog.svelte";
  import ShareDialog from "./ShareDialog.svelte";
  import ProblemList from "./ProblemList.svelte";
  import TokenHelp from "./TokenHelp.svelte";
  import ChangesPanel from "./ChangesPanel.svelte";
  import { project, projectState, reload, tool, toast } from "./store.svelte";
  // Browse's preview (with the launcher's result cards, project page and versions list) loads when opened.
  const loadBrowsePreview = () => import("./BrowsePreview.svelte");

  let dialog = $state<null | "details" | "history" | "preview" | "share" | "help" | "browse">(null);
  let checking = $state(false);
  const s = $derived(tool.source!);
  const meta = $derived(s.draft.meta);
  const selected = $derived(tool.selected === "new" ? null : project(tool.selected));

  async function check() {
    checking = true;
    try { tool.checked = await api.toolCheck(); if (!tool.checked.length) toast(t("sourceTool.check.clean")); } catch (e) { toast(String(e), true); }
    finally { checking = false; }
  }
  const typeLabel = (type: string) => (["mod", "modpack", "resourcepack", "shader", "datapack"].includes(type) ? t(`kind.${type as "mod"}`) : type);
  const errors = (ps: SourceProblem[]) => ps.filter((p) => p.level === "error").length;
  const changeCount = $derived(s.changes.length);
  /** Projects deleted in the unsaved changes (they're gone from the draft). */
  const deleted = $derived(s.changes.filter((c) => c.kind === "delete_project" && !c.conflict));
  const conflicted = (id: string) => s.changes.some((c) => c.project === id && c.conflict);
  const problemsOf = (id: string) => (tool.checked ?? []).filter((p) => p.file.startsWith(`projects/${id}.json`) || p.file.startsWith(`projects/${id}/`) || p.message.startsWith(`${id}:`));
  // Dropped files with no project open start a new project.
  $effect(() => { if (tool.dropped && tool.selected === null) tool.selected = "new"; });
</script>

<header>
  <div class="who">
    <span class="chip" style:background={PALETTE[meta.color ?? ""] ?? PALETTE.slate} style:color={ON_PALETTE}>{meta.name || s.repo}</span>
    <button class="repo" onclick={() => openUrl(s.page)} title={t("sourceTool.editor.openOnGithub")}>
      <m3e-icon variant="rounded" name={s.private ? "lock" : "public"}></m3e-icon>{s.repo}<span class="branch">· {s.branch}{s.head ? ` · ${s.head.slice(0, 7)}` : ""}</span>
    </button>
  </div>
  <div class="actions">
    {#if s.draft.initialized}
      <m3e-button variant={changeCount ? "filled" : "tonal"} size="small" onclick={() => (tool.changesOpen = true)}>
        <m3e-icon variant="rounded" slot="icon" name={s.conflicts ? "sync_problem" : "pending_actions"}></m3e-icon>{t("sourceTool.changes.title")}{#if changeCount}<span class="count" class:bad={s.conflicts > 0}>{changeCount}</span>{/if}
      </m3e-button>
      <m3e-button variant="outlined" size="small" onclick={() => (dialog = "browse")}><m3e-icon variant="rounded" slot="icon" name="travel_explore"></m3e-icon>{t("sourceTool.browsePreview.button")}</m3e-button>
      <m3e-button variant="outlined" size="small" disabled={checking} onclick={check}><m3e-icon variant="rounded" slot="icon" name="fact_check"></m3e-icon>{t("sourceTool.editor.check")}</m3e-button>
      <m3e-button variant="outlined" size="small" title={t("sourceTool.changes.previewPublished")} onclick={() => (dialog = "preview")}><m3e-icon variant="rounded" slot="icon" name="visibility"></m3e-icon>{t("sourceTool.editor.preview")}</m3e-button>
      <m3e-button variant="tonal" size="small" onclick={() => (dialog = "share")}><m3e-icon variant="rounded" slot="icon" name="share"></m3e-icon>{t("sourceTool.editor.share")}</m3e-button>
    {/if}
    <m3e-icon-button aria-label={t("sourceTool.editor.more")}>
      <m3e-menu-trigger for="tool-more-menu"><m3e-icon variant="rounded" name="more_vert"></m3e-icon></m3e-menu-trigger>
    </m3e-icon-button>
    <AccountChip />
  </div>
</header>
<m3e-menu id="tool-more-menu">
  {#if s.draft.initialized}<m3e-menu-item onclick={() => (dialog = "details")}><m3e-icon variant="rounded" slot="icon" name="tune"></m3e-icon>{t("sourceTool.editor.details")}</m3e-menu-item>{/if}
  <m3e-menu-item onclick={() => (dialog = "history")}><m3e-icon variant="rounded" slot="icon" name="history"></m3e-icon>{t("sourceTool.editor.history")}</m3e-menu-item>
  <m3e-menu-item onclick={reload}><m3e-icon variant="rounded" slot="icon" name="refresh"></m3e-icon>{t("sourceTool.editor.reload")}</m3e-menu-item>
  <m3e-menu-item onclick={() => (dialog = "help")}><m3e-icon variant="rounded" slot="icon" name="help"></m3e-icon>{t("sourceTool.editor.tokenHelp")}</m3e-menu-item>
  <m3e-menu-item onclick={() => openUrl("https://github.com/LazerThings/perfect-launcher/blob/main/SOURCES.md")}><m3e-icon variant="rounded" slot="icon" name="description"></m3e-icon>{t("sourceTool.editor.format")}</m3e-menu-item>
  <m3e-menu-item onclick={() => { tool.source = null; tool.selected = null; }}><m3e-icon variant="rounded" slot="icon" name="folder_open"></m3e-icon>{t("sourceTool.editor.switchRepo")}</m3e-menu-item>
</m3e-menu>

{#if tool.changed}
  <div class="banner">
    <m3e-icon variant="rounded" name="sync_problem"></m3e-icon>
    <span>{t("sourceTool.changedOnGithub")}</span>
    <m3e-button variant="filled" size="small" onclick={reload}>{t("sourceTool.editor.reload")}</m3e-button>
  </div>
{/if}
{#if s.conflicts}
  <div class="banner bad">
    <m3e-icon variant="rounded" name="sync_problem"></m3e-icon>
    <span>{t("sourceTool.changes.conflictsNote", { count: s.conflicts })}</span>
    <m3e-button variant="filled" size="small" onclick={() => (tool.changesOpen = true)}>{t("sourceTool.changes.review")}</m3e-button>
  </div>
{/if}

{#if !s.draft.initialized}
  <div class="setup">
    <section>
      <h3>{t("sourceTool.setup.title")}</h3>
      <p class="st-note">{t("sourceTool.setup.intro", { repo: s.repo })}</p>
      <SourceDialog mode="init" inline />
    </section>
  </div>
{:else}
  {#if tool.checked?.length || s.problems.length}
    <div class="checked">
      <div class="checked-head">
        <b>{t("sourceTool.check.title", { count: (tool.checked ?? s.problems).length })}</b>
        {#if tool.checked}<m3e-icon-button aria-label={t("common.dismiss")} onclick={() => (tool.checked = null)}><m3e-icon variant="rounded" name="close"></m3e-icon></m3e-icon-button>{/if}
      </div>
      <ProblemList problems={tool.checked ?? s.problems} />
    </div>
  {/if}
  {#if tool.blocked[""]?.length}<div class="checked"><ProblemList problems={tool.blocked[""]} /></div>{/if}
  <div class="body">
    <aside>
      <m3e-button variant="filled" class="add" onclick={() => (tool.selected = "new")}><m3e-icon variant="rounded" slot="icon" name="add"></m3e-icon>{t("sourceTool.editor.addProject")}</m3e-button>
      <ul>
        {#each s.draft.projects as p (p.project.id)}
          {@const n = errors(problemsOf(p.project.id))}
          {@const pstate = projectState(p.project.id)}
          <li><button class="item" class:on={tool.selected === p.project.id} onclick={() => (tool.selected = p.project.id)}>
            {#if p.icon}<img src={p.icon} alt="" />{:else}<span class="ph"><m3e-icon variant="rounded" name={p.broken ? "error" : kindIcon(p.project.project_type)}></m3e-icon></span>{/if}
            <span class="text">
              <span class="name">{p.project.title || p.project.id}</span>
              <span class="sub">{p.broken ? t("sourceTool.editor.broken") : `${typeLabel(p.project.project_type)} · ${t("sourceTool.editor.versionCount", { count: p.versions.length })}`}</span>
            </span>
            {#if n}<m3e-icon variant="rounded" name="error" class="bad" title={t("sourceTool.check.title", { count: n })}></m3e-icon>{/if}
            {#if conflicted(p.project.id)}<m3e-icon variant="rounded" name="sync_problem" class="bad" title={t("sourceTool.changes.conflict")}></m3e-icon>
            {:else if pstate}<span class="dot {pstate}" title={t(`sourceTool.changes.state.${pstate}`)}><span class="sr">{t(`sourceTool.changes.state.${pstate}`)}</span></span>{/if}
          </button></li>
        {:else}
          {#if !deleted.length}<li class="st-note empty">{t("sourceTool.editor.noProjects")}</li>{/if}
        {/each}
        {#each deleted as c (c.id)}
          <li class="gone"><span class="ph"><m3e-icon variant="rounded" name="delete"></m3e-icon></span><span class="text"><span class="name">{c.message}</span>
            <span class="sub">{t("sourceTool.changes.state.deleted")}</span></span><span class="dot deleted"></span></li>
        {/each}
      </ul>
    </aside>
    <main>
      {#if tool.selected === "new" || selected}
        <!-- Fresh after every change to the draft (staged, discarded, resolved), so the form shows what's there. -->
        {#key `${tool.selected}:${tool.revision}`}<ProjectEditor dp={selected} problems={selected ? problemsOf(selected.project.id) : []} />{/key}
      {:else}
        <div class="nothing">
          <m3e-icon variant="rounded" name="inventory_2"></m3e-icon>
          <p class="st-note">{s.draft.projects.length ? t("sourceTool.editor.pick") : t("sourceTool.editor.startHere")}</p>
        </div>
      {/if}
    </main>
  </div>
{/if}

{#if dialog === "details"}<SourceDialog mode="edit" onclose={() => (dialog = null)} />{/if}
{#if dialog === "history"}<HistoryDialog onclose={() => (dialog = null)} />{/if}
{#if dialog === "preview"}<PreviewDialog onclose={() => (dialog = null)} />{/if}
{#if dialog === "share"}<ShareDialog onclose={() => (dialog = null)} />{/if}
{#if dialog === "browse"}
  {#await loadBrowsePreview() then { default: BrowsePreview }}<BrowsePreview onclose={() => (dialog = null)} />{/await}
{/if}
{#if tool.changesOpen}<ChangesPanel onclose={() => (tool.changesOpen = false)} />{/if}
{#if dialog === "help"}
  <Modal title={t("sourceTool.editor.tokenHelp")} onclose={() => (dialog = null)} width={620}>
    <TokenHelp repo={s.repo} filesRepo={s.files_repo} />
    {#snippet actions()}<m3e-button variant="text" onclick={() => (dialog = null)}>{t("common.close")}</m3e-button>{/snippet}
  </Modal>
{/if}

<style>
  header { display: flex; align-items: center; justify-content: space-between; gap: 12px; padding: 12px 16px 12px 24px; flex-wrap: wrap; border-bottom: 1px solid var(--md-sys-color-outline-variant); }
  .who { display: flex; align-items: center; gap: 10px; min-width: 0; flex-wrap: wrap; }
  .chip { padding: 4px 12px; border-radius: 10px; font-weight: 600; font-size: 15px; white-space: nowrap; max-width: 260px; overflow: hidden; text-overflow: ellipsis; }
  .repo { display: flex; align-items: center; gap: 6px; border: 0; background: none; font: inherit; font-size: 14px; color: var(--md-sys-color-on-surface-variant); cursor: pointer; padding: 4px; --m3e-icon-size: 18px; }
  .repo:hover { color: var(--md-sys-color-primary); }
  .branch { opacity: .8; font-size: 13px; }
  .actions { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; justify-content: flex-end; }
  .banner { display: flex; align-items: center; gap: 12px; padding: 10px 24px; background: var(--md-sys-color-tertiary-container); color: var(--md-sys-color-on-tertiary-container); font-size: 14px; }
  .banner span { flex: 1; }
  .banner.bad { background: var(--md-sys-color-error-container); color: var(--md-sys-color-on-error-container); }
  .count { display: inline-grid; place-items: center; min-width: 20px; height: 20px; padding: 0 6px; margin-left: 6px; border-radius: 10px; font-size: 12px;
    background: var(--md-sys-color-on-primary); color: var(--md-sys-color-primary); }
  .count.bad { background: var(--md-sys-color-error); color: var(--md-sys-color-on-error); }
  .dot { width: 10px; height: 10px; border-radius: 5px; flex: none; background: var(--md-sys-color-primary); }
  .dot.new { background: var(--md-sys-color-tertiary); }
  .dot.deleted { background: var(--md-sys-color-outline); }
  .sr { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); white-space: nowrap; }
  .gone { display: flex; align-items: center; gap: 10px; padding: 8px 10px; border-radius: 16px; opacity: .7; }
  .gone .name { text-decoration: line-through; }
  .setup { overflow: auto; padding: 24px; display: flex; justify-content: center; }
  .setup section { width: min(620px, 100%); display: flex; flex-direction: column; gap: 14px; padding: 24px; border-radius: 28px; background: var(--md-sys-color-surface-container-low); }
  h3 { margin: 0; font-size: 18px; font-weight: 600; color: var(--md-sys-color-primary); }
  .checked { margin: 12px 16px 0; padding: 12px 16px; border-radius: 20px; background: var(--md-sys-color-surface-container-low); max-height: 220px; overflow: auto; flex: none; }
  .checked-head { display: flex; align-items: center; justify-content: space-between; font-size: 14px; }
  .body { flex: 1; min-height: 0; display: grid; grid-template-columns: minmax(220px, 280px) 1fr; }
  aside { border-right: 1px solid var(--md-sys-color-outline-variant); padding: 16px 12px; overflow: auto; display: flex; flex-direction: column; gap: 12px; }
  ul { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 2px; }
  .item { width: 100%; display: flex; align-items: center; gap: 10px; padding: 8px 10px; border: 0; border-radius: 16px; background: none; color: inherit; font: inherit; cursor: pointer; text-align: left; }
  .item:hover { background: var(--md-sys-color-surface-container); }
  .item.on { background: var(--md-sys-color-secondary-container); color: var(--md-sys-color-on-secondary-container); }
  .item img, .ph { width: 40px; height: 40px; border-radius: 12px; flex: none; object-fit: cover; image-rendering: pixelated; }
  .ph { display: grid; place-items: center; background: var(--md-sys-color-surface-container-highest); }
  .text { flex: 1; min-width: 0; display: flex; flex-direction: column; }
  .name { font-weight: 500; font-size: 14px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .sub { font-size: 12px; opacity: .8; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .bad { color: var(--md-sys-color-error); --m3e-icon-size: 20px; }
  .empty { padding: 8px; }
  main { overflow: auto; min-width: 0; }
  .nothing { height: 100%; display: grid; place-content: center; justify-items: center; gap: 8px; text-align: center; padding: 24px; --m3e-icon-size: 48px; color: var(--md-sys-color-on-surface-variant); }
</style>
