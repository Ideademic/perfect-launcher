<script lang="ts">
  // What a shared pack's new version changes: content added, removed, updated; folders sent; version changes.
  import type { ShareChanges } from "../lib/api";
  import { formatList, t } from "../lib/i18n/index.svelte";

  let { changes, receiving = true }: { changes: ShareChanges; receiving?: boolean } = $props();
  const groups = $derived([
    { icon: "add_circle", label: t("sharing.changes.added"), items: changes.added },
    { icon: "upgrade", label: t("sharing.changes.updated"), items: changes.updated },
    { icon: "remove_circle", label: t("sharing.changes.removed"), items: changes.removed },
  ].filter((g) => g.items.length));
  let open = $state(false);
  const LIMIT = 6;
</script>

<div class="changes">
  {#if changes.minecraft}
    <div class="line"><m3e-icon variant="rounded" name="swap_vert"></m3e-icon>
      <span>{t("sharing.changes.minecraft", { from: changes.minecraft[0], to: changes.minecraft[1] })}</span></div>
  {/if}
  {#if changes.loader}
    <div class="line"><m3e-icon variant="rounded" name="swap_vert"></m3e-icon>
      <span>{t("sharing.changes.loader", { from: changes.loader[0], to: changes.loader[1] })}</span></div>
  {/if}
  {#each groups as g (g.icon)}
    <div class="line">
      <m3e-icon variant="rounded" name={g.icon}></m3e-icon>
      <span><strong>{g.label}</strong> {formatList(open ? g.items : g.items.slice(0, LIMIT))}{#if !open && g.items.length > LIMIT}
        <button class="more" onclick={() => (open = true)}>{t("sharing.changes.more", { count: g.items.length - LIMIT })}</button>{/if}</span>
    </div>
  {/each}
  {#if changes.folders.length}
    <div class="line"><m3e-icon variant="rounded" name="folder"></m3e-icon>
      <span>{receiving ? t("sharing.changes.foldersIn", { folders: formatList(changes.folders.map((f) => `${f}/`)) }) : t("sharing.changes.foldersOut", { folders: formatList(changes.folders.map((f) => `${f}/`)) })}</span></div>
  {/if}
  {#if !groups.length && !changes.minecraft && !changes.loader}
    <div class="line muted"><m3e-icon variant="rounded" name="tune"></m3e-icon><span>{t("sharing.changes.settingsOnly")}</span></div>
  {/if}
</div>

<style>
  .changes { display: flex; flex-direction: column; gap: 8px; font-size: 14px; line-height: 1.45; }
  .line { display: flex; gap: 10px; align-items: flex-start; --m3e-icon-size: 20px; }
  .line m3e-icon { color: var(--md-sys-color-primary); flex: none; margin-top: 1px; }
  .line strong { font-weight: 600; }
  .muted { color: var(--md-sys-color-on-surface-variant); }
  .more { font: inherit; color: var(--md-sys-color-primary); background: none; border: 0; padding: 0; cursor: pointer; font-weight: 600; }
</style>
