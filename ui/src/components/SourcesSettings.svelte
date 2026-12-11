<script lang="ts">
  // Settings → Sources: every source in priority order. Drag (or Move up/down) to reorder; pick a
  // color; turn on or off; API keys (kept in the keychain); refresh, add and remove custom sources.
  import { api, openUrl, type SourceInfo } from "../lib/api";
  import { formatAgo, formatDate, t } from "../lib/i18n/index.svelte";
  import { toast } from "../lib/state.svelte";
  import { loadSources, ON_PALETTE, PALETTE, platformsOf, sources } from "../lib/sources.svelte";
  import AddSourceDialog from "./AddSourceDialog.svelte";
  import Modal from "./Modal.svelte";
  import Field from "./Field.svelte";

  let list = $derived(sources.list);
  let menuFor = $state<SourceInfo | null>(null);
  let colorFor = $state<string | null>(null);
  let keyFor = $state<SourceInfo | null>(null);
  let keyValue = $state("");
  let removeFor = $state<SourceInfo | null>(null);
  let problemsFor = $state<SourceInfo | null>(null);
  let adding = $state(false);
  let refreshing = $state<string | null>(null);
  let dragging = $state<string | null>(null);
  let over = $state<string | null>(null);

  async function run(f: () => Promise<SourceInfo[]>) {
    try { sources.list = await f(); } catch (e) { toast(String(e), true); }
  }
  const setEnabled = (s: SourceInfo, enabled: boolean) => run(() => api.updateSource(s.id, { enabled }));
  const setColor = (s: SourceInfo, color: string) => { colorFor = null; run(() => api.updateSource(s.id, { color })); };
  function move(s: SourceInfo, by: number) {
    const ids = list.map((x) => x.id);
    const i = ids.indexOf(s.id), j = i + by;
    if (j < 0 || j >= ids.length) return;
    [ids[i], ids[j]] = [ids[j], ids[i]];
    run(() => api.reorderSources(ids));
  }
  function dropOn(target: string) {
    const from = dragging; dragging = null; over = null;
    if (!from || from === target) return;
    const ids = list.map((x) => x.id).filter((i) => i !== from);
    ids.splice(ids.indexOf(target), 0, from);
    run(() => api.reorderSources(ids));
  }
  async function refresh(s: SourceInfo) {
    refreshing = s.id;
    try { await api.refreshSource(s.id); toast(t("sources.settings.refreshed", { name: s.name })); }
    catch (e) { toast(String(e), true); }
    finally { refreshing = null; await loadSources(); }
  }
  function openKey(s: SourceInfo) { keyFor = s; keyValue = ""; }
  async function saveKey(clear = false) {
    const s = keyFor!;
    keyFor = null;
    await run(() => api.setSourceKey(s.id, clear ? null : keyValue.trim() || null));
    if (!s.builtin) refresh(s);
  }
  async function remove() {
    const s = removeFor!;
    removeFor = null;
    await run(() => api.removeSource(s.id));
    toast(t("sources.settings.removed", { name: s.name }));
  }

  function subtitle(s: SourceInfo): string {
    if (s.builtin) return s.has_key ? t("sources.settings.builtInWithKey") : s.id === "curseforge" ? t("sources.settings.curseforgeNeedsKey") : s.id === "horizon" ? t("horizon.registrySub") : t("sources.settings.builtIn");
    const st = s.status;
    const where = `${s.host_label ?? ""}${s.git_ref ? ` · ${s.git_ref}` : ""}`;
    if (!st?.refreshed) return where;
    return `${where} · ${t("sources.settings.projects", { count: st.projects })} · ${t("sources.settings.refreshedAgo", { ago: formatAgo(st.refreshed) })}`;
  }
</script>

