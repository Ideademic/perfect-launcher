<script lang="ts">
  // One project: its details (projects/<id>.json) and its versions. `dp` null is a new project. Edits go to the
  // unsaved changes (Changes in the top bar saves them to GitHub).
  import { api, kindIcon, openUrl, pickVersionFiles, type DraftProject, type ProjectDoc, type SourceProblem, type VersionDoc } from "../lib/api";
  import { formatDate, t } from "../lib/i18n/index.svelte";
  import Field from "../components/Field.svelte";
  import Modal from "../components/Modal.svelte";
  import Choice from "../components/Choice.svelte";
  import ProblemList from "./ProblemList.svelte";
  import VersionDialog from "./VersionDialog.svelte";
  import { linkClicks, renderRich } from "../lib/richText";
  import { slugify } from "./slug";
  import { projectState, releaseLink, stage, tool, toast } from "./store.svelte";

  let { dp, problems = [] }: { dp: DraftProject | null; problems?: SourceProblem[] } = $props();
  const blank = (): ProjectDoc => ({ id: "", slug: "", title: "", description: "", body: "", project_type: "mod", categories: [], loaders: [], game_versions: [],
    icon_url: null, downloads: 0, author: tool.account?.login ?? "", source_url: null, wiki_url: null, issues_url: null, discord_url: null,
    client_side: null, server_side: null, license: null, published: "", updated: "" });
  // The editor is keyed by project, so reading `dp` once is right.
  // svelte-ignore state_referenced_locally
  const start = dp;
  let p = $state<ProjectDoc>(start ? structuredClone($state.snapshot(start.project) as ProjectDoc) : blank());
  let slugTouched = $state(!!start);
  let icon = $state<{ png: string; url: string } | "remove" | null>(null);
  let bodyTab = $state<"write" | "preview">("write");
  let category = $state("");
  let license = $state(p.license?.id ?? "");
  let licenseUrl = $state(p.license?.url ?? "");
  const current = () => JSON.stringify({ ...$state.snapshot(p), license: licenseDoc() });
  const original = current();
  let versionDialog = $state<{ version: VersionDoc | null; paths: string[] } | null>(null);
  let deleting = $state<{ kind: "project" } | { kind: "version"; v: VersionDoc } | null>(null);
  let alsoAssets = $state(true);
  let fileInput: HTMLInputElement;
  /** Files dropped or picked for a new project: added as its first version once it's saved. */
  let firstFiles = $state<string[]>([]);

  const isNew = $derived(!dp);
  $effect(() => { if (!slugTouched) p.slug = slugify(p.title); });
  const dirty = $derived(isNew || icon !== null || current() !== original);
  const shownIcon = $derived(icon === "remove" ? null : icon?.url ?? dp?.icon ?? null);
  const types = ["mod", "modpack", "resourcepack", "shader", "datapack"] as const;
  const sides = ["required", "optional", "unsupported"] as const;

  function licenseDoc() {
    const id = license.trim(), url = licenseUrl.trim();
    return id || url ? { id, name: p.license?.name ?? "", url: url || null } : null;
  }

  // Files dropped on the window: a version of this project, or the start of a new one.
  $effect(() => {
    const d = tool.dropped;
    if (!d) return;
    tool.dropped = null;
    if (dp) versionDialog = { version: null, paths: d };
    else fromFiles(d);
  });
  async function fromFiles(paths: string[]) {
    if (!paths.length) return;
    try {
      const [f] = await api.toolInspectFiles(paths.slice(0, 1));
      if (!p.title.trim() && f.name) p.title = f.name;
      if (f.mod_id && !slugTouched) { p.slug = slugify(f.mod_id); slugTouched = true; }
      if (f.project_type) p.project_type = f.project_type;
      if (f.platform === "horizon") p.platform = "horizon";
      if (!p.description.trim() && f.description) p.description = f.description.split("\n")[0].slice(0, 200);
      if (f.icon && !icon) {
        const png = await toPng(f.icon).catch(() => null);
        if (png) icon = png;
      }
      firstFiles = paths;
      toast(t("sourceTool.project.filledFromFile", { file: f.filename }));
    } catch (e) { toast(String(e), true); }
  }

  async function toPng(src: string): Promise<{ png: string; url: string }> {
    const img = new Image();
    img.src = src;
    await img.decode();
    const scale = Math.min(1, 256 / Math.max(img.naturalWidth, img.naturalHeight));
    const c = document.createElement("canvas");
    c.width = Math.max(1, Math.round(img.naturalWidth * scale)); c.height = Math.max(1, Math.round(img.naturalHeight * scale));
    const ctx = c.getContext("2d")!;
    ctx.imageSmoothingEnabled = scale < 1 && img.naturalWidth > 64;
    ctx.drawImage(img, 0, 0, c.width, c.height);
    const url = c.toDataURL("image/png");
    return { png: url.split(",")[1], url };
  }
  async function chooseIcon() {
    const f = fileInput.files?.[0];
    fileInput.value = "";
    if (!f) return;
    const url = URL.createObjectURL(f);
    try { icon = await toPng(url); } catch { toast(t("sourceTool.project.iconUnreadable"), true); } finally { URL.revokeObjectURL(url); }
  }
  function addCategory() {
    for (const c of category.split(",").map((x) => x.trim().toLowerCase()).filter(Boolean)) if (!p.categories.includes(c)) p.categories.push(c);
    category = "";
  }

  async function submit() {
    if (!p.title.trim()) { toast(t("sourceTool.project.needTitle"), true); return; }
    const project = { ...$state.snapshot(p), license: licenseDoc() } as ProjectDoc;
    const files = isNew ? firstFiles : [];
    const r = await stage({ kind: "project", project, is_new: isNew }, icon && icon !== "remove" ? icon.png : null, icon === "remove");
    if (!r) return;
    icon = null;
    tool.selected = r.project;
    if (files.length) tool.dropped = files;
  }

  const assetUrls = (vs: VersionDoc[]) => {
    const mine = [tool.source!.repo.toLowerCase(), tool.source!.files_repo.toLowerCase()];
    const used = new Set(tool.source!.draft.projects.flatMap((x) => x.versions.filter((v) => !vs.some((d) => d.id === v.id && x.project.id === dp?.project.id)).flatMap((v) => v.files.map((f) => f.url))));
    return vs.flatMap((v) => v.files.map((f) => f.url)).filter((u) => { const l = releaseLink(u); return l && mine.includes(l.repo.toLowerCase()) && !used.has(u); });
  };
  async function confirmDelete() {
    if (!deleting || !dp) return;
    const what = deleting;
    // Release files are deleted once the deletion is saved (files only unsaved changes used go at once).
    const urls = alsoAssets ? assetUrls(what.kind === "project" ? dp.versions : [what.v]) : [];
    const r = await stage(what.kind === "project" ? { kind: "delete_project", id: dp.project.id } : { kind: "delete_version", project_id: dp.project.id, version_id: what.v.id }, null, false, [], urls);
    deleting = null;
    if (!r) return;
    if (what.kind === "project") tool.selected = tool.source!.draft.projects[0]?.project.id ?? null;
    if (r.deleted) toast(t("sourceTool.project.assetsDeleted", { count: r.deleted }));
  }
  function mcSummary(v: string[]) {
    if (!v.length) return t("sourceTool.version.anyMinecraft");
    return v.length > 3 ? `${v[0]} – ${v[v.length - 1]} (${v.length})` : v.join(", ");
  }
  // The description as Browse shows it (the launcher's own renderer and sanitizer).
  const linkClick = linkClicks(openUrl);
  const unsavedState = $derived(dp ? projectState(dp.project.id) : null);
  const typeLabel = (k: string) => t(`kind.${k as "mod"}`);
