<script lang="ts">
  import type { Instance } from "../../lib/api";
  import { app, toast, showLastCrash } from "../../lib/state.svelte";

  let { instance }: { instance: Instance } = $props();
  let logEl = $state<HTMLElement>();
  let logs = $derived(app.logs[instance.id] ?? []);
  $effect(() => { logs.length; if (logEl) queueMicrotask(() => logEl!.scrollTo({ top: logEl!.scrollHeight })); });
  function copyLog() { navigator.clipboard.writeText(logs.join("\n")); toast("Log copied"); }
</script>

  <div class="log" bind:this={logEl}>
    {#if logs.length === 0}
      <div class="nolog">The game's log appears here while it runs.</div>
    {:else}
      {#each logs as line}<div class:err={line.includes("ERROR") || line.startsWith("[stderr]")} class:warn={line.includes("WARN")}>{line}</div>{/each}
    {/if}
  </div>
<div class="logbar">
  {#if !app.crashOpen[instance.id]}
    <m3e-button variant="text" size="small" onclick={() => showLastCrash(instance.id)}><m3e-icon variant="rounded" slot="icon" name="bug_report"></m3e-icon>Last crash</m3e-button>
  {/if}
  {#if logs.length}<m3e-button variant="text" size="small" onclick={copyLog}><m3e-icon variant="rounded" slot="icon" name="content_copy"></m3e-icon>Copy log</m3e-button>{/if}
</div>

<style>
  .log {
    flex: 1; overflow: auto; border-radius: 20px; padding: 12px 14px;
    background: var(--md-sys-color-surface-container-lowest);
    font: 12px/1.5 ui-monospace, "SF Mono", Menlo, monospace; user-select: text; white-space: pre-wrap; word-break: break-all;
  }
  .log .err { color: var(--md-sys-color-error); }
  .log .warn { color: var(--md-sys-color-tertiary); }
  .logbar { display: flex; justify-content: flex-end; align-items: center; gap: 8px; margin-top: -8px; }
</style>
