<script lang="ts">
  import { api, kindIcon, openUrl, type DepInfo, type FileRef, type Hit, type Instance, type InstalledItem, type LocalFile, type ManualDownload, type PackStatus, type PackUpdateResult, type Update } from "../../lib/api";
  import { app, refreshInstances, toast } from "../../lib/state.svelte";
  import Prompt from "../../components/Prompt.svelte";
  import VersionsDialog from "../../components/VersionsDialog.svelte";

  let { instance }: { instance: Instance } = $props();
  let items = $state<InstalledItem[]>([]);
  let local = $state<LocalFile[]>([]);
  let icons = $state<Record<string, string>>({});
  let deps = $state<DepInfo>({ required_by: {}, orphans: [] });
  async function loadContent() {
    const id = instance.id;
    try {
      const [c, d] = await Promise.all([api.listContent(id), api.contentDeps(id)]);
      if (id !== instance.id) return;
      items = c.items; local = c.local; deps = d;
    } catch { items = []; local = []; deps = { required_by: {}, orphans: [] }; }
    api.contentIcons(id).then((m) => { if (id === instance.id) icons = m; }).catch(() => {});
  }
  const byName = (a: string, b: string) => a.localeCompare(b, undefined, { sensitivity: "base", numeric: true });
  const shown = (name: string) => name.replace(/\.disabled$/, "");
  const isDisabled = (path: string) => path.endsWith(".disabled");
  let sortedItems = $derived([...items].sort((a, b) => byName(a.title, b.title)));
  let sortedLocal = $derived([...local].sort((a, b) => byName(shown(a.name), shown(b.name))));
  /** "A, B and C" */
  function names(list: string[]) {
    return list.length <= 1 ? (list[0] ?? "") : `${list.slice(0, -1).join(", ")} and ${list[list.length - 1]}`;
  }
  /** "A, B +3" for tight spaces. */
  const shortNames = (list: string[]) => (list.length > 2 ? `${list.slice(0, 2).join(", ")} +${list.length - 2}` : list.join(", "));
  let orphanPaths = $derived(new Set(deps.orphans.map((o) => o.path)));

  // A confirm/cleanup/result dialog; one at a time.
  type Dialog =
    | { type: "confirm"; title: string; text: string; action: string; run: () => Promise<void> }
    | { type: "cleanup"; title: string; orphans: InstalledItem[] }
    | { type: "pack-confirm"; file: FileRef | null }
    | { type: "pack-result"; result: PackUpdateResult };
  let dialog = $state<Dialog | null>(null);

  // One shared "…" menu; the row that opened it is remembered here.
  let menuFor = $state<{ item?: InstalledItem; local?: LocalFile } | null>(null);
  let menuPath = $derived(menuFor?.item?.path ?? menuFor?.local?.path ?? "");

  /** Ask first when enabled items need this one. */
  function guard(path: string, title: string, verb: "Remove" | "Disable", run: () => Promise<void>) {
    const needed = deps.required_by[path] ?? [];
    if (needed.length) dialog = { type: "confirm", title: `${verb} ${title}?`, text: `${title} is needed by ${names(needed)}. ${verb} anyway?`, action: `${verb} anyway`, run };
    else run();
  }
  /** After removing or disabling `item`, offer to remove dependencies nothing needs any more. */
  async function offerCleanup(item: InstalledItem | undefined) {
    if (!item?.requires?.length) return;
    try {
      const orphans = await api.contentOrphans(instance.id, item.source, item.requires);
      if (orphans.length) dialog = { type: "cleanup", title: `Also remove ${orphans.length === 1 ? "a library" : `${orphans.length} libraries`} nothing else needs?`, orphans };
    } catch { /* cleanup is optional */ }
  }
  function cleanupAll() {
    if (!deps.orphans.length) { toast("No unused libraries"); return; }
    dialog = { type: "cleanup", title: `Remove ${deps.orphans.length === 1 ? "a library" : `${deps.orphans.length} libraries`} nothing needs?`, orphans: deps.orphans };
  }
  async function removeOrphans(orphans: InstalledItem[]) {
    dialog = null;
    try {
      await api.removeContentFiles(instance.id, orphans.map((o) => o.path));
      toast(orphans.length === 1 ? `Removed ${orphans[0].title}` : `Removed ${orphans.length} libraries`);
    } catch (e) { toast(String(e), true); }
    await loadContent();
  }

  async function setEnabled(path: string, enabled: boolean) {
    try {
      const np = await api.setContentEnabled(instance.id, path, enabled);
      if (icons[path]) { icons[np] = icons[path]; delete icons[path]; }
      await loadContent();
    } catch (e) { toast(String(e), true); }
  }
  function toggle(path: string, title: string, item?: InstalledItem) {
    if (isDisabled(path)) { setEnabled(path, true); return; }
    guard(path, title, "Disable", async () => { await setEnabled(path, false); await offerCleanup(item); });
  }
  function removePath(path: string, title: string, item?: InstalledItem) {
    guard(path, title, "Remove", async () => {
      try { await api.removeContentFile(instance.id, path); toast(`Removed ${title}`); await loadContent(); }
      catch (e) { toast(String(e), true); return; }
      await offerCleanup(item);
    });
  }

  // ---------- updates ----------
  let updates = $state<Update[]>([]);
  let checking = $state(false), checked = $state(false);
  let updating = $state<string | null>(null); // "all", or "<source>:<project>"
  const key = (i: { source: string; project_id: string }) => `${i.source}:${i.project_id}`;
  let updateOf = $derived(new Map(updates.map((u) => [key(u), u])));
  async function checkUpdates() {
    const id = instance.id;
    checking = true;
    try {
      const r = await api.checkUpdates(id);
      if (id !== instance.id) return; // switched instances while checking
      updates = r.updates; checked = true;
      for (const n of r.notices) toast(n, true);
      await loadContent(); // the check can identify modpack files and learn dependencies
    } catch (e) { toast(String(e), true); }
    finally { checking = false; }
  }
  let manual = $state<ManualDownload[]>([]);
  async function update(i?: InstalledItem) {
    updating = i ? key(i) : "all";
    const id = instance.id;
    try {
      const r = await api.updateContent(id, i?.source ?? null, i?.project_id ?? null);
      if (id !== instance.id) return;
      for (const n of r.notices) toast(n, true);
      manual = r.manual;
      if (!r.manual.length) toast(r.updated.length === 0 ? "Already up to date" : r.updated.length === 1 ? `Updated ${r.updated[0].title}` : `Updated ${r.updated.length} items`);
      const done = new Set(r.updated.map(key));
      updates = updates.filter((u) => !done.has(key(u)));
      await loadContent();
    } catch (e) { toast(String(e), true); }
    finally { updating = null; }
  }
  async function toggleLock(i: InstalledItem) {
    try {
      await api.setContentLocked(instance.id, i.source, i.project_id, !i.locked);
      i.locked = !i.locked;
      // Unlocking may reveal an update; locking hides one.
      if (i.locked) updates = updates.filter((u) => key(u) !== key(i));
      else if (checked) checkUpdates();
    } catch (e) { toast(String(e), true); }
  }
  let unlockedUpdates = $derived(updates.length);

  // ---------- modpack ----------
  let pack = $state<PackStatus | null>(null);
  let packBusy = $state(false);
  let pickingPackVersion = $state(false);
  const isPack = (src: string | null) => !!src && /^(modrinth|curseforge):[^:]+/.test(src);
  async function loadPack() {
    const id = instance.id;
    if (!isPack(instance.source)) { pack = null; return; }
    try { const p = await api.packStatus(id); if (id === instance.id) pack = p; }
    catch (e) { if (id === instance.id) pack = null; }
  }
  /** The pack as a search hit, for the versions dialog. */
  let packHit = $derived<Hit | null>(pack && { source: pack.source, id: pack.project, slug: pack.project, title: pack.title, summary: "", author: "", icon: pack.icon, downloads: 0, url: pack.url, others: [] });
  async function updatePack(file: FileRef | null) {
    dialog = null;
    packBusy = true;
    const id = instance.id;
    try {
      const r = await api.updatePack(id, file?.version_id ?? null);
      await refreshInstances();
      if (id !== instance.id) return;
      dialog = { type: "pack-result", result: r };
      manual = r.manual;
      updates = []; checked = false;
      await Promise.all([loadContent(), loadPack()]);
    } catch (e) { toast(String(e), true); }
    finally { packBusy = false; }
  }
  /** Minecraft version a pack version is for, if it says exactly one. */
  const packMinecraft = (f: FileRef | null) => (f && f.game_versions.length === 1 ? f.game_versions[0] : null);

  $effect(() => { instance.id; updates = []; checked = false; manual = []; icons = {}; dialog = null; pack = null; });
  $effect(() => { instance.id; loadContent().then(() => { if (!checked && !checking && items.some((i) => i.project_id || i.source === "modrinth")) checkUpdates(); }); });
  $effect(() => { instance.id; instance.source; loadPack(); });
