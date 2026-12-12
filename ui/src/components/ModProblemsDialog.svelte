<script lang="ts">
  // Play found mods the loader would refuse to start with (launcher_core::content::modcheck): what's wrong, mod by
  // mod, with a fix on each row (install what's missing, update what's too old, turn a file off). Every fix checks
  // again; once nothing stops Minecraft the main button is Play. "Play anyway" and "Don't ask again" skip the check.
  import { api, type ModProblem, type ModReport, type QuickPlay } from "../lib/api";
  import { app, browseFor, launch, toast } from "../lib/state.svelte";
  import { formatList, t } from "../lib/i18n/index.svelte";
  import Modal from "./Modal.svelte";

  let { id, quickPlay, report: initial }: { id: string; quickPlay: QuickPlay | null; report: ModReport } = $props();
  // svelte-ignore state_referenced_locally
  let report = $state<ModReport>(initial);
  /** The row being fixed (its key), or "check" while checking again. */
  let busy = $state<string | null>(null);
  const inst = $derived(app.instances.find((i) => i.id === id));
  const errors = $derived(report.problems.filter((p) => p.severity === "error"));
  const warnings = $derived(report.problems.filter((p) => p.severity === "warning"));

  /** Problems grouped by the jar they're about, in the order they came (errors before warnings). */
  function groups(list: ModProblem[]): { file: string; name: string; problems: ModProblem[] }[] {
    const out: { file: string; name: string; problems: ModProblem[] }[] = [];
    for (const p of list) {
      const g = out.find((x) => x.file === p.file);
      if (g) g.problems.push(p); else out.push({ file: p.file, name: p.mod_name, problems: [p] });
    }
    return out;
  }

  const fileName = (path: string) => (path.split("/").pop() ?? path).replace(/\.disabled$/, "");
  const otherName = (p: ModProblem) => p.other_name || p.other_id || "";
  const want = (p: ModProblem) => p.want ?? "";
  const have = (p: ModProblem) => p.have ?? "";

  function sentence(p: ModProblem): string {
    const mod = p.mod_name, other = otherName(p);
    switch (p.kind) {
      case "duplicate": return t("modProblems.duplicate", { mod });
      case "missing": return !p.want || p.want === "any" ? t("modProblems.missing", { mod, other }) : t("modProblems.missingVersion", { mod, other, want: want(p) });
      case "version": return t("modProblems.version", { mod, other, want: want(p), have: have(p) });
      case "minecraft": return t("modProblems.minecraft", { mod, want: want(p), have: have(p) });
      case "loader": return t("modProblems.loader", { mod, other, want: want(p), have: have(p) });
      case "breaks": return t("modProblems.breaks", { mod, other });
      case "optional_version": return t("modProblems.optionalVersion", { mod, other, want: want(p), have: have(p) });
      case "cycle": return t("modProblems.cycle", { mod, other });
      case "conflicts": return t("modProblems.conflicts", { mod, other });
      case "recommends": return t("modProblems.recommends", { mod, other });
      case "wrong_loader": return t("modProblems.wrongLoader", { file: fileName(p.file), have: have(p), want: want(p) });
    }
  }
  const detail = (p: ModProblem): string | null =>
    p.kind === "duplicate" ? t("modProblems.duplicateFiles", { file: fileName(p.file), others: formatList(p.other_files.map(fileName)) })
    : p.kind === "cycle" ? want(p) : null;

  const close = () => { if (!busy) app.modProblems = null; };

  async function recheck() {
    busy = "check";
    try { report = await api.modProblems(id); }
    catch (e) { toast(String(e), true); }
    finally { busy = null; }
  }

  /** Run a fix for row `p`, say what it did, then check again. */
  async function fix(p: ModProblem, run: () => Promise<string | null>) {
    busy = p.key;
    let done: string | null = null;
    try { done = await run(); }
    catch (e) { toast(String(e), true); }
    busy = null;
    if (done) toast(done);
    await recheck();
  }

  /** Open Browse searching for the missing mod (for this instance). */
  function search(p: ModProblem) {
    // Kept: closing the dialog clears the props.
    const instance = id;
    app.modProblems = null;
    browseFor(instance, "mod");
    app.browse.text = p.other_id ?? "";
  }

  const install = (p: ModProblem) => fix(p, async () => {
    let target = p.suggest;
    if (!target && p.other_id) {
      const found = await api.findMissingMods(id, [p.other_id]);
      target = found[0] ? { source: found[0].source, project_id: found[0].project_id, title: found[0].title } : null;
    }
    if (!target) { toast(t("modProblems.notFound", { id: p.other_id ?? "" }), true); return null; }
    await api.installContent(id, target.source, target.project_id, target.title, "mod");
    app.contentAdded[id] = (app.contentAdded[id] ?? 0) + 1;
    return t("modProblems.installed", { title: target.title });
  });

  /** Update the dependency that's too old, when it's installed through the launcher; else search for it. */
  const update = (p: ModProblem) => fix(p, async () => {
    const list = await api.listContent(id);
    const item = list.items.find((i) => p.other_files.includes(i.path));
    if (!item) { search(p); return null; }
    const r = await api.updateContent(id, item.source, item.project_id);
    app.contentAdded[id] = (app.contentAdded[id] ?? 0) + 1;
    if (!r.updated.length) { toast(r.notices[0] ?? t("modProblems.notFound", { id: item.title }), true); return null; }
    return t("modProblems.updated", { title: item.title });
  });

  const turnOff = (p: ModProblem, path: string, name: string) => fix(p, async () => {
    await api.setContentEnabled(id, path, false);
    app.contentAdded[id] = (app.contentAdded[id] ?? 0) + 1;
    return t("modProblems.turnedOff", { name });
  });

  /** The buttons a row offers. */
  function fixesFor(p: ModProblem): { label: string; icon: string; run: () => void; main?: boolean }[] {
    const off = (path: string, name: string) => ({ label: t("modProblems.turnOff", { name }), icon: "toggle_off", run: () => turnOff(p, path, name) });
    const offMod = off(p.file, p.mod_name);
    const other = p.other_files[0];
    const offOther = other ? off(other, otherName(p) || fileName(other)) : null;
    const installBtn = { label: t("modProblems.install", { title: p.suggest?.title ?? otherName(p) }), icon: "download", run: () => install(p), main: true };
    const searchBtn = { label: t("modProblems.search"), icon: "search", run: () => search(p) };
    switch (p.kind) {
      case "duplicate": return [{ ...off(p.file, fileName(p.file)), main: true }];
      case "missing": return [installBtn, searchBtn, offMod];
      case "version": return [{ label: t("modProblems.update", { title: otherName(p) }), icon: "upgrade", run: () => update(p), main: true }, offMod];
      case "optional_version": return [{ label: t("modProblems.update", { title: otherName(p) }), icon: "upgrade", run: () => update(p), main: true }, ...(offOther ? [offOther] : [])];
      case "minecraft": case "loader": case "cycle": case "wrong_loader": return [offMod];
      case "breaks": return [offMod, ...(offOther ? [offOther] : [])];
      case "conflicts": return offOther ? [offOther] : [];
      case "recommends": return [{ ...installBtn, main: false }];
    }
  }

  function play() {
    // Kept: closing the dialog clears the props.
    const [instance, qp] = [id, quickPlay];
    app.modProblems = null;
    launch(instance, qp, false, true);
  }
  async function dontAsk() {
    try { await api.dismissModProblems(id, report.set_key); } catch (e) { toast(String(e), true); return; }
    play();
  }
