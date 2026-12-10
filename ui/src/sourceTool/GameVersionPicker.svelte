<script lang="ts">
  // Minecraft versions of a version: the chosen ones as chips, and Mojang's list to pick from.
  import { onMount } from "svelte";
  import { api, type VersionItem } from "../lib/api";
  import { t } from "../lib/i18n/index.svelte";
  import Choice from "../components/Choice.svelte";

  let { value = $bindable() }: { value: string[] } = $props();
  let all = $state<VersionItem[]>([]);
  let open = $state(false);
  let show = $state<"release" | "all">("release");
  let q = $state("");
  onMount(async () => { all = await api.listVersions().catch(() => []); });
  const order = $derived(new Map(all.map((v, i) => [v.id, i])));
  /** Oldest first: by Mojang's order when both are known, else by number. */
  const cmp = (a: string, b: string) => {
    const x = order.get(a), y = order.get(b);
    if (x !== undefined && y !== undefined) return y - x;
    const n = (s: string) => s.split(".").map((p) => parseInt(p, 10) || 0);
    const [p, q] = [n(a), n(b)];
    for (let i = 0; i < Math.max(p.length, q.length); i++) if ((p[i] ?? 0) !== (q[i] ?? 0)) return (p[i] ?? 0) - (q[i] ?? 0);
    return 0;
  };
  const sorted = $derived([...value].sort(cmp));
  const list = $derived(all.filter((v) => (show === "all" || v.kind === "release" || value.includes(v.id)) && v.id.includes(q.trim())));
  const toggle = (id: string) => (value = value.includes(id) ? value.filter((x) => x !== id) : [...value, id]);
  /** Every release from `id` up to the newest one chosen (or the newest release). */
  function rangeTo(id: string) {
    const releases = all.filter((v) => v.kind === "release");
    const i = releases.findIndex((v) => v.id === id);
    const top = Math.min(...value.map((v) => releases.findIndex((r) => r.id === v)).filter((n) => n >= 0), i);
    value = [...new Set([...value, ...releases.slice(top, i + 1).map((v) => v.id)])];
  }
</script>

<div class="picker">
  <div class="st-chips">
    {#each sorted as v (v)}<button type="button" class="st-chip" onclick={() => toggle(v)} title={t("common.remove")}>{v}<m3e-icon variant="rounded" name="close"></m3e-icon></button>{/each}
    {#if !value.length}<span class="st-note">{t("sourceTool.version.noMinecraft")}</span>{/if}
    <button type="button" class="st-chip off" onclick={() => (open = !open)}><m3e-icon variant="rounded" name={open ? "expand_less" : "add"}></m3e-icon>{open ? t("sourceTool.version.doneChoosing") : t("sourceTool.version.chooseMinecraft")}</button>
    {#if value.length}<button type="button" class="st-chip off" onclick={() => (value = [])}>{t("sourceTool.version.clear")}</button>{/if}
  </div>
  {#if open}
    <div class="panel">
      <div class="bar">
        <Choice bind:value={show} label={t("sourceTool.version.show")} options={[{ value: "release", label: t("sourceTool.version.releases") }, { value: "all", label: t("sourceTool.version.withSnapshots") }]} />
        <input bind:value={q} placeholder={t("common.search")} aria-label={t("common.search")} />
      </div>
      <p class="st-note">{t("sourceTool.version.rangeHint")}</p>
      <div class="grid">
        {#each list as v (v.id)}
          <button type="button" class="st-chip" class:off={!value.includes(v.id)} onclick={(e) => (e.shiftKey && v.kind === "release" ? rangeTo(v.id) : toggle(v.id))}>{v.id}</button>
        {/each}
      </div>
    </div>
  {/if}
</div>

<style>
  .picker { display: flex; flex-direction: column; gap: 8px; }
  .panel { display: flex; flex-direction: column; gap: 8px; padding: 12px; border-radius: 16px; background: var(--md-sys-color-surface-container); }
  .bar { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  .bar input { font: inherit; font-size: 14px; height: 36px; padding: 0 12px; border-radius: 12px; border: 0; background: var(--md-sys-color-surface-container-highest); color: inherit; flex: 1; min-width: 120px; }
  .grid { display: flex; flex-wrap: wrap; gap: 6px; max-height: 200px; overflow: auto; }
</style>
