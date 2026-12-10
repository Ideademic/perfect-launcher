<script lang="ts">
  // The source's recent commits.
  import { onMount } from "svelte";
  import { api, openUrl, type GhCommit } from "../lib/api";
  import { formatAgo, t } from "../lib/i18n/index.svelte";
  import Modal from "../components/Modal.svelte";

  let { onclose }: { onclose: () => void } = $props();
  let commits = $state<GhCommit[] | null>(null);
  let error = $state<string | null>(null);
  onMount(async () => { try { commits = await api.toolHistory(); } catch (e) { error = String(e); } });
</script>

<Modal title={t("sourceTool.history.title")} {onclose} width={620}>
  {#if error}<p class="st-error">{error}</p>
  {:else if !commits}<m3e-loading-indicator></m3e-loading-indicator>
  {:else}
    <ul>
      {#each commits as c (c.sha)}
        <li>
          <span class="msg">{c.message.split("\n")[0]}</span>
          <span class="sub">{c.author}{c.date ? ` · ${formatAgo(c.date)}` : ""}</span>
          {#if c.html_url}<button class="st-link sha" onclick={() => openUrl(c.html_url)}>{c.sha.slice(0, 7)}</button>{:else}<span class="sha">{c.sha.slice(0, 7)}</span>{/if}
        </li>
      {:else}
        <li class="st-note">{t("sourceTool.history.none")}</li>
      {/each}
    </ul>
  {/if}
  {#snippet actions()}<m3e-button variant="text" onclick={onclose}>{t("common.close")}</m3e-button>{/snippet}
</Modal>

<style>
  ul { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 4px; }
  li { display: grid; grid-template-columns: 1fr auto; gap: 2px 12px; padding: 8px 12px; border-radius: 14px; background: var(--md-sys-color-surface-container); }
  .msg { font-weight: 500; overflow-wrap: anywhere; }
  .sub { grid-column: 1; font-size: 12px; color: var(--md-sys-color-on-surface-variant); }
  .sha { grid-row: 1 / 3; grid-column: 2; align-self: center; font: 12px ui-monospace, Menlo, monospace; }
</style>
