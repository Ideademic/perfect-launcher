<script lang="ts">
  // Problems the launcher's validator finds (errors stop a project from working; warnings don't).
  import type { SourceProblem } from "../lib/api";
  import { t } from "../lib/i18n/index.svelte";
  let { problems }: { problems: SourceProblem[] } = $props();
</script>

<ul>
  {#each problems as p}
    <li class={p.level}>
      <m3e-icon variant="rounded" name={p.level === "error" ? "error" : "warning"} title={p.level === "error" ? t("sourceTool.check.error") : t("sourceTool.check.warning")}></m3e-icon>
      <span><span class="file">{p.file}</span> {p.message}</span>
    </li>
  {/each}
</ul>

<style>
  ul { list-style: none; margin: 6px 0 0; padding: 0; display: flex; flex-direction: column; gap: 6px; font-size: 13px; line-height: 1.45; user-select: text; }
  li { display: flex; gap: 8px; align-items: flex-start; --m3e-icon-size: 18px; }
  .error m3e-icon { color: var(--md-sys-color-error); }
  .warning m3e-icon { color: var(--md-sys-color-tertiary); }
  .file { font: 12px ui-monospace, Menlo, monospace; color: var(--md-sys-color-on-surface-variant); }
</style>