<section>
  <div class="title">
    <h3>{t("sources.settings.title")}</h3>
    <m3e-button variant="tonal" size="small" onclick={() => (adding = true)}><m3e-icon variant="rounded" slot="icon" name="add"></m3e-icon>{t("sources.settings.add")}</m3e-button>
  </div>
  <p class="note">{t("sources.settings.note")}</p>
  <ol class="list">
    {#each list as s, n (s.id)}
      <li class:off={!s.enabled} class:over={over === s.id && dragging !== s.id} draggable="true"
          ondragstart={(e) => { dragging = s.id; e.dataTransfer?.setData("text/plain", s.id); }}
          ondragend={() => { dragging = null; over = null; }}
          ondragover={(e) => { if (dragging) { e.preventDefault(); over = s.id; } }}
          ondrop={(e) => { e.preventDefault(); dropOn(s.id); }}>
        <div class="row">
          <m3e-icon variant="rounded" name="drag_indicator" class="handle" title={t("sources.settings.dragHint")}></m3e-icon>
          <span class="rank">{n + 1}</span>
          <button class="dot" style:background={PALETTE[s.color] ?? PALETTE.slate} aria-label={t("sources.settings.color", { name: s.name })}
                  title={t("sources.settings.color", { name: s.name })} onclick={() => (colorFor = colorFor === s.id ? null : s.id)}></button>
          <div class="text">
            <div class="name"><span class="chip" style:background={PALETTE[s.color] ?? PALETTE.slate} style:color={ON_PALETTE}>{s.name}</span>
              {#if !s.builtin && s.has_key}<m3e-icon variant="rounded" name="key" title={t("sources.settings.hasKey")}></m3e-icon>{/if}
              {#each platformsOf(s) as p (p)}<span class="game">{p === "horizon" ? t("horizon.forHorizon") : t("horizon.forJava")}</span>{/each}</div>
            <div class="sub" title={s.url ?? ""}>{subtitle(s)}</div>
            {#if s.status?.error}<div class="err">{s.status.error}</div>{/if}
          </div>
          <input type="checkbox" class="switch" checked={s.enabled} onchange={(e) => setEnabled(s, (e.target as HTMLInputElement).checked)}
                 aria-label={t("sources.settings.enable", { name: s.name })} />
          <m3e-icon-button aria-label={t("sources.settings.moreFor", { name: s.name })} onclick={() => (menuFor = s)}>
            <m3e-menu-trigger for="source-menu"><m3e-icon variant="rounded" name={refreshing === s.id ? "progress_activity" : "more_vert"} class:spin={refreshing === s.id}></m3e-icon></m3e-menu-trigger>
          </m3e-icon-button>
        </div>
        {#if colorFor === s.id}
          <div class="palette">
            {#each Object.entries(PALETTE) as [name, hex] (name)}
              <button class="sw" class:on={s.color === name} style:background={hex} title={name} aria-label={name} onclick={() => setColor(s, name)}>
                {#if s.color === name}<m3e-icon variant="rounded" name="check" style:color={ON_PALETTE}></m3e-icon>{/if}
              </button>
            {/each}
          </div>
        {/if}
      </li>
    {/each}
  </ol>
</section>

<m3e-menu id="source-menu">
  {#if menuFor}
    {@const s = menuFor}
    {@const i = list.findIndex((x) => x.id === s.id)}
    <m3e-menu-item disabled={i <= 0} onclick={() => move(s, -1)}><m3e-icon variant="rounded" slot="icon" name="arrow_upward"></m3e-icon>{t("sources.settings.moveUp")}</m3e-menu-item>
    <m3e-menu-item disabled={i >= list.length - 1} onclick={() => move(s, 1)}><m3e-icon variant="rounded" slot="icon" name="arrow_downward"></m3e-icon>{t("sources.settings.moveDown")}</m3e-menu-item>
    <m3e-menu-item onclick={() => openKey(s)}><m3e-icon variant="rounded" slot="icon" name="key"></m3e-icon>{s.has_key ? t("sources.settings.changeKey") : t("sources.settings.addKey")}</m3e-menu-item>
    {#if !s.builtin}
      <m3e-menu-item disabled={refreshing !== null} onclick={() => refresh(s)}><m3e-icon variant="rounded" slot="icon" name="refresh"></m3e-icon>{t("sources.settings.refresh")}</m3e-menu-item>
      {#if s.status?.problems.length}
        <m3e-menu-item onclick={() => (problemsFor = s)}><m3e-icon variant="rounded" slot="icon" name="report"></m3e-icon>{t("sources.settings.problems", { count: s.status.problems.length })}</m3e-menu-item>
      {/if}
      {#if s.page}<m3e-menu-item onclick={() => openUrl(s.page!)}><m3e-icon variant="rounded" slot="icon" name="open_in_new"></m3e-icon>{t("sources.settings.openPage")}</m3e-menu-item>{/if}
      <m3e-menu-item onclick={() => (removeFor = s)}><m3e-icon variant="rounded" slot="icon" name="delete"></m3e-icon>{t("common.remove")}</m3e-menu-item>
    {/if}
  {/if}
</m3e-menu>

{#if adding}<AddSourceDialog onclose={() => (adding = false)} />{/if}

{#if keyFor}
  <Modal title={t("sources.settings.keyTitle", { name: keyFor.name })} onclose={() => (keyFor = null)} onsubmit={() => saveKey()}>
    <p class="note">{keyFor.builtin ? (keyFor.id === "curseforge" ? t("sources.settings.keyCurseforge") : t("sources.settings.keyModrinth")) : t("sources.settings.keyCustom")}</p>
    <Field label={t("sources.settings.apiKey")} hint={keyFor.has_key ? t("sources.settings.keySaved") : undefined}>
      <input type="password" bind:value={keyValue} autocomplete="off" />
    </Field>
    {#snippet actions()}
      {#if keyFor?.has_key}<m3e-button variant="text" onclick={() => saveKey(true)}>{t("sources.settings.removeKey")}</m3e-button>{/if}
      <m3e-button variant="text" onclick={() => (keyFor = null)}>{t("common.cancel")}</m3e-button>
      <m3e-button variant="filled" disabled={!keyValue.trim()} onclick={() => saveKey()}>{t("common.save")}</m3e-button>
    {/snippet}
  </Modal>
{/if}

{#if removeFor}
  <Modal title={t("sources.settings.removeTitle", { name: removeFor.name })} onclose={() => (removeFor = null)} onsubmit={remove}>
    <p class="note">{t("sources.settings.removeBody")}</p>
    {#snippet actions()}
      <m3e-button variant="text" onclick={() => (removeFor = null)}>{t("common.cancel")}</m3e-button>
      <m3e-button variant="filled" onclick={remove}>{t("common.remove")}</m3e-button>
    {/snippet}
  </Modal>
{/if}

{#if problemsFor?.status}
  <Modal title={t("sources.settings.problemsTitle", { name: problemsFor.name })} onclose={() => (problemsFor = null)} width={640}>
    {#if problemsFor.status.checked}<p class="note">{t("sources.settings.checkedAt", { time: formatDate(problemsFor.status.checked, { dateStyle: "medium", timeStyle: "short" }) })}</p>{/if}
    <ul class="problems">
      {#each problemsFor.status.problems as p}
        <li class:error={p.level === "error"}><b>{p.file}</b> {p.message}</li>
      {/each}
    </ul>
    {#snippet actions()}<m3e-button variant="filled" onclick={() => (problemsFor = null)}>{t("common.close")}</m3e-button>{/snippet}
  </Modal>
{/if}

<style>
  .game { font-size: 11px; font-weight: 600; padding: 2px 8px; border-radius: 8px; background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface-variant); }
  section { display: flex; flex-direction: column; gap: 14px; padding: 20px; border-radius: 28px; background: var(--md-sys-color-surface-container-low); }
  .title { display: flex; align-items: center; justify-content: space-between; gap: 12px; flex-wrap: wrap; }
  h3 { margin: 0; font-size: 16px; font-weight: 600; color: var(--md-sys-color-primary); }
  .note { margin: 0; font-size: 14px; color: var(--md-sys-color-on-surface-variant); }
  .list { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 6px; }
  li { border-radius: 18px; background: var(--md-sys-color-surface-container); transition: background 150ms; }
  li.over { outline: 2px dashed var(--md-sys-color-primary); }
  li.off .text { opacity: .55; }
  .row { display: flex; align-items: center; gap: 10px; padding: 8px 6px 8px 8px; }
  :global(.handle) { cursor: grab; color: var(--md-sys-color-on-surface-variant); }
  .rank { width: 18px; text-align: center; font-size: 12px; color: var(--md-sys-color-on-surface-variant); }
  .dot { width: 28px; height: 28px; border-radius: 50%; border: 2px solid var(--md-sys-color-outline-variant); cursor: pointer; flex: none; padding: 0; }
  .text { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 3px; }
  .name { display: flex; align-items: center; gap: 6px; --m3e-icon-size: 16px; color: var(--md-sys-color-on-surface-variant); }
  .chip { font-size: 13px; font-weight: 600; padding: 2px 10px; border-radius: 8px; max-width: 100%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .sub { font-size: 12px; color: var(--md-sys-color-on-surface-variant); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .err { font-size: 12px; color: var(--md-sys-color-error); }
  .palette { display: grid; grid-template-columns: repeat(auto-fill, 32px); gap: 8px; padding: 4px 12px 12px 64px; }
  .sw { width: 32px; height: 32px; border-radius: 10px; border: 0; cursor: pointer; display: grid; place-items: center; padding: 0; transition: border-radius 300ms; }
  .sw.on { border-radius: 50%; }
  .problems { margin: 0; padding-left: 18px; display: flex; flex-direction: column; gap: 6px; font-size: 13px; user-select: text; }
  .problems li { background: none; border-radius: 0; }
  .problems li.error b { color: var(--md-sys-color-error); }
  :global(.spin) { animation: spin 1s linear infinite; }
  @keyframes spin { to { transform: rotate(360deg); } }
</style>
