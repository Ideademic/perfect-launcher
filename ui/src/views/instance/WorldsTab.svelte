<script lang="ts">
  import { movedToTrash, trashName } from "../../lib/platform";
  import { api, assetUrl, openPath, type DataPack, type Instance, type Server, type World, type WorldBackup } from "../../lib/api";
  import { app, launch, timeAgo, toast } from "../../lib/state.svelte";
  import Modal from "../../components/Modal.svelte";
  import Field from "../../components/Field.svelte";
  import { t, formatBytes, formatDateTime } from "../../lib/i18n/index.svelte";

  let { instance }: { instance: Instance } = $props();
  let worlds = $state<World[]>([]);
  let servers = $state<Server[]>([]);
  let loaded = $state(false);
  let running = $derived(app.running.includes(instance.id));
  let starting = $derived(!!app.progress[instance.id]);
  const LOCKED = () => t("worlds.quitFirst");

  async function loadWorlds() {
    const id = instance.id;
    try { const w = await api.listWorlds(id); if (id === instance.id) worlds = w; } catch (e) { toast(String(e), true); }
    loaded = true;
  }
  async function loadServers() {
    const id = instance.id;
    try { const s = await api.listServers(id); if (id === instance.id) servers = s; } catch (e) { toast(String(e), true); }
  }
  $effect(() => { instance.id; loadWorlds(); loadServers(); });
  // The game changes worlds and servers while it runs; reload when it quits.
  let wasRunning = false;
  $effect(() => { if (wasRunning && !running) { loadWorlds(); loadServers(); } wasRunning = running; });

  const size = (b: number) => formatBytes(b, { minKb: true });
  const played = (ms: number | null) => timeAgo(ms ? new Date(ms).toISOString() : null);
  const date = (ms: number) => formatDateTime(ms);
  const modeLabel = (m: World["game_mode"]) => t(`worlds.mode.${m}`);

  /** Run an action, toast its error, and reload worlds afterwards. */
  async function act(fn: () => Promise<unknown>, done?: string) {
    try { await fn(); if (done) toast(done); } catch (e) { toast(String(e), true); }
    await loadWorlds();
  }

  // ---------- worlds ----------
  let menuWorld = $state<World | null>(null);
  let busy = $state<string | null>(null); // a world folder being backed up, or "all"
  const playWorld = (w: World) => launch(instance.id, { kind: "singleplayer", target: w.folder });
  async function backup(w: World) {
    busy = w.folder;
    await act(() => api.backupWorld(instance.id, w.folder), t("worlds.backedUp", { name: w.name }));
    busy = null;
  }
  async function backupAll() {
    busy = "all";
    try {
      const n = await api.backupAllWorlds(instance.id);
      toast(t("worlds.backedUpWorlds", { count: n }));
    } catch (e) { toast(String(e), true); }
    busy = null;
  }
  async function openWorldFolder(w: World) {
    try { await openPath(await api.worldFolder(instance.id, w.folder)); } catch (e) { toast(String(e), true); }
  }
  const duplicate = (w: World) => act(() => api.duplicateWorld(instance.id, w.folder), t("worlds.copied", { name: w.name }));

  // ---------- dialogs ----------
  type Dialog =
    | { kind: "confirm"; title: string; text: string; label: string; run: () => Promise<void> }
    | { kind: "rename"; world: World }
    | { kind: "backups"; world: World }
    | { kind: "datapacks"; world: World }
    | { kind: "server"; index: number | null; server: Server | null };
  let dialog = $state<Dialog | null>(null);
  let working = $state(false);
  const close = () => { if (!working) dialog = null; };
  async function confirmRun(run: () => Promise<void>) {
    working = true;
    try { await run(); } finally { working = false; dialog = null; }
  }

  function askDelete(w: World) {
    dialog = {
      kind: "confirm", title: t("worlds.deleteTitle", { name: w.name }), label: t("common.delete"),
      text: t("worlds.deleteText", { folder: w.folder, trash: trashName() }),
      run: () => act(() => api.deleteWorld(instance.id, w.folder), t("worlds.movedToTrash", { moved: movedToTrash(), name: w.name })),
    };
  }

  // rename
  let newName = $state("");
  function askRename(w: World) { newName = w.name; dialog = { kind: "rename", world: w }; }
  async function rename(w: World) {
    working = true;
    await act(() => api.renameWorld(instance.id, w.folder, newName), t("worlds.renamed"));
    working = false; dialog = null;
  }

  // backups
  let backups = $state<WorldBackup[] | null>(null);
  let pending = $state<{ file: string; action: "restore" | "delete" } | null>(null);
  async function openBackups(w: World) {
    backups = null; pending = null; dialog = { kind: "backups", world: w };
    try { backups = await api.worldBackups(instance.id, w.folder); } catch (e) { toast(String(e), true); backups = []; }
  }
  async function backupFromDialog(w: World) {
    working = true;
    try { await api.backupWorld(instance.id, w.folder); backups = await api.worldBackups(instance.id, w.folder); toast(t("worlds.backedUp", { name: w.name })); }
    catch (e) { toast(String(e), true); }
    working = false;
  }
  async function runPending(w: World) {
    if (!pending) return;
    const { file, action } = pending;
    working = true;
    try {
      if (action === "restore") {
        const safety = await api.restoreWorld(instance.id, w.folder, file);
        toast(safety ? t("worlds.restoredSafety", { name: w.name, backup: safety.file.replace(/\.zip$/, "") }) : t("worlds.restored", { name: w.name }));
      } else {
        await api.deleteWorldBackup(instance.id, w.folder, file);
        toast(t("worlds.backupMovedToTrash", { moved: movedToTrash(), backup: file.replace(/\.zip$/, "") }));
      }
      backups = await api.worldBackups(instance.id, w.folder);
    } catch (e) { toast(String(e), true); }
    working = false; pending = null;
    await loadWorlds();
  }

  // data packs
  let packs = $state<DataPack[] | null>(null);
  let packBusy = $state<string | null>(null);
  async function openPacks(w: World) {
    packs = null; dialog = { kind: "datapacks", world: w };
    try { packs = await api.worldDatapacks(instance.id, w.folder); } catch (e) { toast(String(e), true); packs = []; }
  }
  async function setPack(w: World, p: DataPack, on: boolean) {
    packBusy = p.name;
    try { await api.setWorldDatapack(instance.id, w.folder, p.name, on); } catch (e) { toast(String(e), true); }
    try { packs = await api.worldDatapacks(instance.id, w.folder); } catch {}
    packBusy = null;
  }
  async function openPacksFolder() {
    try { await openPath(await api.instanceDatapacksFolder(instance.id)); } catch (e) { toast(String(e), true); }
  }
  let instancePacks = $derived((packs ?? []).filter((p) => p.in_instance));
  let worldOnlyPacks = $derived((packs ?? []).filter((p) => !p.in_instance));

  // ---------- servers ----------
  let menuServer = $state<{ server: Server; index: number } | null>(null);
  const playServer = (s: Server) => launch(instance.id, { kind: "multiplayer", target: s.ip });
  let serverName = $state(""), serverIp = $state("");
  function editServer(index: number | null, server: Server | null) {
    serverName = server?.name ?? ""; serverIp = server?.ip ?? "";
    dialog = { kind: "server", index, server };
  }
  async function saveServer(index: number | null, server: Server | null) {
    working = true;
    try {
      servers = await api.editServers(instance.id, index === null || !server
        ? { op: "add", name: serverName, ip: serverIp }
        : { op: "edit", index, ip: server.ip, new_name: serverName, new_ip: serverIp });
      working = false; dialog = null;
    } catch (e) { toast(String(e), true); working = false; }
  }
  async function moveServer(m: { server: Server; index: number }, by: number) {
    try { servers = await api.editServers(instance.id, { op: "move", index: m.index, ip: m.server.ip, by }); }
    catch (e) { toast(String(e), true); await loadServers(); }
  }
  function askRemoveServer(m: { server: Server; index: number }) {
    dialog = {
      kind: "confirm", title: t("worlds.removeServerTitle", { name: m.server.name }), label: t("common.remove"),
      text: t("worlds.removeServerText", { address: m.server.ip }),
      run: async () => {
        try { servers = await api.editServers(instance.id, { op: "remove", index: m.index, ip: m.server.ip }); }
        catch (e) { toast(String(e), true); await loadServers(); }
      },
    };
  }
