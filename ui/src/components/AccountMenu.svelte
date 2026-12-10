<script lang="ts">
  // The profile picture at the bottom of the rail: switch accounts, add one, sign out, details.
  import { api } from "../lib/api";
  import { app, toast } from "../lib/state.svelte";
  import Head from "./Head.svelte";

  let active = $derived(app.accounts.accounts.find((a) => a.uuid === app.accounts.active));
  async function use(uuid: string) {
    if (uuid === app.accounts.active) return;
    try {
      app.accounts = await api.setActiveAccount(uuid);
      toast(`Playing as ${app.accounts.accounts.find((a) => a.uuid === uuid)?.name ?? "that account"}`);
    } catch (e) { toast(String(e), true); }
  }
  async function signOut(uuid: string) {
    const name = app.accounts.accounts.find((a) => a.uuid === uuid)?.name ?? "the account";
    try { app.accounts = await api.removeAccount(uuid); toast(`Signed out ${name}`); } catch (e) { toast(String(e), true); }
  }
</script>

<button class="me" title={active ? `Playing as ${active.name}. Click for accounts.` : "Sign in"} aria-label="Accounts">
  <m3e-menu-trigger for="account-menu">
    {#if active}<Head skin={active.skin_url} size={48} />{:else}<span class="in"><m3e-icon variant="rounded" name="login"></m3e-icon></span>{/if}
  </m3e-menu-trigger>
</button>
<m3e-menu id="account-menu" position-y="above">
  {#each app.accounts.accounts as a (a.uuid)}
    <m3e-menu-item onclick={() => use(a.uuid)} checked={a.uuid === app.accounts.active || undefined}>
      <span slot="icon" class="mini"><Head skin={a.skin_url} size={20} /></span>
      {a.name}
      {#if a.uuid === app.accounts.active}<m3e-icon variant="rounded" slot="trailing-icon" name="check"></m3e-icon>{/if}
    </m3e-menu-item>
  {/each}
  <m3e-menu-item onclick={() => (app.signingIn = true)}><m3e-icon variant="rounded" slot="icon" name="person_add"></m3e-icon>Add account…</m3e-menu-item>
  {#if app.accounts.accounts.length}
    <m3e-menu-item>
      <m3e-icon variant="rounded" slot="icon" name="logout"></m3e-icon>
      <m3e-menu-trigger for="signout-menu">Sign out</m3e-menu-trigger>
    </m3e-menu-item>
    <m3e-menu-item onclick={() => (app.accountsOpen = true)}><m3e-icon variant="rounded" slot="icon" name="manage_accounts"></m3e-icon>Account details…</m3e-menu-item>
  {/if}
</m3e-menu>
<m3e-menu id="signout-menu">
  {#each app.accounts.accounts as a (a.uuid)}
    <m3e-menu-item onclick={() => signOut(a.uuid)}>
      <span slot="icon" class="mini"><Head skin={a.skin_url} size={20} /></span>Sign out {a.name}
    </m3e-menu-item>
  {/each}
</m3e-menu>

<style>
  .me {
    width: 48px; height: 48px; border-radius: 16px; border: none; padding: 0; cursor: pointer; overflow: hidden;
    background: var(--md-sys-color-secondary-container); color: var(--md-sys-color-on-secondary-container);
    display: grid; place-items: center; transition: border-radius 300ms cubic-bezier(.2,1.4,.4,1);
  }
  .me:hover { border-radius: 24px; }
  .me m3e-menu-trigger { display: grid; place-items: center; width: 100%; height: 100%; }
  .in { display: grid; place-items: center; }
  .mini { display: inline-grid; border-radius: 4px; overflow: hidden; width: 20px; height: 20px; }
</style>
