<script lang="ts">
  // What friends need to add the source: its address, and for a private one a read-only token.
  import { t } from "../lib/i18n/index.svelte";
  import Modal from "../components/Modal.svelte";
  import TokenHelp from "./TokenHelp.svelte";
  import { tool, toast } from "./store.svelte";

  let { onclose }: { onclose: () => void } = $props();
  const s = tool.source!;
  const url = `https://github.com/${s.repo}`;
  const text = $derived(s.private ? t("sourceTool.share.textPrivate", { name: s.draft.meta.name, url }) : t("sourceTool.share.textPublic", { name: s.draft.meta.name, url }));
  async function copy() {
    try { await navigator.clipboard.writeText(text); toast(t("sourceTool.share.copied")); } catch (e) { toast(String(e), true); }
  }
</script>

<Modal title={t("sourceTool.share.title")} {onclose} onsubmit={copy} width={620}>
  <p class="st-note">{t("sourceTool.share.intro")}</p>
  <pre class="st-mono">{text}</pre>
  {#if s.private}
    <p class="st-note">{t("sourceTool.share.privateNote")}</p>
    <TokenHelp which="read" repo={s.repo} filesRepo={s.files_repo} />
  {/if}
  {#snippet actions()}
    <m3e-button variant="text" onclick={onclose}>{t("common.close")}</m3e-button>
    <m3e-button variant="filled" onclick={copy}><m3e-icon variant="rounded" slot="icon" name="content_copy"></m3e-icon>{t("sourceTool.share.copy")}</m3e-button>
  {/snippet}
</Modal>

<style>
  pre { margin: 0; padding: 12px 14px; border-radius: 16px; background: var(--md-sys-color-surface-container-highest); white-space: pre-wrap; font-size: 13px; }
</style>