</script>

<Modal title={t("modProblems.title", { name: inst?.name ?? id })} busy={!!busy} onclose={close} onsubmit={() => { if (!errors.length) play(); }} width={600}>
  {#if errors.length}
    <p class="lead">{t("modProblems.lead", { count: errors.length })}</p>
  {:else}
    <p class="lead ok"><m3e-icon variant="rounded" name="check_circle"></m3e-icon><span>{warnings.length ? t("modProblems.onlyWarnings") : t("modProblems.allFixed")}</span></p>
  {/if}
  {#each [{ list: errors, warn: false }, { list: warnings, warn: true }] as section}
    {#if section.list.length}
      {#if section.warn}<h3>{t("modProblems.warnings")}</h3>{/if}
      <ul class="groups" class:warn={section.warn}>
        {#each groups(section.list) as g (g.file)}
          <li>
            <div class="mod"><m3e-icon variant="rounded" name={section.warn ? "info" : "error"}></m3e-icon><b>{g.name}</b><span class="file" title={g.file}>{fileName(g.file)}</span></div>
            {#each g.problems as p (p.key)}
              <div class="problem">
                <span class="text">{sentence(p)}</span>
                {#if detail(p)}<span class="detail">{detail(p)}</span>{/if}
                <div class="fixes">
                  {#if busy === p.key}
                    <m3e-loading-indicator class="small"></m3e-loading-indicator>
                  {:else}
                    {#each fixesFor(p) as a}
                      <m3e-button variant={a.main ? "tonal" : "text"} size="small" disabled={!!busy} onclick={a.run}>
                        <m3e-icon variant="rounded" slot="icon" name={a.icon}></m3e-icon>{a.label}
                      </m3e-button>
                    {/each}
                  {/if}
                </div>
              </div>
            {/each}
          </li>
        {/each}
      </ul>
    {/if}
  {/each}
  {#if busy === "check"}
    <div class="checking"><m3e-loading-indicator class="small"></m3e-loading-indicator><span>{t("modProblems.checking")}</span></div>
  {/if}
  {#snippet actions()}
    {#if errors.length}
      <m3e-button variant="text" disabled={!!busy || !report.set_key} onclick={dontAsk}>{t("modProblems.dontAsk")}</m3e-button>
      <m3e-button variant="text" disabled={!!busy} onclick={close}>{t("common.cancel")}</m3e-button>
      <m3e-button variant="outlined" disabled={!!busy} onclick={play}>{t("modProblems.playAnyway")}</m3e-button>
    {:else}
      <m3e-button variant="text" disabled={!!busy} onclick={close}>{t("common.close")}</m3e-button>
      <m3e-button variant="filled" disabled={!!busy} onclick={play}><m3e-icon variant="rounded" slot="icon" name="play_arrow"></m3e-icon>{t("modProblems.play")}</m3e-button>
    {/if}
  {/snippet}
</Modal>

<style>
  .lead { margin: 0; color: var(--md-sys-color-on-surface-variant); }
  .lead.ok { display: flex; gap: 8px; align-items: center; color: var(--md-sys-color-on-surface); }
  .lead.ok m3e-icon { color: var(--md-sys-color-primary); }
  h3 { margin: 4px 0 0; font-size: 14px; font-weight: 600; color: var(--md-sys-color-on-surface-variant); }
  .groups { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 8px; }
  .groups > li { padding: 12px 14px; border-radius: 20px; background: var(--md-sys-color-surface-container); display: flex; flex-direction: column; gap: 8px; }
  .mod { display: flex; align-items: center; gap: 8px; min-width: 0; --m3e-icon-size: 20px; }
  .mod m3e-icon { color: var(--md-sys-color-error); flex: none; }
  .warn .mod m3e-icon { color: var(--md-sys-color-tertiary); }
  .mod b { font-weight: 600; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .file { font: 12px ui-monospace, Menlo, monospace; color: var(--md-sys-color-on-surface-variant); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; min-width: 0; }
  .problem { display: flex; flex-direction: column; gap: 4px; padding-left: 28px; }
  .text { font-size: 14px; }
  .detail { font: 12px ui-monospace, Menlo, monospace; color: var(--md-sys-color-on-surface-variant); overflow-wrap: anywhere; }
  .fixes { display: flex; flex-wrap: wrap; gap: 4px; margin-left: -8px; min-height: 32px; align-items: center; }
  .checking { display: flex; align-items: center; gap: 10px; font-size: 14px; color: var(--md-sys-color-on-surface-variant); }
  m3e-loading-indicator.small { width: 28px; height: 28px; }
</style>
