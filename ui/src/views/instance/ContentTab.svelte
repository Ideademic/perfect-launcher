<script lang="ts">
  import { api, kindIcon, kindFolder, openUrl, projectUrl, revealPath, type DepInfo, type FileRef, type Hit, type Instance, type InstalledItem,
    type Kind, type LocalFile, type ManualDownload, type PackStatus, type PackUpdateResult, type Update } from "../../lib/api";
  import { app, refreshInstances, toast } from "../../lib/state.svelte";
  import { movedToTrash, showInFiles, modKey } from "../../lib/platform";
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
      const paths = new Set([...c.items.map((i) => i.path), ...c.local.map((f) => f.path)]);
      for (const p of [...selected]) if (!paths.has(p)) selected.delete(p);
    } catch { items = []; local = []; deps = { required_by: {}, orphans: [] }; }
    api.contentIcons(id).then((m) => { if (id === instance.id) icons = m; }).catch(() => {});
  }
  const byName = (a: string, b: string) => a.localeCompare(b, undefined, { sensitivity: "base", numeric: true });
  const shown = (name: string) => name.replace(/\.disabled$/, "");
  const isDisabled = (path: string) => path.endsWith(".disabled");
  /** "A, B and C" */
  function names(list: string[]) {
    return list.length <= 1 ? (list[0] ?? "") : `${list.slice(0, -1).join(", ")} and ${list[list.length - 1]}`;
  }
  /** "A, B +3" for tight spaces. */
  const shortNames = (list: string[]) => (list.length > 2 ? `${list.slice(0, 2).join(", ")} +${list.length - 2}` : list.join(", "));
  let orphanPaths = $derived(new Set(deps.orphans.map((o) => o.path)));

  /** The game has the files open: nothing in here may change. */
  let locked = $derived(app.running.includes(instance.id) || !!app.progress[instance.id]);
  const lockedHint = "Quit Minecraft to change mods and packs";

  // ---------- filters ----------
  let query = $state("");
  let kindFilter = $state<Kind | "all">("all");
  let onlyDisabled = $state(false), onlyUpdates = $state(false), onlyLocal = $state(false);
  const KINDS: { kind: Kind; label: string }[] = [
    { kind: "mod", label: "Mods" }, { kind: "resourcepack", label: "Resource packs" }, { kind: "shader", label: "Shaders" }, { kind: "datapack", label: "Data packs" },
  ];
  let counts = $derived(Object.fromEntries(KINDS.map(({ kind }) => [kind, items.filter((i) => i.kind === kind).length + local.filter((f) => f.kind === kind).length])));
  function matches(title: string, path: string, kind: Kind, isLocal: boolean, hasUpdate: boolean) {
    if (kindFilter !== "all" && kind !== kindFilter) return false;
    if (onlyDisabled && !isDisabled(path)) return false;
    if (onlyUpdates && !hasUpdate) return false;
    if (onlyLocal && !isLocal) return false;
    const q = query.trim().toLowerCase();
    return !q || title.toLowerCase().includes(q) || path.toLowerCase().includes(q);
  }
  let visibleItems = $derived([...items].sort((a, b) => byName(a.title, b.title))
    .filter((i) => matches(i.title, i.path, i.kind, false, !!updateOf.get(ukey(i)) && !i.locked)));
  let visibleLocal = $derived([...local].sort((a, b) => byName(shown(a.name), shown(b.name)))
    .filter((f) => matches(shown(f.name), f.path, f.kind, true, false)));
  let filtering = $derived(!!query.trim() || kindFilter !== "all" || onlyDisabled || onlyUpdates || onlyLocal);
  /** Every visible row's path, in order (for Shift-click ranges). */
  let order = $derived([...visibleItems.map((i) => i.path), ...visibleLocal.map((f) => f.path)]);

  // ---------- selection ----------
  let selected = $state(new Set<string>());
  let anchor: string | null = null;
  function select(path: string, e: MouseEvent | KeyboardEvent) {
    if (e.shiftKey && anchor && order.includes(anchor)) {
      const [a, b] = [order.indexOf(anchor), order.indexOf(path)].sort((x, y) => x - y);
      for (const p of order.slice(a, b + 1)) selected.add(p);
    } else {
      if (selected.has(path)) selected.delete(path); else selected.add(path);
      anchor = path;
    }
    selected = new Set(selected);
  }
  /** Cmd/Ctrl-click or Shift-click on a row selects it; a plain click does nothing special. */
  function rowClick(path: string, e: MouseEvent) {
    if ((e.target as HTMLElement).closest("m3e-icon-button, m3e-button, button, input")) return;
    if (e.metaKey || e.ctrlKey || e.shiftKey || selected.size) { e.preventDefault(); select(path, e); }
  }
  let selItems = $derived(items.filter((i) => selected.has(i.path)));
  let selLocal = $derived(local.filter((f) => selected.has(f.path)));
  const clearSelection = () => { selected = new Set(); anchor = null; };
  function selectAllVisible() { selected = new Set(order); }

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

  /** Ask once when enabled items outside `paths` need any of them. */
  function guard(paths: string[], what: string, verb: "Remove" | "Disable", run: () => Promise<void>) {
    const inSet = new Set(paths);
    const titleOf = (p: string) => items.find((i) => i.path === p)?.title;
    const needed = [...new Set(paths.flatMap((p) => (deps.required_by[p] ?? [])))]
      .filter((t) => !items.some((i) => i.title === t && inSet.has(i.path)));
    if (needed.length) {
      const needs = paths.filter((p) => (deps.required_by[p] ?? []).length).map((p) => titleOf(p) ?? p);
      dialog = { type: "confirm", title: `${verb} ${what}?`, text: `${names(needs)} ${needs.length === 1 ? "is" : "are"} needed by ${names(needed)}. ${verb} anyway?`, action: `${verb} anyway`, run };
    } else run();
  }
  /** After removing or disabling `done`, offer to remove dependencies nothing needs any more (one prompt). */
  async function offerCleanup(done: InstalledItem[]) {
    const bySource = new Map<string, string[]>();
    for (const i of done) if (i.requires?.length) bySource.set(i.source, [...(bySource.get(i.source) ?? []), ...i.requires]);
    if (!bySource.size) return;
    try {
      const all: InstalledItem[] = [];
      for (const [source, req] of bySource) all.push(...(await api.contentOrphans(instance.id, source as InstalledItem["source"], [...new Set(req)])));
      const orphans = all.filter((o, n) => all.findIndex((x) => x.path === o.path) === n);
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
      toast(orphans.length === 1 ? `${movedToTrash()}: ${orphans[0].title}` : `${movedToTrash()}: ${orphans.length} libraries`, false, undoRemove(orphans));
    } catch (e) { toast(String(e), true); }
    await loadContent();
  }

  /** Undo for removed tracked items: install the same versions again. */
  function undoRemove(gone: InstalledItem[]) {
    const tracked = gone.filter((i) => i.project_id);
    if (!tracked.length) return undefined;
    const id = instance.id;
    return { label: "Undo", run: async () => {
      try {
        for (const i of tracked) await api.installContent(id, i.source, i.project_id, i.title, i.kind, i.version_id);
        toast(tracked.length === 1 ? `${tracked[0].title} is back` : `${tracked.length} items are back`);
      } catch (e) { toast(String(e), true); }
      if (id === instance.id) await loadContent();
    } };
  }

  /** Enable or disable `paths`; disabling offers Undo and cleanup. */
  async function setEnabled(paths: string[], enabled: boolean, what: string) {
    const changed: string[] = [];
    const before = items.filter((i) => paths.includes(i.path));
    for (const path of paths) {
      if (isDisabled(path) !== enabled) continue;
      try {
        const np = await api.setContentEnabled(instance.id, path, enabled);
        if (icons[path]) { icons[np] = icons[path]; delete icons[path]; }
        changed.push(np);
      } catch (e) { toast(String(e), true); break; }
    }
    await loadContent();
    if (!changed.length) return;
    if (!enabled) {
      const id = instance.id;
      toast(`Disabled ${what}`, false, { label: "Undo", run: async () => {
        for (const p of changed) { try { await api.setContentEnabled(id, p, true); } catch (e) { toast(String(e), true); break; } }
        if (id === instance.id) await loadContent();
      } });
      await offerCleanup(before);
    }
  }
  function toggle(path: string, title: string) {
    if (isDisabled(path)) { setEnabled([path], true, title); return; }
    guard([path], title, "Disable", () => setEnabled([path], false, title));
  }
  async function removePaths(paths: string[], what: string) {
    const gone = items.filter((i) => paths.includes(i.path));
    try {
      if (paths.length === 1) await api.removeContentFile(instance.id, paths[0]);
      else await api.removeContentFiles(instance.id, paths);
      toast(`${movedToTrash()}: ${what}`, false, undoRemove(gone));
    } catch (e) { toast(String(e), true); }
    clearSelection();
    await loadContent();
    await offerCleanup(gone);
  }
  function removePath(path: string, title: string) {
    guard([path], title, "Remove", () => removePaths([path], title));
  }

  // ---------- bulk actions ----------
  let what = $derived(selected.size === 1 ? (selItems[0]?.title ?? shown(selLocal[0]?.name ?? "")) : `${selected.size} items`);
  const bulkEnable = () => setEnabled([...selected], true, what);
  const bulkDisable = () => { const ps = [...selected]; guard(ps, what, "Disable", () => setEnabled(ps, false, what)); };
  const bulkRemove = () => { const ps = [...selected]; const w = what; guard(ps, w, "Remove", () => removePaths(ps, w)); };
  async function bulkLock(lock: boolean) {
    for (const i of selItems.filter((i) => i.project_id && i.locked !== lock)) {
      try { await api.setContentLocked(instance.id, i.source, i.project_id, lock); i.locked = lock; } catch (e) { toast(String(e), true); break; }
    }
    if (lock) updates = updates.filter((u) => !selItems.some((i) => i.locked && ukey(i) === ukey(u)));
    else if (checked) checkUpdates();
  }
  async function bulkUpdate() {
    const todo = selItems.filter((i) => !i.locked && updateOf.get(ukey(i)));
    if (!todo.length) { toast("No updates for the selected items"); return; }
    updating = "all";
    const id = instance.id;
    const done: Update[] = [];
    try {
      for (const i of todo) {
        const r = await api.updateContent(id, i.source, i.project_id);
        done.push(...r.updated);
        addManual(r.manual, i.kind);
        for (const n of r.notices) toast(n, true);
      }
      toast(done.length === 1 ? `Updated ${done[0].title}` : `Updated ${done.length} items`);
    } catch (e) { toast(String(e), true); }
    finally { updating = null; }
    const gone = new Set(done.map(ukey));
    updates = updates.filter((u) => !gone.has(ukey(u)));
    app.updateCounts[instance.id] = updates.length;
    if (id === instance.id) await loadContent();
  }

  // ---------- updates ----------
  let updates = $state<Update[]>([]);
  let checking = $state(false), checked = $state(false);
  let updating = $state<string | null>(null); // "all", or a ukey
  /** Items are told apart by site, project and kind (a project can be a mod and a data pack). */
  const ukey = (i: { source: string; project_id: string; kind?: string }) => `${i.source}:${i.project_id}:${i.kind ?? "mod"}`;
  let updateOf = $derived(new Map(updates.map((u) => [ukey(u), u])));
  async function checkUpdates() {
    const id = instance.id;
    checking = true;
    try {
      const r = await api.checkUpdates(id);
      if (id !== instance.id) return; // switched instances while checking
      updates = r.updates; checked = true;
      app.updateCounts[id] = r.updates.length;
      for (const n of r.notices) toast(n, true);
      await loadContent(); // the check can identify modpack files and learn dependencies
    } catch (e) { toast(String(e), true); }
    finally { checking = false; }
  }
  /** Files that must be downloaded by hand, with the kind of content they are. */
  let manual = $state<(ManualDownload & { kind: Kind })[]>([]);
  function addManual(list: ManualDownload[], kind: Kind) {
    manual = [...manual, ...list.filter((m) => !manual.some((x) => x.url === m.url)).map((m) => ({ ...m, kind }))];
  }
  let manualFolders = $derived([...new Set(manual.map((m) => kindFolder(m.kind)))]);
  async function update(i?: InstalledItem) {
    updating = i ? ukey(i) : "all";
    const id = instance.id;
    try {
      const r = await api.updateContent(id, i?.source ?? null, i?.project_id ?? null);
      if (id !== instance.id) return;
      for (const n of r.notices) toast(n, true);
      // A whole update doesn't say which kind each manual file is; find it by title.
      for (const m of r.manual) addManual([m], i?.kind ?? items.find((x) => x.title === m.name || x.project_id === m.name)?.kind ?? "mod");
      if (!r.manual.length) toast(r.updated.length === 0 ? "Already up to date" : r.updated.length === 1 ? `Updated ${r.updated[0].title}` : `Updated ${r.updated.length} items`);
      const done = new Set(r.updated.map(ukey));
      updates = updates.filter((u) => !done.has(ukey(u)));
      app.updateCounts[id] = updates.length;
      await loadContent();
    } catch (e) { toast(String(e), true); }
    finally { updating = null; }
  }
  async function toggleLock(i: InstalledItem) {
    try {
      await api.setContentLocked(instance.id, i.source, i.project_id, !i.locked);
      i.locked = !i.locked;
      // Unlocking may reveal an update; locking hides one.
      if (i.locked) updates = updates.filter((u) => ukey(u) !== ukey(i));
      else if (checked) checkUpdates();
    } catch (e) { toast(String(e), true); }
  }
  let unlockedUpdates = $derived(updates.length);

  // ---------- identify local files ----------
  let identifying = $state(false);
  async function identify(force: boolean) {
    const id = instance.id;
    identifying = true;
    try {
      const r = await api.identifyContent(id, force);
      if (id !== instance.id) return;
      if (force) for (const n of r.notices) toast(n, true);
      if (r.items.length) {
        // Files the person downloaded by hand from CurseForge are in now.
        manual = manual.filter((m) => !r.items.some((i) => i.title === m.name || i.project_id === m.name));
        toast(r.items.length === 1 ? `Recognised ${r.items[0].title}: it now gets updates` : `Recognised ${r.items.length} of your files: they now get updates`);
        await loadContent();
        if (checked) checkUpdates();
      } else if (force) toast(local.length ? "None of your own files were found on Modrinth or CurseForge" : "Nothing to identify: everything here is already tracked");
    } catch (e) { if (force) toast(String(e), true); }
    finally { identifying = false; }
  }

  // ---------- change version ----------
  let versionsFor = $state<InstalledItem | null>(null);
  let versionsHit = $derived<Hit | null>(versionsFor && {
    source: versionsFor.source, id: versionsFor.project_id, slug: versionsFor.project_id, title: versionsFor.title, summary: "", author: "",
    icon: icons[versionsFor.path] ?? null, downloads: 0, url: projectUrl(versionsFor.source, versionsFor.project_id), others: [],
  });
  async function switchVersion(i: InstalledItem, f: FileRef) {
    const id = instance.id;
    try {
      const m = await api.installContent(id, f.source, f.project_id, i.title, i.kind, f.version_id);
      addManual(m, i.kind);
      versionsFor = null;
      await loadContent();
      updates = updates.filter((u) => ukey(u) !== ukey(i));
      const now = items.find((x) => x.source === i.source && x.project_id === i.project_id && x.kind === i.kind);
      if (now && !now.locked) {
        toast(`${i.title} is now ${f.version_name}. Lock it so updates keep this version?`, false, { label: "Lock", run: () => toggleLock(now) });
      } else toast(`${i.title} is now ${f.version_name}`);
    } catch (e) { toast(String(e), true); }
  }
  async function reveal(path: string) {
    try { await revealPath(`${await api.instanceFolder(instance.id)}/${path}`); } catch (e) { toast(String(e), true); }
  }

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
      addManual(r.manual, "mod");
      updates = []; checked = false;
      await Promise.all([loadContent(), loadPack()]);
    } catch (e) { toast(String(e), true); }
    finally { packBusy = false; }
  }
  /** Minecraft version a pack version is for, if it says exactly one. */
  const packMinecraft = (f: FileRef | null) => (f && f.game_versions.length === 1 ? f.game_versions[0] : null);

  /** Files dropped on the window and added here (App.svelte) bump this. */
  let dropTick = $derived(app.contentAdded[instance.id] ?? 0);
  $effect(() => { if (dropTick) loadContent().then(() => identify(false)); });

  $effect(() => { instance.id; updates = []; checked = false; manual = []; icons = {}; dialog = null; pack = null; selected = new Set(); });
  $effect(() => {
    instance.id;
    loadContent().then(() => {
      if (!checked && !checking && items.some((i) => i.project_id || i.source === "modrinth")) checkUpdates();
      if (local.length || items.some((i) => !i.project_id)) identify(false);
    });
  });
  $effect(() => { instance.id; instance.source; loadPack(); });