</script>

  {#if pack}
    <div class="pack">
      {#if pack.icon}<img class="cicon" src={pack.icon} alt="" />{:else}<span class="cicon sym"><m3e-icon variant="rounded" name="deployed_code"></m3e-icon></span>{/if}
      <div class="itext">
        <div>From modpack <button class="inline strong" onclick={() => pack?.url && openUrl(pack.url)}>{pack.title}</button>{pack.current ? ` ${pack.current}` : ""}</div>
        <div class="iver">
          {#if packBusy}Updating the pack…
          {:else if pack.latest}<span class="newver">{pack.latest.version_name}</span> is available
          {:else}Up to date{/if}
        </div>
      </div>
      <m3e-button variant="text" size="small" disabled={packBusy} onclick={() => (pickingPackVersion = true)}>
        <m3e-icon variant="rounded" slot="icon" name="history"></m3e-icon>Versions
      </m3e-button>
      {#if pack.latest}
        <m3e-button variant="filled" size="small" disabled={packBusy} onclick={() => (dialog = { type: "pack-confirm", file: pack!.latest })}>
          <m3e-icon variant="rounded" slot="icon" name={packBusy ? "progress_activity" : "upgrade"} class:spin={packBusy}></m3e-icon>{packBusy ? "Updating…" : `Update to ${pack.latest.version_name}`}
        </m3e-button>
      {/if}
    </div>
  {/if}
  {#if manual.length}
    <div class="manual">
      <m3e-icon variant="rounded" name="info"></m3e-icon>
      <div>
        <strong>{manual.length === 1 ? "One file" : `${manual.length} files`} can only be downloaded from CurseForge's website</strong> because the author doesn't allow other apps to fetch them.
        Download {manual.length === 1 ? "it" : "them"} and drop {manual.length === 1 ? "it" : "them"} into the instance's mods folder:
        <div class="links">{#each manual as m}<m3e-button variant="text" size="small" onclick={() => openUrl(m.url)}>{m.name}</m3e-button>{/each}</div>
      </div>
      <m3e-icon-button onclick={() => (manual = [])} aria-label="Dismiss"><m3e-icon variant="rounded" name="close"></m3e-icon></m3e-icon-button>
    </div>
  {/if}
  <div class="content-list">
    {#if items.length === 0 && local.length === 0}
      <div class="nolog">No mods yet. <button class="inline" onclick={() => { app.selected = instance.id; app.view = "browse"; }}>Browse mods</button> to add some{instance.loader.kind === "vanilla" ? " (resource packs, shaders and data packs work on vanilla too)" : ""}.</div>
    {:else}
      {#each sortedItems as i (key(i) + i.path)}
        {@const u = updateOf.get(key(i))}
        {@const off = isDisabled(i.path)}
        {@const needed = deps.required_by[i.path] ?? []}
        <div class="item" class:off>
          {#if icons[i.path]}<img class="cicon" src={icons[i.path]} alt="" loading="lazy" />
          {:else}<span class="cicon sym"><m3e-icon variant="rounded" name={kindIcon(i.kind)}></m3e-icon></span>{/if}
          <div class="itext" title={needed.length ? `Required by ${names(needed)}` : undefined}>
            <div>{i.title}</div>
            <div class="iver">
              {#if u && !i.locked}{i.version_name} <span class="arrow">→</span> <span class="newver">{u.latest}</span>
              {:else}{i.version_name || shown(i.path.split("/").pop() ?? "")}{/if}
              {#if i.dependency && needed.length}<span class="tag">· Required by {shortNames(needed)}</span>
              {:else if i.dependency && orphanPaths.has(i.path)}<span class="tag">· Dependency, no longer needed</span>
              {:else if i.dependency}<span class="tag">· Dependency</span>{/if}
              {#if i.kind === "datapack"}<span class="tag">· Data pack</span>{/if}
              {#if off}<span class="tag">· Disabled</span>{/if}
            </div>
          </div>
          {#if !i.project_id}
            <span class="src pack" title="Installed by a modpack; its source couldn't be identified, so it can't be updated">Modpack</span>
          {:else}
            <span class="src {i.source}">{i.source === "modrinth" ? "Modrinth" : "CurseForge"}</span>
          {/if}
          <span class="slot">
            {#if i.locked}
              <span class="locked" title="Updates locked"><m3e-icon variant="rounded" name="lock" filled></m3e-icon></span>
            {:else if u}
              <m3e-icon-button aria-label="Update {i.title}" title="Update to {u.latest}" disabled={!!updating} onclick={() => update(i)}>
                <m3e-icon variant="rounded" name={updating === key(i) ? "progress_activity" : "upgrade"} class:spin={updating === key(i)}></m3e-icon>
              </m3e-icon-button>
            {/if}
          </span>
          <m3e-icon-button aria-label="More for {i.title}" onclick={() => (menuFor = { item: i })}>
            <m3e-menu-trigger for="content-menu"><m3e-icon variant="rounded" name="more_horiz"></m3e-icon></m3e-menu-trigger>
          </m3e-icon-button>
        </div>
      {/each}
      {#if local.length}
        <div class="group">Local files <span>Added by you, not from Modrinth, CurseForge or a modpack. The launcher won't update them.</span></div>
        {#each sortedLocal as f (f.path)}
          {@const off = isDisabled(f.path)}
          <div class="item" class:off>
            {#if icons[f.path]}<img class="cicon" src={icons[f.path]} alt="" loading="lazy" />
            {:else}<span class="cicon sym"><m3e-icon variant="rounded" name={kindIcon(f.kind)}></m3e-icon></span>{/if}
            <div class="itext"><div>{shown(f.name)}</div><div class="iver">{f.path}{#if off}<span class="tag"> · Disabled</span>{/if}</div></div>
            <span class="src local">Local</span>
            <span class="slot"></span>
            <m3e-icon-button aria-label="More for {f.name}" onclick={() => (menuFor = { local: f })}>
              <m3e-menu-trigger for="content-menu"><m3e-icon variant="rounded" name="more_horiz"></m3e-icon></m3e-menu-trigger>
            </m3e-icon-button>
          </div>
        {/each}
      {/if}
    {/if}
  </div>
  <m3e-menu id="content-menu">
    {#if menuFor?.item?.project_id}
      {@const it = menuFor.item}
      <m3e-menu-item onclick={() => toggleLock(it)}>
        <m3e-icon variant="rounded" slot="icon" name={it.locked ? "lock_open" : "lock"}></m3e-icon>{it.locked ? "Unlock updates" : "Lock updates"}
      </m3e-menu-item>
    {/if}
    {#if menuFor}
      {@const title = menuFor.item?.title ?? shown(menuFor.local?.name ?? "")}
      {@const it = menuFor.item}
      <m3e-menu-item onclick={() => toggle(menuPath, title, it)}>
        <m3e-icon variant="rounded" slot="icon" name={isDisabled(menuPath) ? "toggle_on" : "toggle_off"}></m3e-icon>{isDisabled(menuPath) ? "Enable" : "Disable"}
      </m3e-menu-item>
      <m3e-menu-item onclick={() => removePath(menuPath, title, it)}>
        <m3e-icon variant="rounded" slot="icon" name="delete"></m3e-icon>Remove
      </m3e-menu-item>
    {/if}
  </m3e-menu>
  <div class="logbar">
    {#if checking}
      <span class="status">Checking for updates…</span>
    {:else if checked && unlockedUpdates === 0 && items.some((i) => i.project_id)}
      <span class="status">Everything is up to date</span>
    {/if}
    {#if unlockedUpdates > 0}
      <m3e-button variant="filled" size="small" disabled={!!updating} onclick={() => update()}>
        <m3e-icon variant="rounded" slot="icon" name={updating === "all" ? "progress_activity" : "upgrade"} class:spin={updating === "all"}></m3e-icon>
        {updating === "all" ? "Updating…" : `Update all (${unlockedUpdates})`}
      </m3e-button>
    {:else if items.some((i) => i.project_id)}
      <m3e-button variant="text" size="small" disabled={checking} onclick={checkUpdates}><m3e-icon variant="rounded" slot="icon" name="refresh"></m3e-icon>Check for updates</m3e-button>
    {/if}
    <m3e-button variant="tonal" size="small" onclick={() => { app.selected = instance.id; app.view = "browse"; }}><m3e-icon variant="rounded" slot="icon" name="add"></m3e-icon>Add content</m3e-button>
    <m3e-icon-button aria-label="More content actions">
      <m3e-menu-trigger for="content-more-menu"><m3e-icon variant="rounded" name="more_vert"></m3e-icon></m3e-menu-trigger>
    </m3e-icon-button>
  </div>
  <m3e-menu id="content-more-menu">
    <m3e-menu-item onclick={cleanupAll}>
      <m3e-icon variant="rounded" slot="icon" name="cleaning_services"></m3e-icon>Remove unused libraries{deps.orphans.length ? ` (${deps.orphans.length})` : ""}
    </m3e-menu-item>
    {#if pack}
      <m3e-menu-item onclick={() => (pickingPackVersion = true)}>
        <m3e-icon variant="rounded" slot="icon" name="history"></m3e-icon>Modpack versions…
      </m3e-menu-item>
      <m3e-menu-item onclick={loadPack}>
        <m3e-icon variant="rounded" slot="icon" name="refresh"></m3e-icon>Check for pack update
      </m3e-menu-item>
    {/if}
  </m3e-menu>

{#if pickingPackVersion && pack && packHit}
  <VersionsDialog hit={packHit} kind="modpack" inst={instance} installed={new Set(pack.current_id ? [`${pack.source}:${pack.current_id}`] : [])}
    action="Switch" busyText="Switching…" installedText="Current"
    scope="Every version of the pack, newest first. Switching to an older one downgrades. Your own content and config changes stay."
    oninstall={async (f) => { pickingPackVersion = false; dialog = { type: "pack-confirm", file: f }; }}
    onclose={() => (pickingPackVersion = false)} />
{/if}

{#if dialog?.type === "confirm"}
  {@const d = dialog}
  <Prompt icon="link_off" title={d.title} onclose={() => (dialog = null)}>
    <p>{d.text}</p>
    {#snippet actions()}
      <m3e-button variant="text" onclick={() => (dialog = null)}>Cancel</m3e-button>
      <m3e-button variant="filled" onclick={() => { const run = d.run; dialog = null; run(); }}>{d.action}</m3e-button>
    {/snippet}
  </Prompt>
{:else if dialog?.type === "cleanup"}
  {@const d = dialog}
  <Prompt icon="cleaning_services" title={d.title} onclose={() => (dialog = null)}>
    <p>{d.orphans.length === 1 ? "It was installed as a dependency, and nothing enabled needs it now:" : "They were installed as dependencies, and nothing enabled needs them now:"} {names(d.orphans.map((o) => o.title))}.</p>
    {#snippet actions()}
      <m3e-button variant="text" onclick={() => (dialog = null)}>Keep</m3e-button>
      <m3e-button variant="filled" onclick={() => removeOrphans(d.orphans)}>Remove</m3e-button>
    {/snippet}
  </Prompt>
{:else if dialog?.type === "pack-confirm" && pack}
  {@const d = dialog}
  {@const mc = packMinecraft(d.file)}
  {@const target = d.file?.version_name ?? "the newest version"}
  <Prompt icon="deployed_code_update" title="Switch {pack.title} to {target}?" onclose={() => (dialog = null)}>
    <p>Files from the pack are replaced with the ones in {target}, and files it no longer has are removed. Content you added yourself stays, locked items keep their version, and config files you changed are kept as they are.</p>
    {#if !pack.recorded}<p>This instance was installed before Perfect Launcher kept a list of pack files, so this is a best effort.</p>{/if}
    {#if mc && mc !== instance.minecraft}<p><strong>This changes Minecraft from {instance.minecraft} to {mc}.</strong> Worlds opened in a newer version can't go back, so back them up first.</p>{/if}
    {#snippet actions()}
      <m3e-button variant="text" onclick={() => (dialog = null)}>Cancel</m3e-button>
      <m3e-button variant="filled" onclick={() => updatePack(d.file)}>Switch to {target}</m3e-button>
    {/snippet}
  </Prompt>
{:else if dialog?.type === "pack-result"}
  {@const r = dialog.result}
  <Prompt icon="task_alt" title="{pack?.title ?? instance.name} is now {r.to}" onclose={() => (dialog = null)}>
    <p>Updated from {r.from} to {r.to}: {r.changed === 1 ? "1 file" : `${r.changed} files`} downloaded{r.removed.length ? `, ${r.removed.length === 1 ? "1 file" : `${r.removed.length} files`} removed` : ""}.</p>
    {#each r.notes as n}<p>{n}</p>{/each}
    {#if r.kept_changes.length}
      <p>Kept your changes to {r.kept_changes.length === 1 ? "this file" : "these files"} instead of the pack's new version:</p>
      <ul>{#each r.kept_changes as f}<li>{f}</li>{/each}</ul>
    {/if}
    {#if r.locked.length}<p>Locked, so left at their version: {names(r.locked)}.</p>{/if}
    {#if r.manual.length}<p>{r.manual.length === 1 ? "One file" : `${r.manual.length} files`} must be downloaded from CurseForge's website; see the note above the list.</p>{/if}
    {#snippet actions()}
      <m3e-button variant="filled" onclick={() => (dialog = null)}>Done</m3e-button>
    {/snippet}
  </Prompt>
{/if}

<style>
  .status { flex: 1; font-size: 13px; color: var(--md-sys-color-on-surface-variant); }
  .arrow { opacity: .7; }
  .newver { color: var(--md-sys-color-primary); font-weight: 600; }
  .group { margin: 14px 14px 4px; font-size: 13px; font-weight: 600; color: var(--md-sys-color-on-surface); }
  .group span { display: block; font-weight: 400; color: var(--md-sys-color-on-surface-variant); }
  .src.pack { background: var(--md-sys-color-secondary-container); color: var(--md-sys-color-on-secondary-container); }
  .src.local { background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface-variant); }
  .manual {
    display: flex; gap: 12px; align-items: flex-start; margin: 0; padding: 16px; border-radius: 20px;
    background: var(--md-sys-color-tertiary-container); color: var(--md-sys-color-on-tertiary-container); font-size: 14px;
  }
  .pack {
    display: flex; align-items: center; gap: 12px; padding: 10px 12px 10px 14px; border-radius: 20px;
    background: var(--md-sys-color-secondary-container); color: var(--md-sys-color-on-secondary-container);
  }
  .pack .iver { color: inherit; opacity: .8; }
  .pack .cicon.sym { background: var(--md-sys-color-surface-container-highest); }
  .inline.strong { font-weight: 600; color: inherit; text-decoration: none; }
  .inline.strong:hover { text-decoration: underline; }
  .links { display: flex; flex-wrap: wrap; gap: 4px; margin-top: 6px; }
  .content-list { flex: 1; overflow: auto; display: flex; flex-direction: column; gap: 2px; }
  .item { display: flex; align-items: center; gap: 12px; padding: 8px 8px 8px 14px; border-radius: 16px; }
  .item:hover { background: var(--md-sys-color-surface-container); }
  .itext { flex: 1; min-width: 0; font-size: 15px; }
  .iver { font-size: 12px; color: var(--md-sys-color-on-surface-variant); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .cicon { width: 36px; height: 36px; border-radius: 10px; flex: none; object-fit: cover; image-rendering: pixelated; transition: filter 200ms, opacity 200ms; }
  .cicon.sym { display: grid; place-items: center; background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface-variant); }
  .item.off .cicon { filter: grayscale(1); opacity: .45; }
  .item.off .itext > div:first-child { color: var(--md-sys-color-on-surface-variant); }
  .tag { color: var(--md-sys-color-on-surface-variant); }
  .slot { width: 40px; display: grid; place-items: center; flex: none; }
  .locked { color: var(--md-sys-color-outline); display: grid; place-items: center; cursor: default; }
  .src { font-size: 11px; font-weight: 600; padding: 2px 8px; border-radius: 6px; }
  .src.modrinth { background: var(--md-sys-color-primary-container); color: var(--md-sys-color-on-primary-container); }
  .src.curseforge { background: var(--md-sys-color-tertiary-container); color: var(--md-sys-color-on-tertiary-container); }
  .inline { font: inherit; background: none; border: 0; padding: 0; color: var(--md-sys-color-primary); cursor: pointer; text-decoration: underline; }
</style>