</script>

<div class="page">
  <div class="top">
    <button class="icon" onclick={() => fileInput.click()} title={t("sourceTool.project.chooseIcon")} disabled={!!dp?.broken}>
      {#if shownIcon}<img src={shownIcon} alt="" />{:else}<m3e-icon variant="rounded" name={kindIcon(p.project_type)}></m3e-icon>{/if}
      <span class="edit"><m3e-icon variant="rounded" name="edit"></m3e-icon></span>
    </button>
    <input type="file" accept="image/png,image/jpeg,image/gif,image/webp" hidden bind:this={fileInput} onchange={chooseIcon} />
    <div class="head">
      <m3e-heading variant="headline" size="small">{isNew ? t("sourceTool.project.newTitle") : p.title || p.id}</m3e-heading>
      {#if dp}<span class="st-note">{t("sourceTool.project.idLine", { id: dp.project.id })}{dp.date_modified ? ` · ${t("sourceTool.project.updated", { date: formatDate(dp.date_modified) })}` : ""}{#if unsavedState} · <b>{t(`sourceTool.changes.unsaved.${unsavedState}`)}</b>{/if}</span>{/if}
      <div class="row">
        {#if shownIcon}<button class="st-link" onclick={() => (icon = "remove")}>{t("sourceTool.project.removeIcon")}</button>{/if}
        {#if isNew}<button class="st-link" onclick={async () => fromFiles(await pickVersionFiles())}>{t("sourceTool.project.fromFile")}</button>{/if}
      </div>
    </div>
    <div class="buttons">
      {#if dp}<m3e-button variant="text" onclick={() => { alsoAssets = true; deleting = { kind: "project" }; }}><m3e-icon variant="rounded" slot="icon" name="delete"></m3e-icon>{t("sourceTool.project.delete")}</m3e-button>{/if}
      {#if !dp?.broken}<m3e-button variant="filled" disabled={!dirty || tool.saving} onclick={submit}>{tool.saving ? t("sourceTool.saving") : isNew ? t("sourceTool.project.create") : t("sourceTool.changes.addToChanges")}</m3e-button>{/if}
    </div>
  </div>

  {#if dp?.broken}
    <p class="st-error">{t("sourceTool.project.brokenNote", { why: dp.broken })}</p>
  {:else}
    {#if tool.blocked[dp?.project.id ?? "new"]?.length}
      <div class="blocked"><b>{t("sourceTool.notSaved")}</b><ProblemList problems={tool.blocked[dp?.project.id ?? "new"]} /></div>
    {/if}
    {#if problems.length}<div class="problems"><ProblemList {problems} /></div>{/if}
    {#if isNew && firstFiles.length}<p class="st-note">{t("sourceTool.project.firstFiles", { count: firstFiles.length })}</p>{/if}

    <section>
      <div class="st-two">
        <Field label={t("sourceTool.project.title")}><input bind:value={p.title} placeholder="Glow" /></Field>
        <Field label={t("sourceTool.project.slug")} hint={t("sourceTool.project.slugHint")}><input bind:value={p.slug} oninput={() => (slugTouched = true)} spellcheck="false" /></Field>
      </div>
      <div class="st-two">
        <Field label={t("sourceTool.project.type")}>
          <select bind:value={p.project_type}>{#each types as k}<option value={k}>{typeLabel(k)}</option>{/each}</select>
        </Field>
        <Field label={t("sourceTool.project.game")} hint={t("sourceTool.project.gameHint")}>
          <select value={p.platform === "horizon" ? "horizon" : "java"} onchange={(e: Event) => (p.platform = (e.target as HTMLSelectElement).value === "horizon" ? "horizon" : null)}>
            <option value="java">{t("sourceTool.project.gameJava")}</option>
            <option value="horizon">{t("sourceTool.project.gameHorizon")}</option>
          </select>
        </Field>
      </div>
      <Field label={t("sourceTool.project.tagline")} hint={t("sourceTool.project.taglineHint")}><input bind:value={p.description} maxlength="256" /></Field>
      <div class="body-head">
        <span class="lbl">{t("sourceTool.project.body")}</span>
        <Choice bind:value={bodyTab} label={t("sourceTool.project.body")} options={[{ value: "write", label: t("sourceTool.project.write") }, { value: "preview", label: t("sourceTool.project.previewTab") }]} />
      </div>
      {#if bodyTab === "write"}
        <textarea class="st-textarea body" bind:value={p.body} placeholder={t("sourceTool.project.bodyHint")} aria-label={t("sourceTool.project.body")}></textarea>
      {:else}
        <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
        <div class="rich preview" onclick={linkClick}>{#if p.body.trim()}{@html renderRich(p.body, "markdown", null)}{:else}<p class="st-note">{t("sourceTool.project.bodyEmpty")}</p>{/if}</div>
      {/if}
    </section>

    <section>
      <h3>{t("sourceTool.project.more")}</h3>
      <Field label={t("sourceTool.project.categories")} hint={t("sourceTool.project.categoriesHint")}>
        <input bind:value={category} placeholder="decoration, utility" onkeydown={(e) => { if (e.key === "Enter" || e.key === ",") { e.preventDefault(); addCategory(); } }} onblur={addCategory} />
      </Field>
      {#if p.categories.length}
        <div class="st-chips">{#each p.categories as c}<button class="st-chip" onclick={() => (p.categories = p.categories.filter((x) => x !== c))} title={t("common.remove")}>{c}<m3e-icon variant="rounded" name="close"></m3e-icon></button>{/each}</div>
      {/if}
      <div class="st-two">
        <Field label={t("sourceTool.project.author")}><input bind:value={p.author} /></Field>
        <Field label={t("sourceTool.project.license")} hint={t("sourceTool.project.licenseHint")}><input bind:value={license} placeholder="MIT" spellcheck="false" /></Field>
      </div>
      <div class="st-two">
        <Field label={t("sourceTool.project.clientSide")}>
          <select value={p.client_side ?? ""} onchange={(e: Event) => (p.client_side = (e.target as HTMLSelectElement).value || null)}>
            <option value="">{t("sourceTool.project.sideUnknown")}</option>{#each sides as x}<option value={x}>{t(`sourceTool.project.side.${x}`)}</option>{/each}
          </select>
        </Field>
        <Field label={t("sourceTool.project.serverSide")}>
          <select value={p.server_side ?? ""} onchange={(e: Event) => (p.server_side = (e.target as HTMLSelectElement).value || null)}>
            <option value="">{t("sourceTool.project.sideUnknown")}</option>{#each sides as x}<option value={x}>{t(`sourceTool.project.side.${x}`)}</option>{/each}
          </select>
        </Field>
      </div>
      <div class="st-two">
        <Field label={t("sourceTool.project.sourceUrl")}><input value={p.source_url ?? ""} oninput={(e) => (p.source_url = (e.target as HTMLInputElement).value || null)} placeholder="https://github.com/…" spellcheck="false" /></Field>
        <Field label={t("sourceTool.project.issuesUrl")}><input value={p.issues_url ?? ""} oninput={(e) => (p.issues_url = (e.target as HTMLInputElement).value || null)} placeholder="https://" spellcheck="false" /></Field>
      </div>
      <div class="st-two">
        <Field label={t("sourceTool.project.wikiUrl")}><input value={p.wiki_url ?? ""} oninput={(e) => (p.wiki_url = (e.target as HTMLInputElement).value || null)} placeholder="https://" spellcheck="false" /></Field>
        <Field label={t("sourceTool.project.discordUrl")}><input value={p.discord_url ?? ""} oninput={(e) => (p.discord_url = (e.target as HTMLInputElement).value || null)} placeholder="https://discord.gg/…" spellcheck="false" /></Field>
      </div>
      <Field label={t("sourceTool.project.licenseUrl")}><input bind:value={licenseUrl} placeholder="https://" spellcheck="false" /></Field>
    </section>

    {#if dp}
      <section>
        <div class="vhead">
          <h3>{t("sourceTool.version.title")}</h3>
          <m3e-button variant="tonal" onclick={async () => { const paths = await pickVersionFiles(); if (paths.length) versionDialog = { version: null, paths }; }}>
            <m3e-icon variant="rounded" slot="icon" name="upload_file"></m3e-icon>{t("sourceTool.version.add")}</m3e-button>
        </div>
        <p class="st-note">{t("sourceTool.version.dropHint")}</p>
        <ul class="versions">
          {#each dp.versions as v (v.id)}
            <li>
              <div class="vmain">
                <span class="vnum">{v.version_number}</span>
                {#if v.version_type !== "release"}<span class="st-badge">{t(`sourceTool.version.type.${v.version_type as "beta"}`)}</span>{/if}
                <span class="vsub">{mcSummary(v.game_versions)}{v.loaders.length ? ` · ${v.loaders.join(", ")}` : ""} · {v.date_published ? formatDate(v.date_published) : ""}</span>
                <span class="vfiles st-mono">{v.files.map((f) => f.filename).join(", ")}</span>
              </div>
              <m3e-icon-button aria-label={t("common.edit")} onclick={() => (versionDialog = { version: $state.snapshot(v) as VersionDoc, paths: [] })}><m3e-icon variant="rounded" name="edit"></m3e-icon></m3e-icon-button>
              <m3e-icon-button aria-label={t("common.delete")} onclick={() => { alsoAssets = true; deleting = { kind: "version", v }; }}><m3e-icon variant="rounded" name="delete"></m3e-icon></m3e-icon-button>
            </li>
          {:else}
            <li class="st-note">{t("sourceTool.version.none")}</li>
          {/each}
        </ul>
      </section>
    {/if}
  {/if}
</div>

{#if versionDialog && dp}
  <VersionDialog {dp} version={versionDialog.version} paths={versionDialog.paths} onclose={() => (versionDialog = null)} />
{/if}

{#if deleting && dp}
  {@const urls = assetUrls(deleting.kind === "project" ? dp.versions : [deleting.v])}
  <Modal title={deleting.kind === "project" ? t("sourceTool.project.deleteQ", { title: p.title || dp.project.id }) : t("sourceTool.version.deleteQ", { version: deleting.v.version_number })}
         onclose={() => (deleting = null)} onsubmit={confirmDelete} busy={tool.saving}>
    <p class="st-note">{deleting.kind === "project" ? t("sourceTool.project.deleteText") : t("sourceTool.version.deleteText")}</p>
    {#if urls.length}
      <!-- svelte-ignore a11y_label_has_associated_control -->
      <label class="st-check"><m3e-checkbox checked={alsoAssets} onchange={(e: Event) => (alsoAssets = (e.currentTarget as HTMLInputElement).checked)}></m3e-checkbox>{t("sourceTool.changes.alsoAssetsLater", { count: urls.length })}</label>
    {/if}
    {#snippet actions()}
      <m3e-button variant="text" onclick={() => (deleting = null)}>{t("common.cancel")}</m3e-button>
      <m3e-button variant="filled" disabled={tool.saving} onclick={confirmDelete}>{t("common.delete")}</m3e-button>
    {/snippet}
  </Modal>
{/if}

<style>
  .page { padding: 20px 24px 48px; display: flex; flex-direction: column; gap: 16px; max-width: 900px; }
  .top { display: flex; align-items: center; gap: 16px; flex-wrap: wrap; }
  .icon { position: relative; width: 80px; height: 80px; border-radius: 22px; border: 0; padding: 0; overflow: hidden; cursor: pointer; flex: none;
    background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface-variant); display: grid; place-items: center; --m3e-icon-size: 36px; }
  .icon img { width: 100%; height: 100%; object-fit: cover; image-rendering: pixelated; }
  .edit { position: absolute; inset: auto 4px 4px auto; width: 26px; height: 26px; border-radius: 50%; display: grid; place-items: center; --m3e-icon-size: 16px;
    background: var(--md-sys-color-primary); color: var(--md-sys-color-on-primary); }
  .head { flex: 1; min-width: 220px; display: flex; flex-direction: column; gap: 2px; }
  .row { display: flex; gap: 14px; font-size: 13px; }
  .buttons { display: flex; gap: 8px; }
  section { display: flex; flex-direction: column; gap: 14px; padding: 20px; border-radius: 28px; background: var(--md-sys-color-surface-container-low); }
  h3 { margin: 0; font-size: 16px; font-weight: 600; color: var(--md-sys-color-primary); }
  .body-head { display: flex; align-items: center; justify-content: space-between; gap: 12px; flex-wrap: wrap; }
  .lbl { font-size: 13px; font-weight: 500; color: var(--md-sys-color-on-surface-variant); padding-left: 4px; }
  .body { min-height: 220px; font-family: ui-monospace, Menlo, monospace; font-size: 13px; }
  .preview { min-height: 220px; padding: 12px 16px; border-radius: 16px; background: var(--md-sys-color-surface-container); }
  .blocked, .problems { padding: 12px 16px; border-radius: 20px; background: var(--md-sys-color-error-container); color: var(--md-sys-color-on-error-container); font-size: 14px; }
  .problems { background: var(--md-sys-color-surface-container-low); color: inherit; }
  .vhead { display: flex; align-items: center; justify-content: space-between; gap: 12px; flex-wrap: wrap; }
  .versions { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 6px; }
  .versions li { display: flex; align-items: center; gap: 4px; padding: 8px 8px 8px 16px; border-radius: 18px; background: var(--md-sys-color-surface-container); }
  .vmain { flex: 1; min-width: 0; display: flex; flex-wrap: wrap; align-items: baseline; gap: 4px 10px; }
  .vnum { font-weight: 600; }
  .vsub { font-size: 13px; color: var(--md-sys-color-on-surface-variant); }
  .vfiles { flex-basis: 100%; color: var(--md-sys-color-on-surface-variant); }
</style>
