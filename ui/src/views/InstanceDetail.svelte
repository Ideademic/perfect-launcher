<script lang="ts">
  import { api, buildLabel, loaderLabel, openPath, type Instance } from "../lib/api";
  import { app, toast, launch, refreshInstances, stopGame, playtime, receivedShare } from "../lib/state.svelte";
  import InstanceIcon from "../components/InstanceIcon.svelte";
  import IconPicker from "../components/IconPicker.svelte";
  import Choice from "../components/Choice.svelte";
  import ExportDialog from "../components/ExportDialog.svelte";
  import RetargetDialog from "../components/RetargetDialog.svelte";
  import ContentTab from "./instance/ContentTab.svelte";
  import LogTab from "./instance/LogTab.svelte";
  import SettingsTab from "./instance/SettingsTab.svelte";
  import WorldsTab from "./instance/WorldsTab.svelte";
  import ScreenshotsTab from "./instance/ScreenshotsTab.svelte";
  // Sharing (friends, Nostr) is only needed when its tab opens.
  const loadSharingTab = () => import("./instance/SharingTab.svelte");
  import { addShortcut, destinationLabel, shortcutOptions } from "../lib/shortcuts";
  import { t } from "../lib/i18n/index.svelte";
  import CrashPanel from "./instance/CrashPanel.svelte";
  import DeleteInstanceDialog from "../components/DeleteInstanceDialog.svelte";
  import { duplicateInstance, openInstanceFolder } from "../lib/instanceActions";
  import { showInFiles } from "../lib/platform";

  let { instance, onclose }: { instance: Instance; onclose: () => void } = $props();
  type Tab = "content" | "worlds" | "screenshots" | "logs" | "sharing" | "settings";
  // Each instance remembers its tab for the session.
  let tab = $derived((app.instanceTabs[instance.id] as Tab | undefined) ?? "content");
  const setTab = (next: Tab) => (app.instanceTabs[instance.id] = next);
  let running = $derived(app.running.includes(instance.id));
  // Show the log when this instance starts (only on that change, not on every progress event).
  let busy = $derived(running || !!app.progress[instance.id]);
  let seen = { id: "", busy: false };
  $effect(() => {
    const id = instance.id, b = busy;
    if (seen.id === id && b && !seen.busy) setTab("logs");
    seen = { id, busy: b };
  });
  let played = $derived(playtime(instance.playtime_secs));
  let pickingIcon = $state(false);
  let exporting = $state(false);
  let shared = $derived(receivedShare(instance.id));
  let retargeting = $state(false);
  let reload = $state(0); // bumps to remount the tabs after a version change
  const duplicate = () => duplicateInstance(instance);
  const folder = () => openInstanceFolder(instance);
  let deleting = $state(false);
  // Dialogs asked for elsewhere (the Library's right-click menu, the Settings tab).
  $effect(() => {
    const a = app.instanceAction;
    if (!a || a.id !== instance.id) return;
    app.instanceAction = null;
    // Horizon: the build is picked in Settings; export says why it can't yet.
    if (a.action === "retarget") { if (horizon) setTab("settings"); else retargeting = true; }
    else if (a.action === "export-mrpack") { if (horizon) toast(t("horizon.noExport"), true); else exporting = true; }
    else if (a.action === "share") setTab("sharing");
    else if (a.action === "delete") deleting = true;
    else if (a.action === "icon") pickingIcon = true;
  });
  const horizon = $derived(instance.loader.kind === "horizon");
  let shortcutDests = $state<{ id: string; label: string }[]>([]);
  shortcutOptions().then((o) => (shortcutDests = o.destinations));
</script>


