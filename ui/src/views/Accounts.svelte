<script lang="ts">
  import { api, openUrl, type DeviceCode } from "../lib/api";
  import { app, toast } from "../lib/state.svelte";
  import Head from "../components/Head.svelte";

  let code = $state<DeviceCode | null>(null);
  let starting = $state(false);
  let copied = $state(false);

  async function signIn() {
    starting = true;
    try {
      const dc = await api.beginSignIn();
      code = dc;
      await navigator.clipboard.writeText(dc.user_code).then(() => (copied = true)).catch(() => {});
      // Open the plain page, not ?otc=CODE: Microsoft refuses the prefilled
      // link with a "first party application" consent error.
      await openUrl(dc.verification_uri);
      app.accounts = await api.finishSignIn(dc);
      toast("Signed in");
    } catch (e) {
      toast(String(e), true);
    } finally {
      code = null; starting = false; copied = false;
    }
  }
</script>

<div class="page">
  <header data-tauri-drag-region>
    <m3e-heading variant="headline" size="large" emphasized>Accounts</m3e-heading>
  </header>

  <div class="body">
    {#if code}
      <div class="signin">
        <m3e-loading-indicator variant="contained"></m3e-loading-indicator>
        <h3>Finish signing in in your browser</h3>
        <p>We opened microsoft.com/link. Paste this code there:</p>
        <button class="code" onclick={() => { navigator.clipboard.writeText(code!.user_code); copied = true; }}>{code.user_code}</button>
        <p class="muted">{copied ? "Copied to your clipboard." : "Click the code to copy it."} This window updates by itself when you're done.</p>
        <m3e-button variant="text" onclick={() => openUrl(code!.verification_uri)}>Open the page again</m3e-button>
      </div>
    {/if}

    <div class="list">
      {#each app.accounts.accounts as a (a.uuid)}
        {@const active = app.accounts.active === a.uuid}
        <div class="acct" class:active>
          <Head skin={a.skin_url} size={56} />
          <div class="text">
            <div class="name">{a.name}</div>
            <div class="sub">{active ? "Playing as this account" : "Microsoft account"}</div>
          </div>
          {#if !active}
            <m3e-button variant="tonal" size="small" onclick={async () => (app.accounts = await api.setActiveAccount(a.uuid))}>Use</m3e-button>
          {/if}
          <m3e-icon-button aria-label="Sign out {a.name}" onclick={async () => (app.accounts = await api.removeAccount(a.uuid))}><m3e-icon variant="rounded" name="logout"></m3e-icon></m3e-icon-button>
        </div>
      {/each}
    </div>

    {#if !code}
      <m3e-button variant={app.accounts.accounts.length ? "tonal" : "filled"} size="large" disabled={starting} onclick={signIn}>
        <m3e-icon variant="rounded" slot="icon" name="add"></m3e-icon>{app.accounts.accounts.length ? "Add another account" : "Sign in with Microsoft"}
      </m3e-button>
      <p class="muted small">Sign-in happens on microsoft.com in your own browser. Perfect Launcher never sees your password and doesn't register any link handlers, so other apps' sign-ins keep working.</p>
    {/if}
  </div>
</div>

<style>
  .page { height: 100%; overflow: auto; }
  header { padding: 28px 28px 12px; }
  .body { padding: 8px 28px 28px; display: flex; flex-direction: column; gap: 16px; align-items: flex-start; max-width: 680px; }
  .list { display: flex; flex-direction: column; gap: 8px; width: 100%; }
  .acct { display: flex; align-items: center; gap: 16px; padding: 12px 12px 12px 16px; border-radius: 24px; background: var(--md-sys-color-surface-container-low); }
  .acct.active { background: var(--md-sys-color-primary-container); color: var(--md-sys-color-on-primary-container); }
  .acct :global(.head) { border-radius: 12px; overflow: hidden; }
  .text { flex: 1; }
  .name { font-size: 18px; font-weight: 500; }
  .sub { font-size: 14px; opacity: .8; }
  .signin {
    width: 100%; padding: 28px; border-radius: 28px; text-align: center;
    background: var(--md-sys-color-secondary-container); color: var(--md-sys-color-on-secondary-container);
    display: flex; flex-direction: column; align-items: center; gap: 8px; animation: rise 400ms cubic-bezier(.2,1.3,.4,1);
  }
  @keyframes rise { from { opacity: 0; transform: translateY(16px) scale(.97); } }
  h3 { margin: 8px 0 0; font-size: 22px; font-weight: 500; }
  p { margin: 0; }
  .code {
    font: 600 36px/1 ui-monospace, "SF Mono", Menlo, monospace; letter-spacing: .12em; cursor: pointer;
    padding: 16px 28px; border: 0; border-radius: 20px; margin: 8px 0;
    background: var(--md-sys-color-surface); color: var(--md-sys-color-primary);
    transition: border-radius 300ms cubic-bezier(.2,1.4,.4,1);
  }
  .code:hover { border-radius: 32px; }
  .muted { color: var(--md-sys-color-on-surface-variant); }
  .signin .muted { color: inherit; opacity: .8; }
  .small { font-size: 13px; max-width: 520px; }
</style>
