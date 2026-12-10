<script lang="ts">
  // The token's GitHub account, with "Change token" and "Forget token".
  import { api, openUrl } from "../lib/api";
  import { t } from "../lib/i18n/index.svelte";
  import { tool, toast } from "./store.svelte";

  async function forget() {
    try { await api.toolForgetToken(); tool.account = null; tool.source = null; toast(t("sourceTool.account.forgotten")); } catch (e) { toast(String(e), true); }
  }
  const kind = $derived(tool.account?.scopes ? t("sourceTool.account.classic", { scopes: tool.account.scopes.join(", ") || "–" }) : t("sourceTool.account.fineGrained"));
</script>

{#if tool.account}
  {@const a = tool.account}
  <button class="me" title={kind}>
    <m3e-menu-trigger for="tool-account-menu">
      {#if a.avatar_url}<img src={a.avatar_url} alt="" />{:else}<m3e-icon variant="rounded" name="account_circle"></m3e-icon>{/if}
      <span class="who">{a.login}</span>
      <m3e-icon variant="rounded" name="expand_more"></m3e-icon>
    </m3e-menu-trigger>
  </button>
  <m3e-menu id="tool-account-menu">
    <m3e-menu-item disabled><m3e-icon variant="rounded" slot="icon" name="key"></m3e-icon>{kind}</m3e-menu-item>
    {#if a.html_url}<m3e-menu-item onclick={() => openUrl(a.html_url!)}><m3e-icon variant="rounded" slot="icon" name="open_in_new"></m3e-icon>{t("sourceTool.account.profile")}</m3e-menu-item>{/if}
    <m3e-menu-item onclick={() => { tool.account = null; tool.source = null; }}><m3e-icon variant="rounded" slot="icon" name="swap_horiz"></m3e-icon>{t("sourceTool.account.change")}</m3e-menu-item>
    <m3e-menu-item onclick={forget}><m3e-icon variant="rounded" slot="icon" name="key_off"></m3e-icon>{t("sourceTool.account.forget")}</m3e-menu-item>
  </m3e-menu>
{/if}

<style>
  .me { border: 0; padding: 0; background: var(--md-sys-color-surface-container-high); color: inherit; border-radius: 20px; cursor: pointer; font: inherit; flex: none; }
  .me m3e-menu-trigger { display: flex; align-items: center; gap: 8px; height: 40px; padding: 0 8px 0 4px; }
  img { width: 32px; height: 32px; border-radius: 50%; }
  .who { font-size: 14px; font-weight: 500; max-width: 160px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
</style>
