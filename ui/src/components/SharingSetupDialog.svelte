<script lang="ts">
  // First launch of sharing (or "Set up sharing"): pick a username; this makes the Nostr identity.
  import { api } from "../lib/api";
  import { app, refreshSharing, toast } from "../lib/state.svelte";
  import { t } from "../lib/i18n/index.svelte";
  import Modal from "./Modal.svelte";
  import Field from "./Field.svelte";

  let { onclose }: { onclose: () => void } = $props();
  let name = $state(app.accounts.accounts.find((a) => a.uuid === app.accounts.active)?.name ?? "");
  let busy = $state(false);

  async function setUp() {
    if (!name.trim()) return;
    busy = true;
    try {
      await api.sharingSetUsername(name.trim());
      await refreshSharing();
      toast(t("sharing.setup.ready"));
      onclose();
    } catch (e) { toast(String(e), true); busy = false; }
  }
  async function later() {
    try { await api.sharingSkipOnboarding(); await refreshSharing(); } catch { /* asked again next time */ }
    onclose();
  }
</script>

<Modal title={t("sharing.setup.title")} {busy} onclose={later} onsubmit={setUp} width={500}>
  <div class="hero"><m3e-icon variant="rounded" name="group" filled></m3e-icon></div>
  <p>{t("sharing.setup.intro")}</p>
  <ul>
    <li><m3e-icon variant="rounded" name="person_add"></m3e-icon><span>{t("sharing.setup.point1")}</span></li>
    <li><m3e-icon variant="rounded" name="send"></m3e-icon><span>{t("sharing.setup.point2")}</span></li>
    <li><m3e-icon variant="rounded" name="lock"></m3e-icon><span>{t("sharing.setup.point3")}</span></li>
  </ul>
  <Field label={t("sharing.username")} hint={t("sharing.usernameHint")}>
    <input bind:value={name} maxlength="32" autocomplete="off" placeholder={t("sharing.usernamePlaceholder")} />
  </Field>
  {#snippet actions()}
    <m3e-button variant="text" disabled={busy} onclick={later}>{t("sharing.setup.later")}</m3e-button>
    <m3e-button variant="filled" disabled={busy || !name.trim()} onclick={setUp}>{busy ? t("sharing.setup.working") : t("sharing.setup.start")}</m3e-button>
  {/snippet}
</Modal>

<style>
  .hero { display: grid; place-items: center; width: 64px; height: 64px; border-radius: 22px; align-self: center;
    background: var(--md-sys-color-primary-container); color: var(--md-sys-color-on-primary-container); --m3e-icon-size: 36px; }
  p { margin: 0; color: var(--md-sys-color-on-surface-variant); }
  ul { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 10px; }
  li { display: flex; gap: 12px; align-items: flex-start; --m3e-icon-size: 20px; }
  li m3e-icon { color: var(--md-sys-color-primary); flex: none; margin-top: 1px; }
</style>