<section class="detail">
  <header>
    <button class="icon-btn" onclick={() => (pickingIcon = true)} aria-label={t("instance.changeIcon")} title={t("instance.changeIcon")}>
      <InstanceIcon {instance} size={72} />
      <span class="edit"><m3e-icon variant="rounded" name="edit" filled></m3e-icon></span>
    </button>
    <div class="title">
      <h2>{instance.name}</h2>
      <div class="chips">
        <span class="chip">{instance.minecraft}</span>
        <span class="chip">{loaderLabel[instance.loader.kind]}{instance.loader.version ? ` ${horizon ? buildLabel(instance.loader.version) : instance.loader.version}` : ""}</span>
        {#if played}<span class="chip" title={instance.last_session_secs ? t("instance.lastSession", { duration: t("time.minutes", { m: Math.max(1, Math.round(instance.last_session_secs / 60)) }) }) : undefined}>{played}</span>{/if}
      </div>
    </div>
    <m3e-icon-button onclick={onclose} aria-label={t("common.close")}><m3e-icon variant="rounded" name="close"></m3e-icon></m3e-icon-button>
  </header>

  <div class="toolbar">
    {#if running}
      <m3e-button variant="tonal" size="medium" onclick={() => stopGame(instance.id)}
                  title={app.stopping[instance.id] ? t("library.stopAgain") : t("library.stopHint")}>
        <m3e-icon variant="rounded" slot="icon" name={app.stopping[instance.id] ? "dangerous" : "stop"}></m3e-icon>{app.stopping[instance.id] ? t("common.stopping") : t("common.stop")}
      </m3e-button>
    {:else}
      <m3e-button variant="filled" size="medium" disabled={!!app.progress[instance.id]} onclick={() => launch(instance.id)}><m3e-icon variant="rounded" slot="icon" name="play_arrow" filled></m3e-icon>{t("common.play")}</m3e-button>
    {/if}
    <m3e-button variant="outlined" size="medium" onclick={folder} title={showInFiles()}><m3e-icon variant="rounded" slot="icon" name="folder_open"></m3e-icon>{t("instance.folder")}</m3e-button>
    {#if shared?.update === "ask" && !running}
      <m3e-button variant="tonal" size="medium" onclick={() => (app.shareUpdate = { id: instance.id, play: false, quickPlay: null })} title={t("sharing.tab.updateFrom", { name: shared.from_name })}>
        <m3e-icon variant="rounded" slot="icon" name="update"></m3e-icon>{t("sharing.tab.updateAvailable")}
      </m3e-button>
    {/if}
    <m3e-icon-button aria-label={t("instance.moreActions")} title={t("common.more")}>
      <m3e-menu-trigger for="instance-menu"><m3e-icon variant="rounded" name="more_horiz"></m3e-icon></m3e-menu-trigger>
    </m3e-icon-button>
    <m3e-menu id="instance-menu">
      <m3e-menu-item onclick={duplicate}><m3e-icon variant="rounded" slot="icon" name="content_copy"></m3e-icon>{t("common.duplicate")}</m3e-menu-item>
      <m3e-menu-item onclick={() => (horizon ? setTab("settings") : (retargeting = true))}><m3e-icon variant="rounded" slot="icon" name="swap_vert"></m3e-icon>{horizon ? t("horizon.changeBuild") : t("library.changeVersion")}</m3e-menu-item>
      <m3e-menu-item onclick={() => (deleting = true)}><m3e-icon variant="rounded" slot="icon" name="delete"></m3e-icon>{t("library.deleteMenu")}</m3e-menu-item>
      {#if shortcutDests.length}
        <m3e-menu-item>
          <m3e-icon variant="rounded" slot="icon" name="add_to_home_screen"></m3e-icon>
          <m3e-menu-trigger for="shortcut-menu">{t("library.addShortcut")}</m3e-menu-trigger>
        </m3e-menu-item>
      {/if}
    </m3e-menu>
    <m3e-menu id="shortcut-menu">
      {#each shortcutDests as d (d.id)}
        <m3e-menu-item onclick={() => addShortcut(instance, d.id)}>
          <m3e-icon variant="rounded" slot="icon" name={d.id === "desktop" ? "desktop_windows" : "apps"}></m3e-icon>{destinationLabel(d)}
        </m3e-menu-item>
      {/each}
    </m3e-menu>
  </div>

  {#if app.crashOpen[instance.id] && app.crashes[instance.id]}
    <CrashPanel {instance} crash={app.crashes[instance.id]!} onchange={() => { if (tab === "content") reload++; }} />
  {/if}

  <Choice bind:value={() => tab, setTab} label={t("instance.section")} options={[{ value: "content", label: t("instance.tabContent") }, { value: "worlds", label: t("instance.tabWorlds") }, { value: "screenshots", label: t("instance.tabScreenshots") }, { value: "logs", label: t("instance.tabLog") }, { value: "sharing", label: t("instance.tabSharing") }, { value: "settings", label: t("instance.tabSettings") }]} />

  {#key `${instance.id}:${reload}`}
    {#if tab === "content"}
      <ContentTab {instance} />
    {:else if tab === "worlds"}
      <WorldsTab {instance} />
    {:else if tab === "screenshots"}
      <ScreenshotsTab {instance} />
    {:else if tab === "logs"}
      <LogTab {instance} />
    {:else if tab === "sharing" && horizon}
      <p class="notice"><m3e-icon variant="rounded" name="info"></m3e-icon>{t("horizon.noSharing")}</p>
    {:else if tab === "sharing"}
      {#await loadSharingTab()}
        <div class="loading"><m3e-loading-indicator></m3e-loading-indicator></div>
      {:then { default: SharingTab }}
        <SharingTab {instance} />
      {/await}
    {:else}
      <SettingsTab {instance} onpickicon={() => (pickingIcon = true)} onchangeversion={() => (retargeting = true)} />
    {/if}
  {/key}
</section>

{#if deleting}
  {#key instance.id}<DeleteInstanceDialog {instance} onclose={() => (deleting = false)} />{/key}
{/if}
{#if pickingIcon}
  <IconPicker {instance} onclose={() => (pickingIcon = false)} />
{/if}
{#if retargeting}
  {#key instance.id}
    <RetargetDialog {instance} onclose={() => { retargeting = false; reload++; }} />
  {/key}
{/if}
{#if exporting}
  {#key instance.id}
    <ExportDialog {instance} onclose={() => (exporting = false)} />
  {/key}
{/if}

<style>
  .detail {
    margin: 12px; border-radius: 28px; padding: 24px; min-width: 0; overflow: hidden;
    background: var(--md-sys-color-surface-container-low); display: flex; flex-direction: column; gap: 16px;
    animation: slide 450ms cubic-bezier(.2, 1.2, .4, 1);
  }
  @keyframes slide { from { opacity: 0; transform: translateX(32px); } }
  header { display: flex; gap: 16px; align-items: center; }
  .title { flex: 1; min-width: 0; }
  .icon-btn { position: relative; border: 0; padding: 0; background: none; cursor: pointer; border-radius: 24px; color: inherit; flex: none; }
  .edit {
    position: absolute; right: -4px; bottom: -4px; width: 28px; height: 28px; border-radius: 50%; display: grid; place-items: center;
    background: var(--md-sys-color-primary); color: var(--md-sys-color-on-primary); --m3e-icon-size: 16px;
    box-shadow: 0 0 0 3px var(--md-sys-color-surface-container-low);
    opacity: 0; transform: scale(.6); transition: opacity 150ms, transform 350ms cubic-bezier(.2, 1.4, .4, 1);
  }
  .icon-btn:hover .edit, .icon-btn:focus-visible .edit { opacity: 1; transform: none; }
  h2 { margin: 0 0 6px; font-size: 26px; font-weight: 500; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .chips { display: flex; flex-wrap: wrap; gap: 6px; }
  .chip { font-size: 12px; font-weight: 500; white-space: nowrap; padding: 4px 10px; border-radius: 8px; background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface-variant); }
  .toolbar { display: flex; flex-wrap: wrap; gap: 8px; }
  .loading { display: grid; place-items: center; padding: 32px; }
  .notice { display: flex; gap: 10px; align-items: center; margin: 0; padding: 14px 18px; border-radius: 20px; font-size: 14px; background: var(--md-sys-color-surface-container); color: var(--md-sys-color-on-surface-variant); }
  :global(.switch:checked) { background: var(--md-sys-color-primary); border-color: var(--md-sys-color-primary); }
  :global(.switch:checked)::after { left: 22px; width: 24px; height: 24px; background: var(--md-sys-color-on-primary); }
</style>