</script>

<svelte:window onkeydown={(e) => {
  if (e.key === "Escape" && selected.size && !dialog) clearSelection();
  if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "a" && !(e.target as HTMLElement).closest("input, textarea") && order.length) { e.preventDefault(); selectAllVisible(); }
}} />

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
        <m3e-button variant="filled" size="small" disabled={packBusy || locked} title={locked ? lockedHint : undefined} onclick={() => (dialog = { type: "pack-confirm", file: pack!.latest })}>
          <m3e-icon variant="rounded" slot="icon" name={packBusy ? "progress_activity" : "upgrade"} class:spin={packBusy}></m3e-icon>{packBusy ? "Updating…" : `Update to ${pack.latest.version_name}`}
        </m3e-button>
      {/if}
    </div>
  {/if}
  {#if locked}
    <div class="running"><m3e-icon variant="rounded" name="lock"></m3e-icon>{lockedHint}: the game has them open{app.progress[instance.id] ? " (it's starting)" : ""}.</div>
  {/if}
  {#if manual.length}
    <div class="manual">
      <m3e-icon variant="rounded" name="info"></m3e-icon>
      <div>
        <strong>{manual.length === 1 ? "One file" : `${manual.length} files`} can only be downloaded from CurseForge's website</strong> because the author doesn't allow other apps to fetch them.
        Download {manual.length === 1 ? "it" : "them"} and drop {manual.length === 1 ? "it" : "them"} onto this window (or into the instance's {names(manualFolders)} folder{manualFolders.length > 1 ? "s" : ""}):
        <div class="links">{#each manual as m}<m3e-button variant="text" size="small" onclick={() => openUrl(m.url)}>{m.name}</m3e-button>{/each}</div>
      </div>
      <m3e-icon-button onclick={() => (manual = [])} aria-label="Dismiss"><m3e-icon variant="rounded" name="close"></m3e-icon></m3e-icon-button>
    </div>
  {/if}

  {#if items.length || local.length}
    <div class="filters">
      <div class="search">
        <m3e-icon variant="rounded" name="search"></m3e-icon>
        <input placeholder="Filter content" bind:value={query} aria-label="Filter content" />
        {#if query}<button class="clear" onclick={() => (query = "")} aria-label="Clear filter"><m3e-icon variant="rounded" name="close"></m3e-icon></button>{/if}
      </div>
      <div class="chips" role="group" aria-label="Type">
        <button class="chip" class:on={kindFilter === "all"} onclick={() => (kindFilter = "all")}>All <span>{items.length + local.length}</span></button>
        {#each KINDS.filter((k) => counts[k.kind]) as k (k.kind)}
          <button class="chip" class:on={kindFilter === k.kind} onclick={() => (kindFilter = kindFilter === k.kind ? "all" : k.kind)}>{k.label} <span>{counts[k.kind]}</span></button>
        {/each}
        <span class="sep"></span>
        <button class="chip" class:on={onlyDisabled} onclick={() => (onlyDisabled = !onlyDisabled)}>{#if onlyDisabled}<m3e-icon variant="rounded" name="check"></m3e-icon>{/if}Disabled only</button>
        <button class="chip" class:on={onlyUpdates} onclick={() => (onlyUpdates = !onlyUpdates)}>{#if onlyUpdates}<m3e-icon variant="rounded" name="check"></m3e-icon>{/if}Has update</button>
        <button class="chip" class:on={onlyLocal} onclick={() => (onlyLocal = !onlyLocal)}>{#if onlyLocal}<m3e-icon variant="rounded" name="check"></m3e-icon>{/if}Local</button>
      </div>
    </div>
  {/if}

  {#if selected.size}
    <div class="selbar" role="toolbar" aria-label="Selected content">
      <m3e-icon-button aria-label="Clear selection" title="Clear selection (Esc)" onclick={clearSelection}><m3e-icon variant="rounded" name="close"></m3e-icon></m3e-icon-button>
      <span class="selcount">{selected.size} selected</span>
      <m3e-button variant="text" size="small" disabled={locked} onclick={bulkEnable}><m3e-icon variant="rounded" slot="icon" name="toggle_on"></m3e-icon>Enable</m3e-button>
      <m3e-button variant="text" size="small" disabled={locked} onclick={bulkDisable}><m3e-icon variant="rounded" slot="icon" name="toggle_off"></m3e-icon>Disable</m3e-button>
      <m3e-button variant="text" size="small" disabled={locked || !!updating || !selItems.some((i) => !i.locked && updateOf.get(ukey(i)))} onclick={bulkUpdate}><m3e-icon variant="rounded" slot="icon" name="upgrade"></m3e-icon>Update</m3e-button>
      <m3e-icon-button aria-label="More for the selection" title="More">
        <m3e-menu-trigger for="sel-menu"><m3e-icon variant="rounded" name="more_horiz"></m3e-icon></m3e-menu-trigger>
      </m3e-icon-button>
      <span class="grow"></span>
      <m3e-button variant="tonal" size="small" class="danger-tonal" disabled={locked} onclick={bulkRemove}><m3e-icon variant="rounded" slot="icon" name="delete"></m3e-icon>Remove</m3e-button>
    </div>
    <m3e-menu id="sel-menu">
      <m3e-menu-item disabled={!selItems.some((i) => i.project_id && !i.locked)} onclick={() => bulkLock(true)}><m3e-icon variant="rounded" slot="icon" name="lock"></m3e-icon>Lock updates</m3e-menu-item>
      <m3e-menu-item disabled={!selItems.some((i) => i.locked)} onclick={() => bulkLock(false)}><m3e-icon variant="rounded" slot="icon" name="lock_open"></m3e-icon>Unlock updates</m3e-menu-item>
      <m3e-menu-item onclick={selectAllVisible}><m3e-icon variant="rounded" slot="icon" name="select_all"></m3e-icon>Select all shown ({modKey}A)</m3e-menu-item>
    </m3e-menu>
  {/if}

  <div class="content-list" class:selecting={selected.size > 0}>
    {#if items.length === 0 && local.length === 0}
      <div class="nolog">No mods yet. <button class="inline" onclick={() => { app.selected = instance.id; app.view = "browse"; }}>Browse mods</button> to add some, or drop files onto this window{instance.loader.kind === "vanilla" ? " (resource packs, shaders and data packs work on vanilla too)" : ""}.</div>
    {:else if order.length === 0}
      <div class="nolog">Nothing matches the filter. <button class="inline" onclick={() => { query = ""; kindFilter = "all"; onlyDisabled = onlyUpdates = onlyLocal = false; }}>Show everything</button></div>
    {:else}
      {#each visibleItems as i (i.path)}
        {@const u = updateOf.get(ukey(i))}
        {@const off = isDisabled(i.path)}
        {@const needed = deps.required_by[i.path] ?? []}
        <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
        <div class="item" class:off class:sel={selected.has(i.path)} onclick={(e) => rowClick(i.path, e)}>
          <input type="checkbox" class="pick" checked={selected.has(i.path)} aria-label="Select {i.title}" onclick={(e) => { e.stopPropagation(); select(i.path, e); }} />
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
              <m3e-icon-button aria-label="Update {i.title}" title={locked ? lockedHint : `Update to ${u.latest}`} disabled={!!updating || locked} onclick={() => update(i)}>
                <m3e-icon variant="rounded" name={updating === ukey(i) ? "progress_activity" : "upgrade"} class:spin={updating === ukey(i)}></m3e-icon>
              </m3e-icon-button>
            {/if}
          </span>
          <m3e-icon-button aria-label="More for {i.title}" onclick={() => (menuFor = { item: i })}>
            <m3e-menu-trigger for="content-menu"><m3e-icon variant="rounded" name="more_horiz"></m3e-icon></m3e-menu-trigger>
          </m3e-icon-button>
        </div>
      {/each}
      {#if visibleLocal.length}
        <div class="group">Local files <span>Added by you, not from Modrinth, CurseForge or a modpack, and not found on either site. The launcher won't update them.</span></div>
        {#each visibleLocal as f (f.path)}
          {@const off = isDisabled(f.path)}
          <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
          <div class="item" class:off class:sel={selected.has(f.path)} onclick={(e) => rowClick(f.path, e)}>
            <input type="checkbox" class="pick" checked={selected.has(f.path)} aria-label="Select {shown(f.name)}" onclick={(e) => { e.stopPropagation(); select(f.path, e); }} />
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
      <m3e-menu-item disabled={locked} onclick={() => (versionsFor = it)}>
        <m3e-icon variant="rounded" slot="icon" name="history"></m3e-icon>Change version…
      </m3e-menu-item>
      <m3e-menu-item onclick={() => toggleLock(it)}>
        <m3e-icon variant="rounded" slot="icon" name={it.locked ? "lock_open" : "lock"}></m3e-icon>{it.locked ? "Unlock updates" : "Lock updates"}
      </m3e-menu-item>
      <m3e-menu-item onclick={() => openUrl(projectUrl(it.source, it.project_id))}>
        <m3e-icon variant="rounded" slot="icon" name="open_in_new"></m3e-icon>Open on {it.source === "modrinth" ? "Modrinth" : "CurseForge"}
      </m3e-menu-item>
    {/if}
    {#if menuFor}
      {@const title = menuFor.item?.title ?? shown(menuFor.local?.name ?? "")}
      <m3e-menu-item onclick={() => reveal(menuPath)}>
        <m3e-icon variant="rounded" slot="icon" name="folder_open"></m3e-icon>{showInFiles()}
      </m3e-menu-item>
      <m3e-menu-item disabled={locked} onclick={() => toggle(menuPath, title)}>
        <m3e-icon variant="rounded" slot="icon" name={isDisabled(menuPath) ? "toggle_on" : "toggle_off"}></m3e-icon>{isDisabled(menuPath) ? "Enable" : "Disable"}
      </m3e-menu-item>
      <m3e-menu-item disabled={locked} onclick={() => removePath(menuPath, title)}>
        <m3e-icon variant="rounded" slot="icon" name="delete"></m3e-icon>Remove
      </m3e-menu-item>
    {/if}
  </m3e-menu>
  <div class="logbar">
    {#if checking}
      <span class="status">Checking for updates…</span>
    {:else if identifying}
      <span class="status">Looking up your files on Modrinth and CurseForge…</span>
    {:else if checked && unlockedUpdates === 0 && items.some((i) => i.project_id)}
      <span class="status">Everything is up to date</span>
    {:else}
      <span class="status hint">{modKey}-click or Shift-click to select several</span>
    {/if}
    {#if unlockedUpdates > 0}
      <m3e-button variant="filled" size="small" disabled={!!updating || locked} title={locked ? lockedHint : undefined} onclick={() => update()}>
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
    <m3e-menu-item disabled={identifying} onclick={() => identify(true)}>
      <m3e-icon variant="rounded" slot="icon" name="manage_search"></m3e-icon>Identify local files
    </m3e-menu-item>
    <m3e-menu-item disabled={locked} onclick={cleanupAll}>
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

{#if versionsFor && versionsHit}
  {@const it = versionsFor}
  <VersionsDialog hit={versionsHit} kind={it.kind} inst={instance} installed={new Set([`${it.source}:${it.version_id}`])}
    action="Switch" busyText="Switching…" installedText="Installed"
    scope="Every version made for this instance, newest first. Pick an older one to go back to it."
    oninstall={(f) => switchVersion(it, f)} onclose={() => (versionsFor = null)} />
{/if}

{#if pickingPackVersion && pack && packHit}
  <VersionsDialog hit={packHit} kind="modpack" inst={instance} installed={new Set(pack.current_id ? [`${pack.source}:${pack.current_id}`] : [])}
    action="Switch" busyText="Switching…" installedText="Current"
    scope="Every version of the pack, newest first. Switching to an older one downgrades. Your own content and config changes stay."
    oninstall={async (f) => { pickingPackVersion = false; dialog = { type: "pack-confirm", file: f }; }}
    onclose={() => (pickingPackVersion = false)} />
{/if}

{#if dialog?.type === "confirm"}
  {@const d = dialog}
  <Prompt icon="link_off" title={d.title} onclose={() => (dialog = null)} onsubmit={() => { const run = d.run; dialog = null; run(); }}>
    <p>{d.text}</p>
    {#snippet actions()}
      <m3e-button variant="text" onclick={() => (dialog = null)}>Cancel</m3e-button>
      <m3e-button variant="filled" onclick={() => { const run = d.run; dialog = null; run(); }}>{d.action}</m3e-button>
    {/snippet}
  </Prompt>
{:else if dialog?.type === "cleanup"}
  {@const d = dialog}
  <Prompt icon="cleaning_services" title={d.title} onclose={() => (dialog = null)} onsubmit={() => removeOrphans(d.orphans)}>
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
  <Prompt icon="deployed_code_update" title="Switch {pack.title} to {target}?" onclose={() => (dialog = null)} onsubmit={() => updatePack(d.file)}>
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
  <Prompt icon="task_alt" title="{pack?.title ?? instance.name} is now {r.to}" onclose={() => (dialog = null)} onsubmit={() => (dialog = null)}>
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
  .status.hint { opacity: .75; }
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
  .running {
    display: flex; gap: 10px; align-items: center; padding: 10px 14px; border-radius: 16px; font-size: 14px; --m3e-icon-size: 20px;
    background: var(--md-sys-color-secondary-container); color: var(--md-sys-color-on-secondary-container);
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
  .filters { display: flex; flex-direction: column; gap: 8px; }
  .search {
    display: flex; align-items: center; gap: 8px; height: 40px; padding: 0 8px 0 14px; border-radius: 20px;
    background: var(--md-sys-color-surface-container-high); color: var(--md-sys-color-on-surface-variant); --m3e-icon-size: 20px;
  }
  .search input { flex: 1; min-width: 0; border: 0; outline: 0; background: transparent; color: var(--md-sys-color-on-surface); font: inherit; font-size: 14px; }
  .clear { border: 0; background: none; color: inherit; cursor: pointer; display: grid; place-items: center; width: 28px; height: 28px; border-radius: 14px; }
  .clear:hover { background: var(--md-sys-color-surface-container-highest); }
  .chips { display: flex; gap: 6px; flex-wrap: wrap; align-items: center; }
  .chip {
    font: inherit; font-size: 13px; font-weight: 500; height: 32px; padding: 0 12px; border-radius: 8px; cursor: pointer;
    display: inline-flex; align-items: center; gap: 6px; --m3e-icon-size: 16px;
    border: 1px solid var(--md-sys-color-outline-variant); background: transparent; color: var(--md-sys-color-on-surface-variant);
    transition: border-radius 300ms cubic-bezier(.2, 1.4, .4, 1), background 150ms;
  }
  .chip span { opacity: .7; font-weight: 400; }
  .chip.on { background: var(--md-sys-color-secondary-container); color: var(--md-sys-color-on-secondary-container); border-color: transparent; border-radius: 16px; }
  .sep { width: 1px; height: 20px; background: var(--md-sys-color-outline-variant); margin: 0 4px; }
  .selbar {
    display: flex; align-items: center; gap: 4px; padding: 4px 8px 4px 4px; border-radius: 20px; flex-wrap: wrap;
    background: var(--md-sys-color-secondary-container); color: var(--md-sys-color-on-secondary-container);
    --m3e-icon-button-icon-color: var(--md-sys-color-on-secondary-container);
    --m3e-text-button-label-text-color: var(--md-sys-color-on-secondary-container);
    --m3e-text-button-icon-color: var(--md-sys-color-on-secondary-container);
  }
  .selcount { font-weight: 600; font-size: 14px; margin-right: 8px; }
  .grow { flex: 1; }
  .danger-tonal { --m3e-tonal-button-container-color: var(--md-sys-color-error-container); --m3e-tonal-button-label-text-color: var(--md-sys-color-on-error-container); --m3e-tonal-button-icon-color: var(--md-sys-color-on-error-container); }
  .content-list { flex: 1; overflow: auto; display: flex; flex-direction: column; gap: 2px; }
  .item { display: flex; align-items: center; gap: 12px; padding: 8px 8px 8px 10px; border-radius: 16px; user-select: none; }
  .item:hover { background: var(--md-sys-color-surface-container); }
  .item.sel { background: var(--md-sys-color-secondary-container); }
  .pick { width: 18px; height: 18px; flex: none; margin: 0; accent-color: var(--md-sys-color-primary); opacity: 0; transition: opacity 120ms; cursor: pointer; }
  .item:hover .pick, .item.sel .pick, .selecting .pick, .pick:focus-visible { opacity: 1; }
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
