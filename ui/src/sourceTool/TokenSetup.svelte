<script lang="ts">
  // First run (or a refused token): paste a GitHub token with write access.
  import { api } from "../lib/api";
  import { t } from "../lib/i18n/index.svelte";
  import Field from "../components/Field.svelte";
  import TokenHelp from "./TokenHelp.svelte";
  import { tool } from "./store.svelte";

  let token = $state("");
  let busy = $state(false);
  let error = $state<string | null>(tool.accountError);

  async function check() {
    if (!token.trim() || busy) return;
    busy = true; error = null;
    try { tool.account = await api.toolSetToken(token.trim()); tool.accountError = null; token = ""; }
    catch (e) { error = String(e); }
    finally { busy = false; }
  }
</script>

<div class="page">
  <div class="intro">
    <m3e-icon variant="rounded" name="deployed_code" class="hero"></m3e-icon>
    <m3e-heading variant="headline" size="large" emphasized>Perfect Source Tool</m3e-heading>
    <p class="st-note">{t("sourceTool.token.intro")}</p>
  </div>
  <section>
    <h3>{t("sourceTool.token.title")}</h3>
    {#if tool.accountError}<p class="st-error">{t("sourceTool.token.refused")}</p>{/if}
    <form onsubmit={(e) => { e.preventDefault(); check(); }}>
      <Field label={t("sourceTool.token.label")} hint={t("sourceTool.token.hint")}>
        <input type="password" bind:value={token} placeholder="github_pat_…" autocomplete="off" spellcheck="false" />
      </Field>
      {#if error}<p class="st-error">{error}</p>{/if}
      <div class="actions">
        <m3e-button variant="filled" disabled={!token.trim() || busy} onclick={check}>{busy ? t("sourceTool.token.checking") : t("sourceTool.token.save")}</m3e-button>
      </div>
    </form>
  </section>
  <section>
    <TokenHelp />
  </section>
</div>

<style>
  .page { overflow: auto; padding: 40px 32px; display: flex; flex-direction: column; gap: 16px; align-items: center; }
  .intro, section { width: min(680px, 100%); }
  .intro { display: flex; flex-direction: column; gap: 8px; align-items: flex-start; }
  .hero { --m3e-icon-size: 48px; color: var(--md-sys-color-primary); }
  section { display: flex; flex-direction: column; gap: 14px; padding: 20px; border-radius: 28px; background: var(--md-sys-color-surface-container-low); }
  h3 { margin: 0; font-size: 16px; font-weight: 600; color: var(--md-sys-color-primary); }
  form { display: flex; flex-direction: column; gap: 12px; }
  .actions { display: flex; justify-content: flex-end; }
</style>