</script>

<div class="list">
  {#if running}
    <div class="note">
      <m3e-icon variant="rounded" name="info"></m3e-icon>
      <span>{t("worlds.runningNote")}</span>
    </div>
  {/if}

  <div class="group">
    <span class="gtitle">{t("worlds.worlds")}</span>
    {#if worlds.length > 1}
      <m3e-button variant="text" size="small" disabled={!!busy} onclick={backupAll}>
        <m3e-icon variant="rounded" slot="icon" name={busy === "all" ? "progress_activity" : "backup"} class:spin={busy === "all"}></m3e-icon>{busy === "all" ? t("worlds.backingUp") : t("worlds.backUpAll")}
      </m3e-button>
    {/if}
  </div>
  {#if loaded && worlds.length === 0}
    <div class="nolog empty">{t("worlds.noWorlds")}</div>
  {/if}
  {#each worlds as w (w.folder)}
    <div class="item">
      {#if w.icon}<img class="wicon" src={assetUrl(w.icon)} alt="" loading="lazy" />
      {:else}<span class="wicon sym"><m3e-icon variant="rounded" name={w.game_mode === "hardcore" ? "heart_broken" : "public"}></m3e-icon></span>{/if}
      <div class="itext">
        <div class="name">{w.name}</div>
        <div class="sub">
          <span class="mode {w.game_mode}">{modeLabel(w.game_mode)}</span>
          {#if w.cheats}<span>· {t("worlds.cheats")}</span>{/if}
          {#if w.version}<span>· {w.version}</span>{/if}
          <span>· {played(w.last_played)}</span>
          <span>· {size(w.size)}</span>
        </div>
        {#if w.folder !== w.name}<div class="sub folder">saves/{w.folder}</div>{/if}
      </div>
      {#if busy === w.folder}<m3e-icon variant="rounded" name="progress_activity" class="spin muted" title={t("worlds.backingUp")}></m3e-icon>{/if}
      <m3e-icon-button aria-label={t("worlds.playName", { name: w.name })} title={running ? t("worlds.alreadyRunning") : t("worlds.playWorld")} disabled={running || starting} onclick={() => playWorld(w)}>
        <m3e-icon variant="rounded" name="play_arrow" filled></m3e-icon>
      </m3e-icon-button>
      <m3e-icon-button aria-label={t("worlds.moreFor", { name: w.name })} onclick={() => (menuWorld = w)}>
        <m3e-menu-trigger for="world-menu"><m3e-icon variant="rounded" name="more_horiz"></m3e-icon></m3e-menu-trigger>
      </m3e-icon-button>
    </div>
  {/each}

  <div class="group">
    <span class="gtitle">{t("worlds.servers")}</span>
    <m3e-button variant="text" size="small" disabled={running} title={running ? LOCKED() : undefined} onclick={() => editServer(null, null)}>
      <m3e-icon variant="rounded" slot="icon" name="add"></m3e-icon>{t("worlds.addServer")}
    </m3e-button>
  </div>
  {#if servers.length === 0}
    <div class="nolog empty">{t("worlds.noServers")}</div>
  {/if}
  {#each servers as s, index (index + s.ip)}
    <div class="item">
      {#if s.icon}<img class="wicon" src="data:image/png;base64,{s.icon}" alt="" />
      {:else}<span class="wicon sym"><m3e-icon variant="rounded" name="dns"></m3e-icon></span>{/if}
      <div class="itext">
        <div class="name">{s.name}</div>
        <div class="sub">{s.ip}</div>
      </div>
      <m3e-icon-button aria-label={t("worlds.joinName", { name: s.name })} title={running ? t("worlds.alreadyRunning") : t("worlds.joinServer")} disabled={running || starting} onclick={() => playServer(s)}>
        <m3e-icon variant="rounded" name="play_arrow" filled></m3e-icon>
      </m3e-icon-button>
      <m3e-icon-button aria-label={t("worlds.moreFor", { name: s.name })} onclick={() => (menuServer = { server: s, index })}>
        <m3e-menu-trigger for="server-menu"><m3e-icon variant="rounded" name="more_horiz"></m3e-icon></m3e-menu-trigger>
      </m3e-icon-button>
    </div>
  {/each}
</div>

<m3e-menu id="world-menu">
  {#if menuWorld}
    {@const w = menuWorld}
    <m3e-menu-item disabled={running || starting} onclick={() => playWorld(w)}><m3e-icon variant="rounded" slot="icon" name="play_arrow"></m3e-icon>{t("common.play")}</m3e-menu-item>
    <m3e-menu-item disabled={!!busy} onclick={() => backup(w)}><m3e-icon variant="rounded" slot="icon" name="backup"></m3e-icon>{t("worlds.backUp")}</m3e-menu-item>
    <m3e-menu-item onclick={() => openBackups(w)}><m3e-icon variant="rounded" slot="icon" name="history"></m3e-icon>{t("worlds.backupsMenu")}</m3e-menu-item>
    <m3e-menu-item onclick={() => openPacks(w)}><m3e-icon variant="rounded" slot="icon" name="deployed_code"></m3e-icon>{t("worlds.dataPacksMenu")}</m3e-menu-item>
    <m3e-menu-item onclick={() => openWorldFolder(w)}><m3e-icon variant="rounded" slot="icon" name="folder_open"></m3e-icon>{t("common.openFolder")}</m3e-menu-item>
    <m3e-divider></m3e-divider>
    <m3e-menu-item disabled={running} onclick={() => duplicate(w)}><m3e-icon variant="rounded" slot="icon" name="content_copy"></m3e-icon>{t("common.duplicate")}{running ? t("worlds.quitFirstSuffix") : ""}</m3e-menu-item>
    <m3e-menu-item disabled={running} onclick={() => askRename(w)}><m3e-icon variant="rounded" slot="icon" name="edit"></m3e-icon>{t("common.rename")}{running ? t("worlds.quitFirstSuffix") : ""}</m3e-menu-item>
    <m3e-menu-item disabled={running} onclick={() => askDelete(w)}><m3e-icon variant="rounded" slot="icon" name="delete"></m3e-icon>{t("common.delete")}{running ? t("worlds.quitFirstSuffix") : ""}</m3e-menu-item>
  {/if}
</m3e-menu>

<m3e-menu id="server-menu">
  {#if menuServer}
    {@const m = menuServer}
    <m3e-menu-item disabled={running || starting} onclick={() => playServer(m.server)}><m3e-icon variant="rounded" slot="icon" name="play_arrow"></m3e-icon>{t("common.play")}</m3e-menu-item>
    <m3e-menu-item disabled={running} onclick={() => editServer(m.index, m.server)}><m3e-icon variant="rounded" slot="icon" name="edit"></m3e-icon>{t("common.edit")}{running ? t("worlds.quitFirstSuffix") : ""}</m3e-menu-item>
    <m3e-menu-item disabled={running || m.index === 0} onclick={() => moveServer(m, -1)}><m3e-icon variant="rounded" slot="icon" name="arrow_upward"></m3e-icon>{t("worlds.moveUp")}</m3e-menu-item>
    <m3e-menu-item disabled={running || m.index === servers.length - 1} onclick={() => moveServer(m, 1)}><m3e-icon variant="rounded" slot="icon" name="arrow_downward"></m3e-icon>{t("worlds.moveDown")}</m3e-menu-item>
    <m3e-divider></m3e-divider>
    <m3e-menu-item disabled={running} onclick={() => askRemoveServer(m)}><m3e-icon variant="rounded" slot="icon" name="delete"></m3e-icon>{t("common.remove")}{running ? t("worlds.quitFirstSuffix") : ""}</m3e-menu-item>
  {/if}
</m3e-menu>

{#if dialog?.kind === "confirm"}
  {@const d = dialog}
  <Modal title={d.title} onclose={close} busy={working} onsubmit={() => confirmRun(d.run)}>
    <p class="text">{d.text}</p>
    {#snippet actions()}
      <m3e-button variant="text" disabled={working} onclick={close}>{t("common.cancel")}</m3e-button>
      <m3e-button variant="filled" disabled={working} onclick={() => confirmRun(d.run)}>{d.label}</m3e-button>
    {/snippet}
  </Modal>
{:else if dialog?.kind === "rename"}
  {@const w = dialog.world}
  <Modal title={t("worlds.renameTitle")} onclose={close} busy={working} onsubmit={() => newName.trim() && !running && rename(w)}>
    <Field label={t("common.name")} hint={t("worlds.renameHint", { folder: w.folder })}>
      <!-- svelte-ignore a11y_autofocus -->
      <input bind:value={newName} autofocus />
    </Field>
    {#snippet actions()}
      <m3e-button variant="text" disabled={working} onclick={close}>{t("common.cancel")}</m3e-button>
      <m3e-button variant="filled" disabled={working || !newName.trim() || running} onclick={() => rename(w)}>{t("common.rename")}</m3e-button>
    {/snippet}
  </Modal>
{:else if dialog?.kind === "backups"}
  {@const w = dialog.world}
  <Modal title={t("worlds.backupsTitle", { name: w.name })} onclose={close} busy={working} width={560}>
    {#if running}<p class="text muted">{t("worlds.restoreOff")}</p>{/if}
    {#if backups === null}
      <div class="center"><m3e-loading-indicator></m3e-loading-indicator></div>
    {:else if backups.length === 0}
      <p class="text muted">{t("worlds.noBackups")}</p>
    {:else}
      <div class="rows">
        {#each backups as b (b.file)}
          <div class="brow">
            <m3e-icon variant="rounded" name="folder_zip"></m3e-icon>
            <div class="itext"><div>{date(b.created)}</div><div class="sub">{size(b.size)}</div></div>
            {#if pending?.file === b.file}
              <span class="ask">{pending.action === "restore" ? t("worlds.askRestore") : t("worlds.askDeleteBackup")}</span>
              <m3e-button variant="text" size="small" disabled={working} onclick={() => (pending = null)}>{t("common.cancel")}</m3e-button>
              <m3e-button variant="filled" size="small" disabled={working} onclick={() => runPending(w)}>{pending.action === "restore" ? t("common.restore") : t("common.delete")}</m3e-button>
            {:else}
              <m3e-button variant="tonal" size="small" disabled={working || running} title={running ? LOCKED() : undefined} onclick={() => (pending = { file: b.file, action: "restore" })}>
                <m3e-icon variant="rounded" slot="icon" name="settings_backup_restore"></m3e-icon>{t("common.restore")}
              </m3e-button>
              <m3e-icon-button aria-label={t("worlds.deleteBackup")} title={t("worlds.deleteBackup")} disabled={working} onclick={() => (pending = { file: b.file, action: "delete" })}>
                <m3e-icon variant="rounded" name="delete"></m3e-icon>
              </m3e-icon-button>
            {/if}
          </div>
        {/each}
      </div>
    {/if}
    {#snippet actions()}
      <m3e-button variant="text" disabled={working} onclick={() => backupFromDialog(w)}>
        <m3e-icon variant="rounded" slot="icon" name={working && !pending ? "progress_activity" : "backup"} class:spin={working && !pending}></m3e-icon>{t("worlds.backUpNow")}
      </m3e-button>
      <m3e-button variant="filled" disabled={working} onclick={close}>{t("common.done")}</m3e-button>
    {/snippet}
  </Modal>
{:else if dialog?.kind === "datapacks"}
  {@const w = dialog.world}
  <Modal title={t("worlds.packsTitle", { name: w.name })} onclose={close} width={520}>
    <p class="text muted">{#each t("worlds.packsIntro", { folder: "\u0000" }).split("\u0000") as part, i}{#if i}<strong>datapacks</strong>{/if}{part}{/each}</p>
    {#if running}<p class="text muted">{t("worlds.packsOff")}</p>{/if}
    {#if packs === null}
      <div class="center"><m3e-loading-indicator></m3e-loading-indicator></div>
    {:else}
      <div class="rows">
        {#if instancePacks.length === 0}
          <p class="text muted">{t("worlds.packsEmpty")}</p>
        {/if}
        {#each instancePacks as p (p.name)}
          <!-- svelte-ignore a11y_label_has_associated_control -->
          <label class="prow">
            <m3e-checkbox checked={p.in_world} disabled={running || packBusy !== null} onchange={(e: Event) => setPack(w, p, (e.currentTarget as HTMLInputElement).checked)}></m3e-checkbox>
            <m3e-icon variant="rounded" name={p.name.toLowerCase().endsWith(".zip") ? "folder_zip" : "folder"}></m3e-icon>
            <span class="grow">{p.name}</span>
            {#if packBusy === p.name}<m3e-icon variant="rounded" name="progress_activity" class="spin"></m3e-icon>{/if}
          </label>
        {/each}
        {#if worldOnlyPacks.length}
          <div class="section">{t("worlds.onlyInWorld")} <span>{t("worlds.onlyInWorldHint")}</span></div>
          {#each worldOnlyPacks as p (p.name)}
            <div class="prow">
              <m3e-icon variant="rounded" name={p.name.toLowerCase().endsWith(".zip") ? "folder_zip" : "folder"}></m3e-icon>
              <span class="grow">{p.name}</span>
              <m3e-icon-button aria-label={t("worlds.removeName", { name: p.name })} title={running ? LOCKED() : t("worlds.removeFromWorld")} disabled={running || packBusy !== null} onclick={() => setPack(w, p, false)}>
                <m3e-icon variant="rounded" name="delete"></m3e-icon>
              </m3e-icon-button>
            </div>
          {/each}
        {/if}
      </div>
    {/if}
    {#snippet actions()}
      <m3e-button variant="text" onclick={openPacksFolder}><m3e-icon variant="rounded" slot="icon" name="folder_open"></m3e-icon>{t("worlds.openPacksFolder")}</m3e-button>
      <m3e-button variant="filled" onclick={close}>{t("common.done")}</m3e-button>
    {/snippet}
  </Modal>
{:else if dialog?.kind === "server"}
  {@const d = dialog}
  <Modal title={d.server ? t("worlds.editServer") : t("worlds.addServer")} onclose={close} busy={working} onsubmit={() => serverIp.trim() && !running && saveServer(d.index, d.server)}>
    <Field label={t("common.name")}><input bind:value={serverName} placeholder={t("worlds.serverNamePlaceholder")} /></Field>
    <Field label={t("worlds.address")} hint={t("worlds.addressHint", { port: "25565" })}>
      <!-- svelte-ignore a11y_autofocus -->
      <input bind:value={serverIp} placeholder="play.example.net" autofocus={!d.server} />
    </Field>
    {#snippet actions()}
      <m3e-button variant="text" disabled={working} onclick={close}>{t("common.cancel")}</m3e-button>
      <m3e-button variant="filled" disabled={working || !serverIp.trim() || running} onclick={() => saveServer(d.index, d.server)}>{d.server ? t("common.save") : t("common.add")}</m3e-button>
    {/snippet}
  </Modal>
{/if}

<style>
  .list { flex: 1; overflow: auto; display: flex; flex-direction: column; gap: 2px; }
  .note {
    display: flex; gap: 12px; align-items: flex-start; padding: 14px 16px; border-radius: 20px; margin-bottom: 6px; font-size: 13px; line-height: 1.5;
    background: var(--md-sys-color-secondary-container); color: var(--md-sys-color-on-secondary-container);
  }
  .group { display: flex; align-items: center; justify-content: space-between; margin: 10px 6px 4px 14px; min-height: 32px; }
  .group:first-child, .note + .group { margin-top: 0; }
  .gtitle { font-size: 14px; font-weight: 600; }
  .empty { padding: 4px 14px 8px; font-size: 14px; }
  .item { display: flex; align-items: center; gap: 12px; padding: 8px 8px 8px 14px; border-radius: 16px; }
  .item:hover { background: var(--md-sys-color-surface-container); }
  .itext { flex: 1; min-width: 0; }
  .name { font-size: 15px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .sub { font-size: 12px; color: var(--md-sys-color-on-surface-variant); display: flex; flex-wrap: wrap; column-gap: 4px; }
  .sub.folder { font-family: ui-monospace, "SF Mono", Menlo, monospace; font-size: 11px; }
  .mode { font-weight: 600; }
  .mode.creative { color: var(--md-sys-color-tertiary); }
  .mode.hardcore { color: var(--md-sys-color-error); }
  .wicon { width: 48px; height: 48px; border-radius: 12px; flex: none; object-fit: cover; image-rendering: pixelated; }
  .wicon.sym { display: grid; place-items: center; background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface-variant); }
  .muted { color: var(--md-sys-color-on-surface-variant); }
  .text { margin: 0; }
  .text.muted { font-size: 13px; }
  .center { display: grid; place-items: center; padding: 24px; }
  .rows { display: flex; flex-direction: column; gap: 2px; }
  .brow, .prow { display: flex; align-items: center; gap: 10px; padding: 6px 6px 6px 12px; border-radius: 14px; min-height: 48px; }
  .brow:hover, .prow:hover { background: var(--md-sys-color-surface-container-highest); }
  label.prow { cursor: pointer; }
  .prow m3e-checkbox { flex: none; }
  .brow .itext { flex: 1 0 auto; white-space: nowrap; }
  .brow > m3e-icon, .prow > m3e-icon { flex: none; }
  .ask { flex: 1 1 auto; min-width: 0; font-size: 12px; color: var(--md-sys-color-on-surface-variant); text-align: right; max-width: 170px; }
  .grow { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .section { margin: 10px 4px 4px; font-size: 13px; font-weight: 600; }
  .section span { display: block; font-weight: 400; color: var(--md-sys-color-on-surface-variant); }
</style>
