<script lang="ts" module>
  /** Titles of Modrinth/CurseForge projects seen this session, by "source:id". */
  const titles = new Map<string, string>();
  export const rememberTitle = (source: string, id: string, title: string) => titles.set(`${source}:${id}`, title);
</script>

<script lang="ts">
  // A version's dependencies: projects in this source, or on Modrinth or CurseForge (found with the
  // launcher's own search), each required, optional, incompatible or embedded.
  import { api, type DependencyDoc, type Hit, type Kind } from "../lib/api";
  import { t } from "../lib/i18n/index.svelte";
  import { tool } from "./store.svelte";

  let { value = $bindable(), self, kind }: { value: DependencyDoc[]; self: string; kind: string } = $props();
  let where = $state<"here" | "modrinth" | "curseforge">("here");
  let q = $state("");
  let hits = $state<Hit[] | null>(null);
  let searching = $state(false);
  const types = ["required", "optional", "incompatible", "embedded"] as const;
  const here = $derived((tool.source?.draft.projects ?? []).filter((p) => p.project.id !== self && !p.broken));

  function label(d: DependencyDoc): string {
    if (!d.source) return here.find((p) => p.project.id === d.project_id)?.project.title ?? d.project_id ?? "?";
    return titles.get(`${d.source}:${d.project_id}`) ?? d.project_id ?? "?";
  }
  const sourceName = (s: string | null) => (s === "modrinth" ? "Modrinth" : s === "curseforge" ? "CurseForge" : t("sourceTool.deps.thisSource"));
  function add(source: string | null, id: string, title: string) {
    if (source) rememberTitle(source, id, title);
    if (value.some((d) => d.project_id === id && (d.source ?? null) === source)) return;
    value = [...value, { project_id: id, version_id: null, file_name: null, dependency_type: "required", source }];
    q = ""; hits = null;
  }
  async function search() {
    if (!q.trim() || where === "here") return;
    searching = true;
    try {
      const k: Kind = (["mod", "modpack", "resourcepack", "shader", "datapack"].includes(kind) ? kind : "mod") as Kind;
      const r = await api.search({ text: q.trim(), kind: k === "modpack" ? "mod" : k, minecraft: null, loader: null, offset: 0, limit: 20 });
      hits = r.hits.filter((h) => h.source === where || h.others.some((o) => o.source === where)).slice(0, 8);
    } catch { hits = []; }
    finally { searching = false; }
  }
  const idOn = (h: Hit) => (h.source === where ? h.id : h.others.find((o) => o.source === where)?.id ?? h.id);
</script>

<div class="deps">
  {#each value as d, i}
    <div class="dep">
      <span class="name">{label(d)}</span>
      <span class="from">{sourceName(d.source)}</span>
      <select value={d.dependency_type} onchange={(e) => { const v = (e.target as HTMLSelectElement).value; value = value.map((x, n) => (n === i ? { ...x, dependency_type: v } : x)); }} aria-label={t("sourceTool.deps.type")}>
        {#each types as x}<option value={x}>{t(`sourceTool.deps.${x}`)}</option>{/each}
      </select>
      <m3e-icon-button aria-label={t("common.remove")} onclick={() => (value = value.filter((_, n) => n !== i))}><m3e-icon variant="rounded" name="close"></m3e-icon></m3e-icon-button>
    </div>
  {/each}
  <div class="add">
    <select bind:value={where} aria-label={t("sourceTool.deps.where")} onchange={() => (hits = null)}>
      <option value="here">{t("sourceTool.deps.thisSource")}</option>
      <option value="modrinth">Modrinth</option>
      <option value="curseforge">CurseForge</option>
    </select>
    {#if where === "here"}
      <select value="" onchange={(e) => { const id = (e.target as HTMLSelectElement).value; if (id) add(null, id, ""); (e.target as HTMLSelectElement).value = ""; }} aria-label={t("sourceTool.deps.pick")}>
        <option value="">{here.length ? t("sourceTool.deps.pick") : t("sourceTool.deps.noOthers")}</option>
        {#each here as p}<option value={p.project.id}>{p.project.title}</option>{/each}
      </select>
    {:else}
      <input bind:value={q} placeholder={t("sourceTool.deps.searchOn", { site: sourceName(where) })} onkeydown={(e) => { if (e.key === "Enter") { e.preventDefault(); search(); } }} />
      <m3e-button variant="tonal" size="small" disabled={searching || !q.trim()} onclick={search}>{t("common.search")}</m3e-button>
    {/if}
  </div>
  {#if hits}
    <ul class="hits">
      {#each hits as h}
        <li><button type="button" onclick={() => add(where, idOn(h), h.title)}>
          {#if h.icon}<img src={h.icon} alt="" />{/if}<span><b>{h.title}</b> <span class="from">{h.author}</span></span><m3e-icon variant="rounded" name="add"></m3e-icon>
        </button></li>
      {:else}<li class="st-note">{t("sourceTool.deps.noHits")}</li>{/each}
    </ul>
  {/if}
</div>

<style>
  .deps { display: flex; flex-direction: column; gap: 6px; }
  .dep { display: flex; align-items: center; gap: 8px; padding: 4px 4px 4px 14px; border-radius: 14px; background: var(--md-sys-color-surface-container); }
  .name { font-weight: 500; flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .from { font-size: 12px; color: var(--md-sys-color-on-surface-variant); }
  .add { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  select, input { font: inherit; font-size: 14px; height: 36px; padding: 0 10px; border-radius: 10px; border: 0; background: var(--md-sys-color-surface-container-highest); color: inherit; }
  .add input, .add select:last-of-type { flex: 1; min-width: 160px; }
  .hits { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 2px; }
  .hits button { width: 100%; display: flex; align-items: center; gap: 10px; padding: 6px 10px; border: 0; border-radius: 12px; background: none; color: inherit; font: inherit; font-size: 14px; cursor: pointer; text-align: left; }
  .hits button:hover { background: var(--md-sys-color-surface-container-high); }
  .hits span { flex: 1; }
  .hits img { width: 28px; height: 28px; border-radius: 8px; }
</style>
