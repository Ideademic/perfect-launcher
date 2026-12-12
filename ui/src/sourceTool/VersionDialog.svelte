<script lang="ts">
  // Add or edit a version: files (read for version number, loaders and Minecraft versions), the
  // details, dependencies, and the GitHub release new files are uploaded to. New files are uploaded now (under
  // names nothing in the release has) and the version goes to the unsaved changes; a file it replaces is deleted
  // only once that's saved to GitHub.
  import { onDestroy, onMount } from "svelte";
  import { api, listen, pickVersionFiles, type DependencyDoc, type DraftProject, type FileInfo, type GhAsset, type GhRelease, type UploadProgress, type VersionDoc, type VersionFileDoc } from "../lib/api";
  import { formatBytes, t } from "../lib/i18n/index.svelte";
  import Field from "../components/Field.svelte";
  import Modal from "../components/Modal.svelte";
  import Choice from "../components/Choice.svelte";
  import GameVersionPicker from "./GameVersionPicker.svelte";
  import DepPicker, { rememberTitle } from "./DepPicker.svelte";
  import ProblemList from "./ProblemList.svelte";
  import { assetName, defaultTag, stage, tool, toast, uniqueName } from "./store.svelte";

  let { dp, version, paths = [], onclose }: { dp: DraftProject; version: VersionDoc | null; paths?: string[]; onclose: () => void } = $props();

  /** `replaces`: the release file's link this one replaces (deleted once the change is saved). */
  type Item = { kind: "existing"; file: VersionFileDoc } | { kind: "new"; path: string; info: FileInfo | null; replace: boolean; asset: GhAsset | null; replaces?: string };
  // svelte-ignore state_referenced_locally
  const v0 = version;
  let items = $state<Item[]>(v0 ? v0.files.map((file) => ({ kind: "existing" as const, file })) : []);
  let primary = $state(Math.max(0, v0?.files.findIndex((f) => f.primary) ?? 0));
  let number = $state(v0?.version_number ?? ""), name = $state(v0?.name ?? ""), changelog = $state(v0?.changelog ?? "");
  let vtype = $state<"release" | "beta" | "alpha">((v0?.version_type as "release") ?? "release");
  let loaders = $state<string[]>(v0?.loaders ?? []);
  let mc = $state<string[]>(v0?.game_versions ?? []);
  let deps = $state<DependencyDoc[]>(v0 ? ($state.snapshot(v0.dependencies) as DependencyDoc[]) : []);
  let releases = $state<GhRelease[] | null>(null);
  let releaseChoice = $state<"new" | number>("new");
  let tag = $state(defaultTag());
  let created = $state<GhRelease | null>(null);
  let reading = $state(false);
  let busy = $state(false);
  let progress = $state<UploadProgress | null>(null);
  let error = $state<string | null>(null);
  let notes = $state<string[]>([]);
  let unlisten: (() => void) | null = null;

  const type = $derived(dp.project.project_type);
  const horizon = $derived(dp.project.platform === "horizon");
  const loaderChoices = $derived(horizon ? ["horizon"] : type === "resourcepack" ? ["minecraft"] : type === "shader" ? ["iris", "optifine", "canvas"] : type === "datapack" ? ["datapack"] : ["fabric", "quilt", "forge", "neoforge"]);
  const newItems = $derived(items.filter((i) => i.kind === "new"));
  const needsRelease = $derived(newItems.some((i) => i.kind === "new" && !i.asset));
  const release = $derived(created ?? (releaseChoice === "new" ? null : releases?.find((r) => r.id === releaseChoice) ?? null));

  onMount(async () => {
    unlisten = await listen<UploadProgress>("source-tool-upload", (p) => (progress = p));
    if (paths.length) await addPaths(paths);
  });
  onDestroy(() => unlisten?.());
  $effect(() => { if (needsRelease && releases === null) loadReleases(); });

  async function loadReleases() {
    releases = [];
    try {
      releases = await api.toolReleases();
      tag = uniqueName(defaultTag(), releases.map((r) => r.tag_name), false);
    } catch (e) { error = String(e); }
  }

  async function addPaths(ps: string[]) {
    if (!ps.length) return;
    reading = true; error = null;
    try {
      const infos = await api.toolInspectFiles(ps);
      const first = !items.length;
      for (const info of infos) items.push({ kind: "new", path: info.path, info, replace: false, asset: null });
      if (first && !v0) prefill(infos[0]);
      for (const i of infos) {
        if ((i.platform === "horizon") !== horizon) notes.push(t(i.platform === "horizon" ? "sourceTool.version.horizonFile" : "sourceTool.version.javaFile", { file: i.filename }));
        if (i.project_type && i.project_type !== type) notes.push(t("sourceTool.version.typeMismatch", { file: i.filename, type: t(`kind.${i.project_type as "mod"}`) }));
        notes.push(...i.notes.map((n) => `${i.filename}: ${n}`));
      }
    } catch (e) { error = String(e); }
    finally { reading = false; }
  }

  function prefill(i: FileInfo) {
    if (i.version_number) number = i.version_number;
    if (i.loaders.length) loaders = [...i.loaders];
    else if (loaderChoices.length === 1) loaders = [...loaderChoices];
    if (i.game_versions.length) mc = [...i.game_versions];
    for (const s of i.suggested) {
      if (s.source) rememberTitle(s.source, s.project_id, s.title);
      deps.push({ project_id: s.project_id, version_id: null, file_name: null, dependency_type: s.dependency_type, source: s.source });
    }
    const here = tool.source!.draft.projects;
    for (const id of i.depends) {
      const m = here.find((p) => p.project.id !== dp.project.id && (p.project.id === id || p.project.slug === id));
      if (m) deps.push({ project_id: m.project.id, version_id: null, file_name: null, dependency_type: "required", source: null });
      else notes.push(t("sourceTool.version.unknownDep", { id }));
    }
  }

  /** The name a new file gets in the release: GitHub-safe and not taken. A file that replaces one gets a new name
   *  too: the old one stays until the change is saved (published versions may still point at it). */
  function uploadName(i: Item, idx: number): string {
    if (i.kind !== "new") return "";
    if (i.asset) return i.asset.name;
    const want = assetName(i.info?.filename ?? i.path.split(/[\\/]/).pop() ?? "file");
    const inRelease = (release?.assets ?? []).map((a) => a.name);
    const others = items.slice(0, idx).filter((x) => x.kind === "new").map((x, n) => uploadName(x, n));
    return uniqueName(want, [...inRelease, ...others]);
  }
  const collides = (i: Item) => i.kind === "new" && !i.asset && !!release?.assets.some((a) => a.name.toLowerCase() === assetName(i.info?.filename ?? "").toLowerCase());

  function remove(idx: number) {
    items.splice(idx, 1);
    if (primary >= items.length) primary = 0;
  }

  async function publish() {
    if (busy) return;
    error = null;
    if (!number.trim()) { error = t("sourceTool.version.needNumber"); return; }
    if (!items.length) { error = t("sourceTool.version.needFile"); return; }
    busy = true;
    try {
      if (needsRelease) {
        let rel = release;
        if (!rel) {
          rel = created = await api.toolCreateRelease(tag.trim());
          releases = [rel, ...(releases ?? [])];
        }
        for (const [idx, i] of items.entries()) {
          if (i.kind !== "new" || i.asset) continue;
          // The file it replaces is deleted after the commit (or now, if only unsaved changes used it).
          if (i.replace) {
            const old = rel.assets.find((a) => a.name.toLowerCase() === assetName(i.info?.filename ?? "").toLowerCase());
            if (old) i.replaces = old.browser_download_url;
          }
          const [a] = await api.toolUpload(rel.id, [{ path: i.path, name: uploadName(i, idx) }]);
          i.asset = a;
          rel.assets = [...rel.assets, a];
        }
        progress = null;
      }
      const files: VersionFileDoc[] = items.map((i, n) => i.kind === "existing" ? { ...($state.snapshot(i.file) as VersionFileDoc), primary: n === primary } : {
        url: i.asset!.browser_download_url, filename: i.info?.filename ?? i.asset!.name, primary: n === primary, size: i.info?.size ?? i.asset!.size,
        hashes: { sha1: i.info?.sha1 ?? null, sha512: i.info?.sha512 ?? null, ...(i.info?.sha256 ? { sha256: i.info.sha256 } : {}) },
      });
      const base: VersionDoc = v0 ? ($state.snapshot(v0) as VersionDoc) : { id: "", project_id: dp.project.id, name: "", version_number: "", changelog: "", game_versions: [], loaders: [], version_type: "release", date_published: "", dependencies: [], files: [] };
      // Native Horizon mods are marked on the version (Browse shows "Needs building").
      const native = items.some((i) => i.kind === "new" && i.info?.native) || !!base.native;
      const doc: VersionDoc = { ...base, ...(native ? { native: true } : {}), version_number: number.trim(), name: name.trim(), changelog, version_type: vtype, loaders: $state.snapshot(loaders), game_versions: $state.snapshot(mc), dependencies: $state.snapshot(deps), files };
      const uploaded = items.flatMap((i) => (i.kind === "new" && i.asset ? [i.asset.browser_download_url] : []));
      const replaced = items.flatMap((i) => (i.kind === "new" && i.replaces ? [i.replaces] : []));
      const r = await stage({ kind: "version", project_id: dp.project.id, version: doc, original_id: v0?.id ?? null }, null, false, uploaded, replaced);
      if (r) onclose();
    } catch (e) { error = String(e); progress = null; }
    finally { busy = false; }
  }
  const pct = $derived(progress && progress.total ? Math.round((progress.done / progress.total) * 100) : 0);
