<script lang="ts">
  import { onMount } from "svelte";
  import { app, init } from "./lib/state.svelte";
  import Library from "./views/Library.svelte";
  import Accounts from "./views/Accounts.svelte";
  import Settings from "./views/Settings.svelte";
  import Browse from "./views/Browse.svelte";
  import Head from "./components/Head.svelte";

  let ready = $state(false);
  onMount(async () => { await init(); ready = true; });

  const nav = [
    { id: "library", label: "Library", icon: "stacks" },
    { id: "browse", label: "Browse", icon: "explore" },
    { id: "accounts", label: "Accounts", icon: "account_circle" },
    { id: "settings", label: "Settings", icon: "settings" },
  ] as const;

  let activeAccount = $derived(app.accounts.accounts.find((a) => a.uuid === app.accounts.active));
</script>

<m3e-theme color={app.settings?.accent ?? "#3d7a4f"} scheme={app.settings?.scheme ?? "auto"} motion="expressive">
  <div class="shell">
    <aside class="rail" data-tauri-drag-region>
      <div class="traffic-space" data-tauri-drag-region></div>
      <m3e-nav-rail>
        {#each nav as item}
          <m3e-nav-item selected={app.view === item.id} onclick={() => (app.view = item.id)} role="link" tabindex="0">
            <m3e-icon variant="rounded" slot="icon" name={item.icon}></m3e-icon>
            <m3e-icon variant="rounded" slot="selected-icon" name={item.icon} filled></m3e-icon>
            {item.label}
          </m3e-nav-item>
        {/each}
      </m3e-nav-rail>
      <div class="spacer" data-tauri-drag-region></div>
      <button class="me" onclick={() => (app.view = "accounts")} title={activeAccount ? `Playing as ${activeAccount.name}` : "Sign in"}>
        {#if activeAccount}
          <Head skin={activeAccount.skin_url} size={48} />
        {:else}
          <m3e-icon variant="rounded" name="login"></m3e-icon>
        {/if}
      </button>
    </aside>
    <main class="content">
      {#if !ready}
        <div class="center"><m3e-loading-indicator></m3e-loading-indicator></div>
      {:else if app.view === "library"}
        <Library />
      {:else if app.view === "browse"}
        <Browse />
      {:else if app.view === "accounts"}
        <Accounts />
      {:else}
        <Settings />
      {/if}
    </main>
  </div>
  {#if app.toast}
    <div class="toast" class:error={app.toast.error} role="status">
      <span>{app.toast.text}</span>
      <m3e-icon-button onclick={() => (app.toast = null)} aria-label="Dismiss"><m3e-icon variant="rounded" name="close"></m3e-icon></m3e-icon-button>
    </div>
  {/if}
</m3e-theme>

<style>
  .shell {
    display: grid;
    grid-template-columns: 96px 1fr;
    height: 100vh;
    background: var(--md-sys-color-surface-container);
    color: var(--md-sys-color-on-surface);
  }
  .rail { display: flex; flex-direction: column; align-items: center; padding-bottom: 16px; }
  .traffic-space { height: 44px; width: 100%; }
  .spacer { flex: 1; width: 100%; }
  m3e-nav-rail { --m3e-nav-bar-container-color: transparent; }
  .me {
    width: 48px; height: 48px; border-radius: 16px; border: none; padding: 0; cursor: pointer; overflow: hidden;
    background: var(--md-sys-color-secondary-container); color: var(--md-sys-color-on-secondary-container);
    display: grid; place-items: center; transition: border-radius 300ms cubic-bezier(.2,1.4,.4,1);
  }
  .me:hover { border-radius: 24px; }
  .me img { width: 100%; height: 100%; image-rendering: pixelated; }
  .content {
    background: var(--md-sys-color-surface);
    border-radius: 28px 0 0 0;
    margin-top: 8px;
    overflow: hidden;
    display: flex; flex-direction: column;
  }
  .center { flex: 1; display: grid; place-items: center; }
  .toast {
    position: fixed; left: 50%; bottom: 24px; transform: translateX(-50%);
    display: flex; align-items: center; gap: 8px; max-width: 560px;
    padding: 6px 6px 6px 20px; border-radius: 16px;
    background: var(--md-sys-color-inverse-surface); color: var(--md-sys-color-inverse-on-surface);
    box-shadow: 0 6px 24px rgb(0 0 0 / .25);
    animation: pop 350ms cubic-bezier(.2,1.4,.4,1);
    --m3e-icon-button-icon-color: var(--md-sys-color-inverse-on-surface);
  }
  .toast.error { background: var(--md-sys-color-error-container); color: var(--md-sys-color-on-error-container); }
  @keyframes pop { from { transform: translate(-50%, 24px) scale(.95); opacity: 0; } }
</style>
