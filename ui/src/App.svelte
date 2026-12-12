<script lang="ts">
  import { onMount } from "svelte";
  import { app, init, launch, leaveInstanceMode, refreshInstances, toast } from "./lib/state.svelte";
  import { api, inTauri, type Dropped, type Kind } from "./lib/api";
  import { packReady } from "./lib/instanceActions";
  import { launcherLook, loadSources, reviewImport, sources } from "./lib/sources.svelte";
  import { provideSourceLook } from "./lib/sourceLook";
  import ImportSourcesDialog from "./components/ImportSourcesDialog.svelte";
  import { t } from "./lib/i18n/index.svelte";
  import { looks } from "./lib/a11yPrefs.svelte";
  import DropDialog from "./components/DropDialog.svelte";
  import Library from "./views/Library.svelte";
  import Settings from "./views/Settings.svelte";
  import Browse from "./views/Browse.svelte";
  // Skins pulls in three.js for the 3D preview: load it only when the view is opened.
  const loadSkins = () => import("./views/Skins.svelte");
  // Sharing's dialogs load when first shown.
  const loadSharingSetup = () => import("./components/SharingSetupDialog.svelte");
  const loadShareUpdate = () => import("./components/ShareUpdateDialog.svelte");
  // Horizon's native mod build prompt.
  const loadNativeBuild = () => import("./components/NativeBuildDialog.svelte");
  // Mods the loader would refuse (Play), and the inbox panel.
  const loadModProblems = () => import("./components/ModProblemsDialog.svelte");
  const loadInbox = () => import("./components/InboxPanel.svelte");
  import { inbox, inboxUnread, startInbox } from "./lib/inbox.svelte";
  const unread = $derived(inboxUnread());
  import AccountMenu from "./components/AccountMenu.svelte";
  import SignInDialog from "./components/SignInDialog.svelte";
  import AccountsDialog from "./components/AccountsDialog.svelte";
  import JavaPrompt from "./components/JavaPrompt.svelte";
  import UpdateBanner from "./components/UpdateBanner.svelte";
  import { startupCheck, bannerShown } from "./lib/updates.svelte";

  // Source badges, version lists and project pages read names, colors and priority from Settings → Sources.
  provideSourceLook(launcherLook);
  let ready = $state(false);
  onMount(async () => {
    await init(); ready = true;
    startInbox();
    loadSources();
    startupCheck();
    if (inTauri) {
      const { getCurrentWebview } = await import("@tauri-apps/api/webview");
      getCurrentWebview().onDragDropEvent((ev) => {
        const p = ev.payload;
        if (p.type === "enter" || p.type === "over") { dropping = true; app.dropTarget = rowAt(p.position.x, p.position.y); }
        else if (p.type === "leave") { dropping = false; app.dropTarget = null; }
        else if (p.type === "drop") {
          const target = rowAt(p.position.x, p.position.y);
          dropping = false; app.dropTarget = null;
          handleDrop(p.paths, target);
        }
      });
    } else {
      // Browser (mock): try it from the console with __mockDrop(["~/Downloads/sodium.jar"], "survival").
      (window as unknown as { __mockDrop: typeof handleDrop }).__mockDrop = handleDrop;
    }
  });

  /** The Library row under a drag position (physical pixels from Tauri). */
  function rowAt(x: number, y: number): string | null {
    const r = window.devicePixelRatio || 1;
    const el = document.elementFromPoint(x / r, y / r)?.closest("[data-instance]") as HTMLElement | null;
    return el?.dataset.instance ?? null;
  }

  /** Dropped files: modpacks become new instances; other content goes into the instance it was
   *  dropped on (or the open one), sorted into folders by what's inside; ask when that's unclear. */
  async function handleDrop(paths: string[], target: string | null = null) {
    if (!paths.length) return;
    let items: Dropped[];
    try { items = await api.classifyDropped(paths); } catch (e) { toast(String(e), true); return; }
    for (const pack of items.filter((d) => d.kind === "modpack")) {
      toast(t("app.importingPack", { name: pack.name }));
      try {
        const r = await api.importModpackFile(pack.path);
        await refreshInstances();
        app.view = "library"; app.selected = r.instance.id;
        packReady(r.instance, "imported", r.manual.length, launch);
        reviewImport(r);
      } catch (e) { toast(String(e), true); }
    }
    const content = items.filter((d) => d.kind !== "modpack");
    if (!content.length) return;
    const into = target ?? (app.view === "library" ? app.selected : null);
    if (into && content.every((d) => d.kind)) addFiles(into, content.map((d) => ({ path: d.path, kind: d.kind as Kind })));
    else if (!app.instances.length) toast(t("app.createFirst"), true);
    else askDrop = { files: content, target: into };
  }

  async function addFiles(id: string, files: { path: string; kind: Kind }[]) {
    askDrop = null;
    const inst = app.instances.find((i) => i.id === id);
    try {
      const r = await api.addContentFiles(id, files);
      for (const p of r.problems) toast(p, true);
      if (r.added.length) {
        app.contentAdded[id] = (app.contentAdded[id] ?? 0) + 1;
        const instance = inst?.name ?? id;
        toast(r.added.length === 1 ? t("app.addedFile", { file: r.added[0].split("/").pop() ?? "", instance }) : t("app.addedFiles", { count: r.added.length, instance }), false,
          app.view === "library" && app.selected === id ? undefined : { label: t("common.open"), run: () => { app.view = "library"; app.selected = id; } });
      }
    } catch (e) { toast(String(e), true); }
  }
  let askDrop = $state<{ files: Dropped[]; target: string | null } | null>(null);
  let dropName = $derived(app.dropTarget ? app.instances.find((i) => i.id === app.dropTarget)?.name : app.view === "library" && app.selected ? app.instances.find((i) => i.id === app.selected)?.name : null);
  let dropping = $state(false);

  /** The rail: Browse opened from it isn't for any instance (and a second click leaves a project page). */
  function openView(id: typeof app.view) {
    if (id === "browse") {
      if (app.view === "browse") app.browse.project = null;
      else leaveInstanceMode();
    }
    app.view = id;
  }

  const nav = [
    { id: "library", icon: "stacks" },
    { id: "browse", icon: "explore" },
    { id: "skins", icon: "checkroom" },
    { id: "settings", icon: "settings" },
  ] as const;

  const look = $derived(looks(app.settings));