</script>

<Modal title={v0 ? t("sourceTool.version.editTitle", { version: v0.version_number }) : t("sourceTool.version.addTitle", { title: dp.project.title })} {onclose} {busy} width={780}>
  <section>
    <div class="shead">
      <b>{t("sourceTool.version.files")}</b>
      <m3e-button variant="text" size="small" disabled={busy || reading} onclick={async () => addPaths(await pickVersionFiles())}><m3e-icon variant="rounded" slot="icon" name="add"></m3e-icon>{t("sourceTool.version.addFiles")}</m3e-button>
    </div>
    {#if reading}<m3e-loading-indicator></m3e-loading-indicator>{/if}
    <ul class="files">
      {#each items as i, n (i.kind === "new" ? i.path : i.file.url)}
        <li>
          <label class="prim" title={t("sourceTool.version.primary")}><input type="radio" name="primary" checked={primary === n} onchange={() => (primary = n)} disabled={items.length < 2} /></label>
          <div class="fmain">
            {#if i.kind === "existing"}
              <span class="st-mono">{i.file.filename}</span>
              <span class="sub">{formatBytes(i.file.size)} · {t("sourceTool.version.onGithub")}</span>
            {:else}
              <span class="st-mono">{i.info?.filename}</span>
              <span class="sub">{formatBytes(i.info?.size ?? 0)}{i.info?.requirement ? ` · ${t("sourceTool.version.needs", { requirement: i.info.requirement })}` : ""}
                · {i.asset ? t("sourceTool.version.uploaded") : t("sourceTool.version.uploadsAs", { name: uploadName(i, n) })}</span>
              {#if collides(i)}
                <!-- svelte-ignore a11y_label_has_associated_control -->
                <label class="st-check small"><m3e-checkbox checked={i.replace} onchange={(e: Event) => (i.replace = (e.currentTarget as HTMLInputElement).checked)}></m3e-checkbox>{t("sourceTool.changes.replaceLater")}</label>
              {/if}
              <span class="sub st-mono">SHA-1 {i.info?.sha1}</span>
            {/if}
          </div>
          <m3e-icon-button aria-label={t("common.remove")} disabled={busy} onclick={() => remove(n)}><m3e-icon variant="rounded" name="close"></m3e-icon></m3e-icon-button>
        </li>
      {:else}
        <li class="st-note">{t("sourceTool.version.noFiles")}</li>
      {/each}
    </ul>
    {#if notes.length}<ul class="notes">{#each notes as n}<li>{n}</li>{/each}</ul>{/if}
  </section>

  <div class="st-two">
    <Field label={t("sourceTool.version.number")}><input bind:value={number} placeholder="1.2.0" spellcheck="false" /></Field>
    <Field label={t("sourceTool.version.name")} hint={t("sourceTool.version.nameHint", { name: `${dp.project.title} ${number || "1.2.0"}` })}><input bind:value={name} /></Field>
  </div>
  <Choice bind:value={vtype} label={t("sourceTool.version.channel")} options={[{ value: "release", label: t("sourceTool.version.type.release") }, { value: "beta", label: t("sourceTool.version.type.beta") }, { value: "alpha", label: t("sourceTool.version.type.alpha") }]} />
  <div class="group">
    <span class="lbl">{t("sourceTool.version.loaders")}</span>
    <div class="st-chips">
      {#each [...new Set([...loaderChoices, ...loaders])] as l}
        <button type="button" class="st-chip" class:off={!loaders.includes(l)} onclick={() => (loaders = loaders.includes(l) ? loaders.filter((x) => x !== l) : [...loaders, l])}>
          {#if loaders.includes(l)}<m3e-icon variant="rounded" name="check"></m3e-icon>{/if}{l}</button>
      {/each}
    </div>
  </div>
  <div class="group">
    <span class="lbl">{t("sourceTool.version.minecraft")}</span>
    <GameVersionPicker bind:value={mc} />
  </div>
  <div class="group">
    <span class="lbl">{t("sourceTool.version.dependencies")}</span>
    <DepPicker bind:value={deps} self={dp.project.id} kind={type} />
  </div>
  <div class="group">
    <span class="lbl">{t("sourceTool.version.changelog")}</span>
    <textarea class="st-textarea" bind:value={changelog} placeholder={t("sourceTool.version.changelogHint")} aria-label={t("sourceTool.version.changelog")}></textarea>
  </div>

  {#if needsRelease}
    <section>
      <b>{t("sourceTool.release.title")}</b>
      <p class="st-note">{t("sourceTool.release.intro", { repo: tool.source!.files_repo })}</p>
      {#if created}
        <p class="st-note">{t("sourceTool.release.createdNow", { tag: created.tag_name })}</p>
      {:else if releases === null}
        <m3e-loading-indicator></m3e-loading-indicator>
      {:else}
        <Field label={t("sourceTool.release.choose")}>
          <select value={String(releaseChoice)} onchange={(e) => { const v = (e.target as HTMLSelectElement).value; releaseChoice = v === "new" ? "new" : +v; }}>
            <option value="new">{t("sourceTool.release.new")}</option>
            {#each releases as r}<option value={String(r.id)}>{r.name || r.tag_name} · {t("sourceTool.release.fileCount", { count: r.assets.length })}</option>{/each}
          </select>
        </Field>
        {#if releaseChoice === "new"}
          <Field label={t("sourceTool.release.tag")} hint={t("sourceTool.release.tagHint")}><input bind:value={tag} spellcheck="false" /></Field>
        {/if}
      {/if}
    </section>
  {/if}

  {#if progress}
    <div class="progress">
      <span class="sub">{t("sourceTool.release.uploading", { name: progress.name, percent: String(pct) })}</span>
      <m3e-linear-progress-indicator mode="determinate" value={pct}></m3e-linear-progress-indicator>
    </div>
  {/if}
  {#if tool.blocked[dp.project.id]?.length}<div class="blocked"><b>{t("sourceTool.notSaved")}</b><ProblemList problems={tool.blocked[dp.project.id]} /></div>{/if}
  {#if error}<p class="st-error">{error}</p>{/if}

  {#snippet actions()}
    <m3e-button variant="text" disabled={busy} onclick={onclose}>{t("common.cancel")}</m3e-button>
    <m3e-button variant="filled" disabled={busy || reading || !items.length || (needsRelease && releaseChoice === "new" && !created && !tag.trim())} onclick={publish}>
      {busy ? (progress ? t("sourceTool.release.uploadingShort") : t("sourceTool.saving")) : needsRelease ? t("sourceTool.changes.uploadAndAdd") : t("sourceTool.changes.addToChanges")}
    </m3e-button>
  {/snippet}
</Modal>

<style>
  section { display: flex; flex-direction: column; gap: 10px; padding: 14px 16px; border-radius: 20px; background: var(--md-sys-color-surface-container); }
  .shead { display: flex; align-items: center; justify-content: space-between; }
  .files { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 6px; }
  .files li { display: flex; align-items: center; gap: 8px; padding: 8px; border-radius: 14px; background: var(--md-sys-color-surface-container-high); }
  .prim input { width: 18px; height: 18px; accent-color: var(--md-sys-color-primary); }
  .fmain { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 2px; }
  .sub { font-size: 12px; color: var(--md-sys-color-on-surface-variant); }
  .small { font-size: 13px; }
  .notes { margin: 0; padding-left: 18px; font-size: 13px; color: var(--md-sys-color-on-surface-variant); }
  .group { display: flex; flex-direction: column; gap: 6px; }
  .lbl { font-size: 13px; font-weight: 500; color: var(--md-sys-color-on-surface-variant); padding-left: 4px; }
  .progress { display: flex; flex-direction: column; gap: 6px; }
  .blocked { padding: 12px 16px; border-radius: 20px; background: var(--md-sys-color-error-container); color: var(--md-sys-color-on-error-container); font-size: 14px; }
</style>
