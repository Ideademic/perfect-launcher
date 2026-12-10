<script lang="ts">
  import { onMount } from "svelte";
  import { app, init, refreshInstances, toast } from "./lib/state.svelte";
  import { api, inTauri } from "./lib/api";
  import Library from "./views/Library.svelte";
  import Accounts from "./views/Accounts.svelte";
  import Settings from "./views/Settings.svelte";
  import Browse from "./views/Browse.svelte";
  import Skins from "./views/Skins.svelte";
  import Head from "./components/Head.svelte";
  import JavaPrompt from "./components/JavaPrompt.svelte";
  import UpdateBanner from "./components/UpdateBanner.svelte";
  import { startupCheck, bannerShown } from "./lib/updates.svelte";

  let ready = $state(false);
  onMount(async () => {
    await init(); ready = true;
    startupCheck();
    // Drop a .mrpack or CurseForge .zip anywhere on the window to import it.
    if (inTauri) {
      const { getCurrentWebview } = await import("@tauri-apps/api/webview");
      getCurrentWebview().onDragDropEvent(async (ev) => {
        if (ev.payload.type === "over") dropping = true;
        else if (ev.payload.type === "leave") dropping = false;
        else if (ev.payload.type === "drop") {
          dropping = false;
          for (const path of ev.payload.paths.filter((p) => /\.(mrpack|zip)$/i.test(p))) {
            toast("Importing modpack…");
            try {
              const r = await api.importModpackFile(path);
              await refreshInstances();
              app.view = "library"; app.selected = r.instance.id;
              toast(r.manual.length ? `${r.instance.name} imported. ${r.manual.length} file(s) must be downloaded from CurseForge's site.` : `${r.instance.name} imported`);
            } catch (e) { toast(String(e), true); }
          }
        }
      });
    }
  });
  let dropping = $state(false);

  const nav = [
    { id: "library", label: "Library", icon: "stacks" },
    { id: "browse", label: "Browse", icon: "explore" },
    { id: "skins", label: "Skins", icon: "checkroom" },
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
      {:else if app.view === "skins"}
        <Skins />
      {:else if app.view === "accounts"}
        <Accounts />
      {:else}
        <Settings />
      {/if}
    </main>
  </div>
  {#if app.needsJava}
    <JavaPrompt need={app.needsJava} />
  {/if}
  {#if dropping}
    <div class="drop"><m3e-icon variant="rounded" name="move_to_inbox"></m3e-icon>Drop a modpack to import it</div>
  {/if}
  <UpdateBanner />
  {#if app.toast}
    <div class="toast" class:error={app.toast.error} class:raised={bannerShown()} role="status">
      <span>{app.toast.text}</span>
      {#if app.toast.action}
        {@const a = app.toast.action}
        <m3e-button variant="text" size="small" class="toast-action" onclick={() => { const run = a.run; app.toast = null; run(); }}>{a.label}</m3e-button>
      {/if}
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
  .toast-action { --m3e-text-button-label-text-color: var(--md-sys-color-inverse-primary); --m3e-text-button-hover-label-text-color: var(--md-sys-color-inverse-primary); --m3e-text-button-focus-label-text-color: var(--md-sys-color-inverse-primary); flex: none; }
  .toast.error .toast-action { --m3e-text-button-label-text-color: currentColor; --m3e-text-button-hover-label-text-color: currentColor; --m3e-text-button-focus-label-text-color: currentColor; }
  .toast.raised { bottom: 108px; }
  .toast.error { background: var(--md-sys-color-error-container); color: var(--md-sys-color-on-error-container); }
  .drop {
    position: fixed; inset: 16px; border-radius: 32px; border: 3px dashed var(--md-sys-color-primary);
    background: color-mix(in srgb, var(--md-sys-color-primary-container) 85%, transparent); color: var(--md-sys-color-on-primary-container);
    display: grid; place-content: center; justify-items: center; gap: 12px; font-size: 22px; font-weight: 500; --m3e-icon-size: 56px; z-index: 20;
  }
  @keyframes pop { from { transform: translate(-50%, 24px) scale(.95); opacity: 0; } }
</style>