</script>

<m3e-theme color={app.settings?.accent ?? "#3d7a4f"} scheme={app.settings?.scheme ?? "auto"} strong-focus
           motion={look.motion === "reduced" ? "standard" : "expressive"} contrast={look.contrast}
           data-motion={look.motion} data-contrast={look.contrast}>
  <div class="shell">
    <aside class="rail" data-tauri-drag-region>
      <div class="traffic-space" data-tauri-drag-region></div>
      <m3e-nav-rail aria-label={t("nav.label")}>
        {#each nav as item}
          <m3e-nav-item selected={app.view === item.id} onclick={() => openView(item.id)}>
            <m3e-icon variant="rounded" slot="icon" name={item.icon}></m3e-icon>
            <m3e-icon variant="rounded" slot="selected-icon" name={item.icon} filled></m3e-icon>
            {t(`nav.${item.id}`)}
          </m3e-nav-item>
        {/each}
      </m3e-nav-rail>
      <div class="spacer" data-tauri-drag-region></div>
      <div class="bell" data-inbox-bell>
        <m3e-icon-button onclick={() => (inbox.open = !inbox.open)} aria-haspopup="dialog" aria-expanded={inbox.open}
          aria-label={unread ? t("inbox.bellUnread", { count: unread }) : t("inbox.bell")} title={t("inbox.bell")}>
          <m3e-icon variant="rounded" name={unread ? "notifications_unread" : "notifications"} filled={inbox.open}></m3e-icon>
        </m3e-icon-button>
        {#if unread}<span class="bell-count" aria-hidden="true">{unread > 9 ? "9+" : unread}</span>{/if}
      </div>
      <AccountMenu />
    </aside>
    <main class="content">
      {#if !ready}
        <div class="center"><m3e-loading-indicator></m3e-loading-indicator></div>
      {:else if app.view === "library"}
        <Library />
      {:else if app.view === "browse"}
        <Browse />
      {:else if app.view === "skins"}
        {#await loadSkins()}
          <div class="center"><m3e-loading-indicator></m3e-loading-indicator></div>
        {:then { default: Skins }}
          <Skins />
        {/await}
      {:else}
        <Settings />
      {/if}
    </main>
  </div>
  {#if app.signingIn}
    <SignInDialog onclose={() => (app.signingIn = false)} />
  {/if}
  {#if app.accountsOpen}
    <AccountsDialog onclose={() => (app.accountsOpen = false)} />
  {/if}
  {#if sources.review}
    <ImportSourcesDialog review={sources.review} onclose={() => (sources.review = null)} />
  {/if}
  {#if app.sharingSetup}
    {#await loadSharingSetup() then { default: SharingSetupDialog }}
      <SharingSetupDialog onclose={() => (app.sharingSetup = false)} />
    {/await}
  {/if}
  {#if app.shareUpdate}
    {@const u = app.shareUpdate}
    {#await loadShareUpdate() then { default: ShareUpdateDialog }}
      {#key u.id}<ShareUpdateDialog id={u.id} play={u.play} quickPlay={u.quickPlay} onclose={() => (app.shareUpdate = null)} />{/key}
    {/await}
  {/if}
  {#if app.needsJava}
    <JavaPrompt need={app.needsJava} />
  {/if}
  {#if app.modProblems}
    {@const mp = app.modProblems}
    {#await loadModProblems() then { default: ModProblemsDialog }}
      {#key mp}<ModProblemsDialog id={mp.id} quickPlay={mp.quickPlay} report={mp.report} />{/key}
    {/await}
  {/if}
  {#if inbox.open}
    {#await loadInbox() then { default: InboxPanel }}<InboxPanel />{/await}
  {/if}
  {#if app.nativeBuild}
    {@const nb = app.nativeBuild}
    {#await loadNativeBuild() then { default: NativeBuildDialog }}
      {#key nb}<NativeBuildDialog id={nb} rebuild={app.nativeRebuild} />{/key}
    {/await}
  {/if}
  {#if dropping}
    <div class="drop" class:slim={!!app.dropTarget}>
      <div class="drop-card">
        <m3e-icon variant="rounded" name="move_to_inbox"></m3e-icon>
        {#if dropName}{t("app.dropToAdd", { name: dropName })}<span>{t("app.dropToAddHint")}</span>
        {:else}{t("app.dropPack")}<span>{t("app.dropPackHint")}</span>{/if}
      </div>
    </div>
  {/if}
  {#if askDrop}
    <DropDialog files={askDrop.files} target={askDrop.target} onadd={addFiles} onclose={() => (askDrop = null)} />
  {/if}
  <UpdateBanner />
  {#if app.toast}
    <div class="toast" class:error={app.toast.error} class:raised={bannerShown()} role={app.toast.error ? "alert" : "status"}>
      <span>{app.toast.text}</span>
      {#if app.toast.action}
        {@const a = app.toast.action}
        <m3e-button variant="text" size="small" class="toast-action" onclick={() => { const run = a.run; app.toast = null; run(); }}>{a.label}</m3e-button>
      {/if}
      {#if app.toast.action2}
        {@const a = app.toast.action2}
        <m3e-button variant="text" size="small" class="toast-action" onclick={() => { const run = a.run; app.toast = null; run(); }}>{a.label}</m3e-button>
      {/if}
      <m3e-icon-button onclick={() => (app.toast = null)} aria-label={t("common.dismiss")}><m3e-icon variant="rounded" name="close"></m3e-icon></m3e-icon-button>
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
  /* The inbox bell: a plain dot with the unread count (no badge component). */
  .bell { position: relative; margin-bottom: 8px; }
  .bell-count {
    position: absolute; top: 2px; right: 0; min-width: 16px; height: 16px; padding: 0 4px; box-sizing: border-box; border-radius: 8px;
    background: var(--md-sys-color-error); color: var(--md-sys-color-on-error); font-size: 10px; font-weight: 600; line-height: 16px; text-align: center;
    pointer-events: none;
  }
  m3e-nav-rail { --m3e-nav-bar-container-color: transparent; }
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
    position: fixed; inset: 16px; border-radius: 32px; border: 3px dashed var(--md-sys-color-primary); pointer-events: none;
    background: color-mix(in srgb, var(--md-sys-color-primary-container) 55%, transparent); color: var(--md-sys-color-on-primary-container);
    display: grid; place-content: end center; padding-bottom: 32px; z-index: 20;
  }
  /* Over a Library row: let the row's highlight show through. */
  .drop.slim { background: transparent; }
  .drop-card {
    display: flex; flex-direction: column; align-items: center; gap: 6px; padding: 18px 28px; border-radius: 28px; font-size: 20px; font-weight: 500;
    background: var(--md-sys-color-primary-container); --m3e-icon-size: 40px; box-shadow: 0 6px 24px rgb(0 0 0 / .2);
  }
  .drop-card span { font-size: 14px; font-weight: 400; opacity: .85; }
  @keyframes pop { from { transform: translate(-50%, 24px) scale(.95); opacity: 0; } }
</style>
