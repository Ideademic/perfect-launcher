<script lang="ts">
  // Every signed-in account with its details: switch, sign out, add another.
  import { api } from "../lib/api";
  import { app, toast } from "../lib/state.svelte";
  import { t } from "../lib/i18n/index.svelte";
  import Head from "./Head.svelte";
  import Modal from "./Modal.svelte";

  let { onclose }: { onclose: () => void } = $props();
  let confirm = $state<string | null>(null);
  async function use(uuid: string) {
    try { app.accounts = await api.setActiveAccount(uuid); } catch (e) { toast(String(e), true); }
  }
  async function signOut(uuid: string) {
    const name = app.accounts.accounts.find((a) => a.uuid === uuid)?.name ?? t("accounts.theAccount");
    confirm = null;
    try { app.accounts = await api.removeAccount(uuid); toast(t("accounts.signedOut", { name })); } catch (e) { toast(String(e), true); }
  }
</script>

<Modal title={t("accounts.title")} {onclose} width={520}>
  {#if app.accounts.accounts.length === 0}
    <p class="muted">{t("accounts.empty")}</p>
  {/if}
  <div class="list">
    {#each app.accounts.accounts as a (a.uuid)}
      {@const active = app.accounts.active === a.uuid}
      <div class="acct" class:active>
        <Head skin={a.skin_url} size={48} />
        <div class="text">
          <div class="name">{a.name}</div>
          <div class="sub">{active ? t("accounts.playingAsThis") : t("accounts.microsoftAccount")}</div>
          <div class="uuid" title={t("accounts.profileId")}>{a.uuid}</div>
        </div>
        {#if confirm === a.uuid}
          <m3e-button variant="text" size="small" onclick={() => (confirm = null)}>{t("accounts.keep")}</m3e-button>
          <m3e-button variant="filled" size="small" onclick={() => signOut(a.uuid)}>{t("accounts.signOut")}</m3e-button>
        {:else}
          {#if !active}<m3e-button variant="tonal" size="small" onclick={() => use(a.uuid)}>{t("accounts.use")}</m3e-button>{/if}
          <m3e-icon-button aria-label={t("accounts.signOutName", { name: a.name })} title={t("accounts.signOutName", { name: a.name })} onclick={() => (confirm = a.uuid)}><m3e-icon variant="rounded" name="logout"></m3e-icon></m3e-icon-button>
        {/if}
      </div>
    {/each}
  </div>
  <p class="muted small">{t("accounts.signOutNote")}</p>
  {#snippet actions()}
    <m3e-button variant="tonal" onclick={() => { onclose(); app.signingIn = true; }}><m3e-icon variant="rounded" slot="icon" name="person_add"></m3e-icon>{t("accounts.addAccount")}</m3e-button>
    <m3e-button variant="filled" onclick={onclose}>{t("common.done")}</m3e-button>
  {/snippet}
</Modal>

<style>
  .list { display: flex; flex-direction: column; gap: 8px; }
  .acct { display: flex; align-items: center; gap: 14px; padding: 10px 10px 10px 14px; border-radius: 20px; background: var(--md-sys-color-surface-container); }
  .acct.active { background: var(--md-sys-color-primary-container); color: var(--md-sys-color-on-primary-container); }
  .acct :global(.head) { border-radius: 10px; overflow: hidden; }
  .text { flex: 1; min-width: 0; }
  .name { font-size: 17px; font-weight: 500; }
  .sub { font-size: 13px; opacity: .8; }
  .uuid { font: 11px ui-monospace, Menlo, monospace; opacity: .6; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; user-select: text; }
  .muted { color: var(--md-sys-color-on-surface-variant); margin: 0; }
  .small { font-size: 12px; }
</style>
