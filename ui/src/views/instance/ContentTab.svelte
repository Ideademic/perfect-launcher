<script lang="ts">
  import { api, kindIcon, kindFolder, openUrl, revealPath, type DepInfo, type FileRef, type Hit, type Instance, type InstalledItem,
    type Kind, type LocalFile, type ManualDownload, type PackContent, type PackStatus, type Pending, type PackUpdateResult, type Update } from "../../lib/api";
  import { app, browseFor, refreshInstances, toast } from "../../lib/state.svelte";
  import { movedToTrash, showInFiles, modKey } from "../../lib/platform";
  import { t, formatList } from "../../lib/i18n/index.svelte";
  import Prompt from "../../components/Prompt.svelte";
  import VersionsDialog from "../../components/VersionsDialog.svelte";
  import SourceBadges from "../../components/SourceBadges.svelte";
  import PackHeader from "./PackHeader.svelte";
  import { projectPage, sourceName, sources } from "../../lib/sources.svelte";

  let { instance }: { instance: Instance } = $props();
  let items = $state<InstalledItem[]>([]);
  let local = $state<LocalFile[]>([]);
  /** Files an import couldn't download (a source not added, a private file without a key). */
  let pending = $state<Pending[]>([]);
  let icons = $state<Record<string, string>>({});
  let deps = $state<DepInfo>({ required_by: {}, orphans: [] });
  async function loadContent() {
    const id = instance.id;
    try {
      // With the pack's content list, so pack files never flash in the person's own list.
      const [c, d, p] = await Promise.all([api.listContent(id), api.contentDeps(id), isPack(instance.source) ? api.packContent(id).catch(() => null) : Promise.resolve(null)]);
      if (id !== instance.id) return;
      items = c.items; local = c.local; pending = c.pending ?? []; deps = d; packInfo = p;
      const paths = new Set([...c.items.map((i) => i.path), ...c.local.map((f) => f.path)]);
      for (const p of [...selected]) if (!paths.has(p)) selected.delete(p);
    } catch { items = []; local = []; deps = { required_by: {}, orphans: [] }; }
    api.contentIcons(id).then((m) => { if (id === instance.id) icons = m; }).catch(() => {});
  }
  // ---------- downloads an import couldn't do ----------
  let retrying = $state<string | null>(null);
  const normUrl = (u: string | null | undefined) => (u ?? "").trim().replace(/\/+$/, "").replace(/\.git$/, "").toLowerCase();
  const packSourceAdded = (s: NonNullable<Pending["source"]>) =>
    sources.list.some((x) => !x.builtin && normUrl(x.url) === normUrl(s.url) && (x.git_ref ?? "") === (s.git_ref ?? ""));
  /** Try again: a source that isn't added (or a download that still fails) opens the add-source / API key dialog. */
  async function retryPending(p: Pending) {
    const review = (left: Pending[]) => { sources.review = { instance: instance.id, name: instance.name, pending: left, missing: p.source && !packSourceAdded(p.source) ? [p.source] : [] }; };
    if (p.source && !packSourceAdded(p.source)) { review([p]); return; }
    retrying = p.path;
    try {
      const left = await api.retryPending(instance.id, [p.path]);
      const still = left.find((x) => x.path === p.path);
      if (still && p.source) review([still]);
      else if (still) toast(still.error, true);
      await loadContent();
    } catch (e) { toast(String(e), true); }
    finally { retrying = null; }
  }
  async function dropPending(p: Pending) {
    try { pending = await api.removePending(instance.id, p.path); } catch (e) { toast(String(e), true); }
  }

  const byName = (a: string, b: string) => a.localeCompare(b, undefined, { sensitivity: "base", numeric: true });
  const shown = (name: string) => name.replace(/\.disabled$/, "");
  const isDisabled = (path: string) => path.endsWith(".disabled");
  /** "A, B and C" */
  const names = (list: string[]) => formatList(list);
  /** "A, B +3" for tight spaces. */
  const shortNames = (list: string[]) => (list.length > 2 ? `${list.slice(0, 2).join(", ")} +${list.length - 2}` : list.join(", "));
  let orphanPaths = $derived(new Set(deps.orphans.map((o) => o.path)));

  /** The game has the files open: nothing in here may change. */
  let locked = $derived(app.running.includes(instance.id) || !!app.progress[instance.id]);
  let lockedHint = $derived(t("content.lockedHint"));

  // ---------- filters ----------
  let query = $state("");
  let kindFilter = $state<Kind | "all">("all");
  let onlyDisabled = $state(false), onlyUpdates = $state(false), onlyLocal = $state(false);
  const KINDS: { kind: Kind }[] = [{ kind: "mod" }, { kind: "resourcepack" }, { kind: "shader" }, { kind: "datapack" }];
  let counts = $derived(Object.fromEntries(KINDS.map(({ kind }) => [kind, items.filter((i) => i.kind === kind).length + local.filter((f) => f.kind === kind).length])));
  function matches(title: string, path: string, kind: Kind, isLocal: boolean, hasUpdate: boolean) {
    if (kindFilter !== "all" && kind !== kindFilter) return false;
    if (onlyDisabled && !isDisabled(path)) return false;
    if (onlyUpdates && !hasUpdate) return false;
    if (onlyLocal && !isLocal) return false;
    const q = query.trim().toLowerCase();
    return !q || title.toLowerCase().includes(q) || path.toLowerCase().includes(q);
  }
  /** One list: tracked items and local files together, by name (local ones get a "Local" badge). */
  type Row = { path: string; title: string; kind: Kind; item: InstalledItem | null; file: LocalFile | null };
  let rows = $derived<Row[]>([
    ...items.map((i) => ({ path: i.path, title: i.title, kind: i.kind, item: i, file: null })),
    ...local.map((f) => ({ path: f.path, title: shown(f.name), kind: f.kind, item: null, file: f })),
  ].sort((a, b) => byName(a.title, b.title)));
  const rowMatches = (r: Row) => matches(r.title, r.path, r.kind, !!r.file, !!r.item && !!updateOf.get(ukey(r.item)) && !r.item.locked && !inPack(r.path));
  let filtering = $derived(!!query.trim() || kindFilter !== "all" || onlyDisabled || onlyUpdates || onlyLocal);
  /** The pack's content (a modpack instance), in its own collapsible section above the person's own. */
  let visiblePack = $derived(rows.filter((r) => packSet.has(r.path) && rowMatches(r)));
  let visibleOwn = $derived(rows.filter((r) => !packSet.has(r.path) && rowMatches(r)));
  let packOpen = $state(false);
  /** Filters look inside the pack section too. */
  let packShown = $derived(packOpen || filtering);
  /** Every visible row that can be selected, in order (for Shift-click ranges). */
  let order = $derived([...(packShown ? visiblePack : []), ...visibleOwn].map((r) => r.path));

  // ---------- the modpack's own content ----------
  // Not the per-item "Lock updates" (Installed.locked, which pins a version): the pack's own files update with
  // the pack only, can be disabled but not removed, and another version of one goes in beside it as the
  // person's own (`over_pack`), with the pack's kept disabled.
  let packInfo = $state<PackContent | null>(null);
  let packSet = $derived(new Set(packInfo?.paths ?? []));
  const inPack = (path: string) => packSet.has(path);
  /** The other copy of the same project, if any: the pack's file and the person's own version of it. */
  const partnerOf = (i: InstalledItem) =>
    items.find((o) => o.path !== i.path && !!o.project_id && o.source === i.source && o.project_id === i.project_id && o.kind === i.kind);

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
  /** The selection includes the modpack's own files, which can't be removed (only disabled). */
  let packSelected = $derived([...selected].some(inPack));
  const clearSelection = () => { selected = new Set(); anchor = null; };
  function selectAllVisible() { selected = new Set(order); }

  // A confirm/cleanup/result dialog; one at a time.
  type Dialog =
    | { type: "confirm"; title: string; text: string; action: string; run: () => Promise<void> }
    | { type: "cleanup"; title: string; orphans: InstalledItem[] }
    | { type: "pack-confirm"; file: FileRef | null }
    | { type: "pack-result"; result: PackUpdateResult }
    | { type: "pack-restore"; path: string; title: string; version: string };
  let dialog = $state<Dialog | null>(null);

  // One shared "…" menu; the row that opened it is remembered here.
  let menuFor = $state<{ item?: InstalledItem; local?: LocalFile } | null>(null);
  let menuPath = $derived(menuFor?.item?.path ?? menuFor?.local?.path ?? "");
  /** The menu's row is one of the modpack's own files (no removing, no single updates). */
  let menuInPack = $derived(!!menuPath && inPack(menuPath));

  /** Ask once when enabled items outside `paths` need any of them. */
  function guard(paths: string[], what: string, verb: "Remove" | "Disable", run: () => Promise<void>) {
    const inSet = new Set(paths);
    const titleOf = (p: string) => items.find((i) => i.path === p)?.title;
    const needed = [...new Set(paths.flatMap((p) => (deps.required_by[p] ?? [])))]
      .filter((t) => !items.some((i) => i.title === t && inSet.has(i.path)));
    if (needed.length) {
      const needs = paths.filter((p) => (deps.required_by[p] ?? []).length).map((p) => titleOf(p) ?? p);
      const params = { count: needs.length, needs: names(needs), needed: names(needed) };
      dialog = verb === "Remove"
        ? { type: "confirm", title: t("content.removeQ", { what }), text: t("content.removeNeeded", params), action: t("content.removeAnyway"), run }
        : { type: "confirm", title: t("content.disableQ", { what }), text: t("content.disableNeeded", params), action: t("content.disableAnyway"), run };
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
      const orphans = all.filter((o, n) => all.findIndex((x) => x.path === o.path) === n && !inPack(o.path));
      if (orphans.length) dialog = { type: "cleanup", title: t("content.cleanupAfterTitle", { count: orphans.length }), orphans };
    } catch { /* cleanup is optional */ }
  }
  /** Unused libraries, not counting the modpack's own files (those can't be removed). */
  let orphansFree = $derived(deps.orphans.filter((o) => !inPack(o.path)));
  function cleanupAll() {
    if (!orphansFree.length) { toast(t("content.noUnused")); return; }
    dialog = { type: "cleanup", title: t("content.cleanupAllTitle", { count: orphansFree.length }), orphans: orphansFree };
  }
  async function removeOrphans(orphans: InstalledItem[]) {
    dialog = null;
    try {
      await api.removeContentFiles(instance.id, orphans.map((o) => o.path));
      toast(orphans.length === 1 ? `${movedToTrash()}: ${orphans[0].title}` : `${movedToTrash()}: ${t("content.nLibraries", { count: orphans.length })}`, false, undoRemove(orphans));
    } catch (e) { toast(String(e), true); }
    await loadContent();
  }

  /** Undo for removed tracked items: install the same versions again. */
  function undoRemove(gone: InstalledItem[]) {
    const tracked = gone.filter((i) => i.project_id);
    if (!tracked.length) return undefined;
    const id = instance.id;
    return { label: t("content.undo"), run: async () => {
      try {
        for (const i of tracked) await api.installContent(id, i.source, i.project_id, i.title, i.kind, i.version_id);
        toast(tracked.length === 1 ? t("content.isBack", { title: tracked[0].title }) : t("content.itemsBack", { count: tracked.length }));
      } catch (e) { toast(String(e), true); }
      if (id === instance.id) await loadContent();
    } };
  }

  /** Enable or disable `paths`; disabling offers Undo and cleanup. */
  async function setEnabled(paths: string[], enabled: boolean, what: string) {
    const changed: string[] = [];
    const before = items.filter((i) => paths.includes(i.path));
    // Turning on the pack's copy or the person's own version turns the other off (only one version at a time).
    const bumped = enabled ? before.filter((i) => { const o = partnerOf(i); return !!o && !isDisabled(o.path) && !paths.includes(o.path); }) : [];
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
    if (bumped.length) toast(t("content.pack.otherOff", { title: bumped[0].title }));
    if (!enabled) {
      const id = instance.id;
      toast(t("content.disabledWhat", { what }), false, { label: t("content.undo"), run: async () => {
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
    // Removing the person's own version of a pack file: the pack's copy (disabled) can come back.
    const restore = gone.map((i) => (i.over_pack ? partnerOf(i) : undefined)).find((o) => !!o && inPack(o.path) && isDisabled(o.path));
    let removed = false;
    try {
      if (paths.length === 1) await api.removeContentFile(instance.id, paths[0]);
      else await api.removeContentFiles(instance.id, paths);
      toast(`${movedToTrash()}: ${what}`, false, undoRemove(gone));
      removed = true;
    } catch (e) { toast(String(e), true); }
    clearSelection();
    await loadContent();
    if (removed && restore && items.some((i) => i.path === restore.path)) {
      dialog = { type: "pack-restore", path: restore.path, title: restore.title, version: restore.version_name };
      return;
    }
    await offerCleanup(gone);
  }
  function removePath(path: string, title: string) {
    guard([path], title, "Remove", () => removePaths([path], title));
  }

  // ---------- bulk actions ----------
  let what = $derived(selected.size === 1 ? (selItems[0]?.title ?? shown(selLocal[0]?.name ?? "")) : t("content.nItems", { count: selected.size }));
  const bulkEnable = () => setEnabled([...selected], true, what);
  const bulkDisable = () => { const ps = [...selected]; guard(ps, what, "Disable", () => setEnabled(ps, false, what)); };
  const bulkRemove = () => { const ps = [...selected]; const w = what; guard(ps, w, "Remove", () => removePaths(ps, w)); };
  async function bulkLock(lock: boolean) {
    // The modpack's own files follow the pack: no pin for them.
    for (const i of selItems.filter((i) => i.project_id && i.locked !== lock && !(lock && inPack(i.path)))) {
      try { await api.setContentLocked(instance.id, i.source, i.project_id, lock); i.locked = lock; } catch (e) { toast(String(e), true); break; }
    }
    if (lock) updates = updates.filter((u) => !selItems.some((i) => i.locked && ukey(i) === ukey(u)));
    else if (checked) checkUpdates();
  }
  async function bulkUpdate() {
    const todo = selItems.filter((i) => !i.locked && !inPack(i.path) && updateOf.get(ukey(i)));
    if (!todo.length) { toast(t("content.noUpdatesSelected")); return; }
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
      toast(done.length === 1 ? t("content.updatedOne", { title: done[0].title }) : t("content.updatedMany", { count: done.length }));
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
      if (!r.manual.length) toast(r.updated.length === 0 ? t("content.alreadyUpToDate") : r.updated.length === 1 ? t("content.updatedOne", { title: r.updated[0].title }) : t("content.updatedMany", { count: r.updated.length }));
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
  let updateCount = $derived(updates.length);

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
        toast(r.items.length === 1 ? t("content.recognisedOne", { title: r.items[0].title }) : t("content.recognisedMany", { count: r.items.length }));
        await loadContent();
        if (checked) checkUpdates();
      } else if (force) toast(local.length ? t("content.noneFound") : t("content.nothingToIdentify"));
    } catch (e) { if (force) toast(String(e), true); }
    finally { identifying = false; }
  }

  // ---------- change version ----------
  let versionsFor = $state<InstalledItem | null>(null);
  let versionsHit = $derived<Hit | null>(versionsFor && {
    source: versionsFor.source, id: versionsFor.project_id, slug: versionsFor.project_id, title: versionsFor.title, summary: "", author: "",
    icon: icons[versionsFor.path] ?? null, downloads: 0, url: projectPage(versionsFor.source, versionsFor.project_id), others: [],
  });
  async function switchVersion(i: InstalledItem, f: FileRef) {
    const id = instance.id;
    // Another version of a pack file goes in beside it as the person's own; the pack's is disabled.
    const fromPack = inPack(i.path);
    try {
      const m = await api.installContent(id, f.source, f.project_id, i.title, i.kind, f.version_id);
      addManual(m, i.kind);
      versionsFor = null;
      await loadContent();
      updates = updates.filter((u) => ukey(u) !== ukey(i));
      const now = items.find((x) => x.source === i.source && x.project_id === i.project_id && x.kind === i.kind && !inPack(x.path));
      if (fromPack && !m.length) {
        toast(t("content.pack.switchedOwn", { title: i.title, version: f.version_name }));
      } else if (now && !now.locked) {
        toast(t("content.switchedLock", { title: i.title, version: f.version_name }), false, { label: t("content.lock"), run: () => toggleLock(now) });
      } else toast(t("content.switched", { title: i.title, version: f.version_name }));
    } catch (e) { toast(String(e), true); }
  }
  async function reveal(path: string) {
    try { await revealPath(`${await api.instanceFolder(instance.id)}/${path}`); } catch (e) { toast(String(e), true); }
  }

  // ---------- modpack ----------
  let pack = $state<PackStatus | null>(null);
  let packBusy = $state(false);
  let pickingPackVersion = $state(false);
  const isPack = (src: string | null) => !!src && /^(modrinth|curseforge|custom:[^:]+):[^:]+/.test(src);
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

  $effect(() => { instance.id; updates = []; checked = false; manual = []; icons = {}; dialog = null; pack = null; packInfo = null; packOpen = false; selected = new Set(); });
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

  {#if locked}
    <div class="running"><m3e-icon variant="rounded" name="lock"></m3e-icon>{app.progress[instance.id] ? t("content.lockedStarting") : t("content.lockedRunning")}</div>
  {/if}
  {#if manual.length}
    <div class="manual">
      <m3e-icon variant="rounded" name="info"></m3e-icon>
      <div>
        <strong>{t("content.manualStrong", { count: manual.length })}</strong> {t("content.manualWhy", { count: manual.length })}
        {t("content.manualFolders", { count: manualFolders.length, folders: names(manualFolders) })}
        <div class="links">{#each manual as m}<m3e-button variant="text" size="small" onclick={() => openUrl(m.url)}>{m.name}</m3e-button>{/each}</div>
      </div>
      <m3e-icon-button onclick={() => (manual = [])} aria-label={t("common.dismiss")}><m3e-icon variant="rounded" name="close"></m3e-icon></m3e-icon-button>
    </div>
  {/if}

  {#snippet filterBar()}
    <div class="filters">
      <div class="search">
        <m3e-icon variant="rounded" name="search"></m3e-icon>
        <input placeholder={t("content.filter")} bind:value={query} aria-label={t("content.filter")} />
        {#if query}<button class="clear" onclick={() => (query = "")} aria-label={t("content.clearFilter")}><m3e-icon variant="rounded" name="close"></m3e-icon></button>{/if}
      </div>
      <div class="chips" role="group" aria-label={t("content.type")}>
        <button class="chip" class:on={kindFilter === "all"} onclick={() => (kindFilter = "all")}>{t("content.all")} <span>{items.length + local.length}</span></button>
        {#each KINDS.filter((k) => counts[k.kind]) as k (k.kind)}
          <button class="chip" class:on={kindFilter === k.kind} onclick={() => (kindFilter = kindFilter === k.kind ? "all" : k.kind)}>{t(`kinds.${k.kind}`)} <span>{counts[k.kind]}</span></button>
        {/each}
        <span class="sep"></span>
        <button class="chip" class:on={onlyDisabled} onclick={() => (onlyDisabled = !onlyDisabled)}>{#if onlyDisabled}<m3e-icon variant="rounded" name="check"></m3e-icon>{/if}{t("content.disabledOnly")}</button>
        <button class="chip" class:on={onlyUpdates} onclick={() => (onlyUpdates = !onlyUpdates)}>{#if onlyUpdates}<m3e-icon variant="rounded" name="check"></m3e-icon>{/if}{t("content.hasUpdate")}</button>
        <button class="chip" class:on={onlyLocal} onclick={() => (onlyLocal = !onlyLocal)}>{#if onlyLocal}<m3e-icon variant="rounded" name="check"></m3e-icon>{/if}{t("content.local")}</button>
      </div>
    </div>
  {/snippet}

  {#if selected.size}
    <div class="selbar" role="toolbar" aria-label={t("content.selectedContent")}>
      <m3e-icon-button aria-label={t("content.clearSelection")} title={t("content.clearSelectionEsc")} onclick={clearSelection}><m3e-icon variant="rounded" name="close"></m3e-icon></m3e-icon-button>
      <span class="selcount">{t("content.nSelected", { count: selected.size })}</span>
      <m3e-button variant="text" size="small" disabled={locked} onclick={bulkEnable}><m3e-icon variant="rounded" slot="icon" name="toggle_on"></m3e-icon>{t("common.enable")}</m3e-button>
      <m3e-button variant="text" size="small" disabled={locked} onclick={bulkDisable}><m3e-icon variant="rounded" slot="icon" name="toggle_off"></m3e-icon>{t("common.disable")}</m3e-button>
      <m3e-button variant="text" size="small" disabled={locked || !!updating || !selItems.some((i) => !i.locked && !inPack(i.path) && updateOf.get(ukey(i)))} onclick={bulkUpdate}><m3e-icon variant="rounded" slot="icon" name="upgrade"></m3e-icon>{t("common.update")}</m3e-button>
      <m3e-icon-button aria-label={t("content.moreSelection")} title={t("common.more")}>
        <m3e-menu-trigger for="sel-menu"><m3e-icon variant="rounded" name="more_horiz"></m3e-icon></m3e-menu-trigger>
      </m3e-icon-button>
      <span class="grow"></span>
      <m3e-button variant="tonal" size="small" class="danger-tonal" disabled={locked || packSelected} title={packSelected ? t("content.pack.cantRemoveSome") : undefined} onclick={bulkRemove}><m3e-icon variant="rounded" slot="icon" name="delete"></m3e-icon>{t("common.remove")}</m3e-button>
    </div>
    <m3e-menu id="sel-menu">
      <m3e-menu-item disabled={!selItems.some((i) => i.project_id && !i.locked && !inPack(i.path))} onclick={() => bulkLock(true)}><m3e-icon variant="rounded" slot="icon" name="lock"></m3e-icon>{t("content.lockUpdates")}</m3e-menu-item>
      <m3e-menu-item disabled={!selItems.some((i) => i.locked)} onclick={() => bulkLock(false)}><m3e-icon variant="rounded" slot="icon" name="lock_open"></m3e-icon>{t("content.unlockUpdates")}</m3e-menu-item>
      <m3e-menu-item onclick={selectAllVisible}><m3e-icon variant="rounded" slot="icon" name="select_all"></m3e-icon>{t("content.selectAllShown", { key: modKey })}</m3e-menu-item>
    </m3e-menu>
  {/if}

  <div class="content-list" class:selecting={selected.size > 0}>
    {#if pack}
      <PackHeader {pack} busy={packBusy} {locked} {lockedHint} onversions={() => (pickingPackVersion = true)} onupdate={() => (dialog = { type: "pack-confirm", file: pack!.latest })} />
    {/if}
    {#if items.length || local.length}<div class="sticky">{@render filterBar()}</div>{/if}
    {#each pending as p (p.path)}
      {@const added = !!p.source && packSourceAdded(p.source)}
      <div class="item off pending">
        <span class="cicon sym"><m3e-icon variant="rounded" name="cloud_off"></m3e-icon></span>
        <div class="itext">
          <div>{p.path.split("/").pop()}</div>
          <div class="iver" title={p.error}>{p.source && !added ? t("sources.content.couldNotAddSource") : t("sources.content.couldNotDownload")}{#if p.source}{` · ${p.source.name}`}{/if}</div>
        </div>
        <m3e-button variant="tonal" size="small" disabled={locked || retrying === p.path} onclick={() => retryPending(p)}>{retrying === p.path ? t("common.loading") : t("common.retry")}</m3e-button>
        <m3e-button variant="text" size="small" disabled={retrying === p.path} onclick={() => dropPending(p)}>{t("common.remove")}</m3e-button>
      </div>
    {/each}
    {#if items.length === 0 && local.length === 0 && pending.length === 0}
      <div class="nolog">{#each t(instance.loader.kind === "vanilla" ? "content.emptyVanilla" : "content.empty", { browse: "\u0000" }).split("\u0000") as part, n}{#if n}<button class="inline" onclick={() => browseFor(instance.id, kindFilter === "all" ? null : kindFilter)}>{t("content.browseMods")}</button>{/if}{part}{/each}</div>
    {:else if visiblePack.length + visibleOwn.length === 0 && (items.length || local.length)}
      <div class="nolog">{t("content.noMatch")} <button class="inline" onclick={() => { query = ""; kindFilter = "all"; onlyDisabled = onlyUpdates = onlyLocal = false; }}>{t("content.showEverything")}</button></div>
    {:else}
      {#if packSet.size}
        <div class="packsec" class:open={packShown}>
          <button class="sechead" onclick={() => (packOpen = !packOpen)} aria-expanded={packShown} disabled={filtering}>
            <m3e-icon variant="rounded" name={packShown ? "expand_less" : "expand_more"}></m3e-icon>
            <span class="sectitle">{t("content.pack.section")}</span>
            <span class="seccount">{filtering ? t("content.pack.shownOf", { shown: visiblePack.length, total: packSet.size }) : t("content.pack.count", { count: packSet.size })}</span>
          </button>
          <span class="lockstate" title={t("content.pack.note")}>
            <m3e-icon variant="rounded" name="lock"></m3e-icon>{t("content.pack.updatesLocked")}
          </span>
        </div>
        {#if packShown}
          {#if !filtering}<p class="packnote">{t("content.pack.note")}</p>{/if}
          {#each visiblePack as r (r.path)}{@render row(r)}{/each}
          {#if visiblePack.length === 0}<div class="nolog small">{t("content.noMatch")}</div>{/if}
        {/if}
        <div class="group">{t("content.pack.yourContent")} <span>{t("content.pack.yourContentHint")}</span></div>
        {#if visibleOwn.length === 0}<div class="nolog small">{filtering ? t("content.noMatch") : t("content.pack.noOwn")}</div>{/if}
      {/if}
      {#each visibleOwn as r (r.path)}{@render row(r)}{/each}
    {/if}
  </div>

  {#snippet row(r: Row)}
    {@const off = isDisabled(r.path)}
    {@const packRow = inPack(r.path)}
    <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
    <div class="item" class:off class:sel={selected.has(r.path)} onclick={(e) => rowClick(r.path, e)}>
      <input type="checkbox" class="pick" checked={selected.has(r.path)} aria-label={t("content.selectItem", { name: r.title })} onclick={(e) => { e.stopPropagation(); select(r.path, e); }} />
      {#if icons[r.path]}<img class="cicon" src={icons[r.path]} alt="" loading="lazy" />
      {:else}<span class="cicon sym"><m3e-icon variant="rounded" name={kindIcon(r.kind)}></m3e-icon></span>{/if}
      {#if r.item}
        {@const i = r.item}
        {@const u = packRow ? undefined : updateOf.get(ukey(i))}
        {@const needed = deps.required_by[i.path] ?? []}
        {@const other = partnerOf(i)}
        <div class="itext" title={needed.length ? t("content.requiredBy", { names: names(needed) }) : undefined}>
          <div>{i.title}</div>
          <div class="iver">
            {#if u && !i.locked}{i.version_name} <span class="arrow">→</span> <span class="newver">{u.latest}</span>
            {:else}{i.version_name || shown(i.path.split("/").pop() ?? "")}{/if}
            {#if i.dependency && needed.length}<span class="tag">· {t("content.requiredBy", { names: shortNames(needed) })}</span>
            {:else if i.dependency && orphanPaths.has(i.path)}<span class="tag">· {t("content.orphan")}</span>
            {:else if i.dependency}<span class="tag">· {t("content.dependency")}</span>{/if}
            {#if i.kind === "datapack"}<span class="tag">· {t("kind.datapack")}</span>{/if}
            {#if off}<span class="tag">· {t("content.disabled")}</span>{/if}
            {#if packRow && other && !inPack(other.path)}<span class="tag">· {t("content.pack.replacedBy", { version: other.version_name })}</span>
            {:else if i.over_pack && other && inPack(other.path)}<span class="tag">· {t("content.pack.insteadOf", { version: other.version_name })}</span>{/if}
          </div>
        </div>
        {#if !i.project_id}
          <span class="src pack" title={t("content.packFileHint")}>{t("kind.modpack")}</span>
        {:else}
          <SourceBadges keys={[i.source]} />
        {/if}
        <span class="slot">
          {#if packRow}
            <span class="held-lock" title={t("content.pack.updatesLocked")}><m3e-icon variant="rounded" name="lock"></m3e-icon></span>
          {:else if i.locked}
            <span class="locked" title={t("content.updatesLocked")}><m3e-icon variant="rounded" name="lock" filled></m3e-icon></span>
          {:else if u}
            <m3e-icon-button aria-label={t("content.updateItem", { title: i.title })} title={locked ? lockedHint : t("content.updateTo", { version: u.latest })} disabled={!!updating || locked} onclick={() => update(i)}>
              <m3e-icon variant="rounded" name={updating === ukey(i) ? "progress_activity" : "upgrade"} class:spin={updating === ukey(i)}></m3e-icon>
            </m3e-icon-button>
          {/if}
        </span>
        <m3e-icon-button aria-label={t("content.moreFor", { name: i.title })} onclick={() => (menuFor = { item: i })}>
          <m3e-menu-trigger for="content-menu"><m3e-icon variant="rounded" name="more_horiz"></m3e-icon></m3e-menu-trigger>
        </m3e-icon-button>
      {:else if r.file}
        {@const f = r.file}
        <div class="itext"><div>{r.title}</div><div class="iver">{f.path}{#if off}<span class="tag"> · {t("content.disabled")}</span>{/if}</div></div>
        {#if packRow}
          <span class="src pack" title={t("content.packFileHint")}>{t("kind.modpack")}</span>
        {:else}
          <span class="src local" title={t("content.localFilesHint")}>{t("content.local")}</span>
        {/if}
        <span class="slot"></span>
        <m3e-icon-button aria-label={t("content.moreFor", { name: f.name })} onclick={() => (menuFor = { local: f })}>
          <m3e-menu-trigger for="content-menu"><m3e-icon variant="rounded" name="more_horiz"></m3e-icon></m3e-menu-trigger>
        </m3e-icon-button>
      {/if}
    </div>
  {/snippet}

  <m3e-menu id="content-menu">
    {#if menuFor?.item?.project_id}
      {@const it = menuFor.item}
      <m3e-menu-item disabled={locked} title={menuInPack ? t("content.pack.changeVersionHint") : undefined} onclick={() => (versionsFor = it)}>
        <m3e-icon variant="rounded" slot="icon" name="history"></m3e-icon>{t("content.changeVersion")}
      </m3e-menu-item>
      <!-- The modpack's own files follow the pack: no pin (one set before stays releasable). -->
      {#if !menuInPack || it.locked}
        <m3e-menu-item onclick={() => toggleLock(it)}>
          <m3e-icon variant="rounded" slot="icon" name={it.locked ? "lock_open" : "lock"}></m3e-icon>{it.locked ? t("content.unlockUpdates") : t("content.lockUpdates")}
        </m3e-menu-item>
      {/if}
      <m3e-menu-item onclick={() => openUrl(projectPage(it.source, it.project_id))}>
        <m3e-icon variant="rounded" slot="icon" name="open_in_new"></m3e-icon>{t("content.openOn", { site: sourceName(it.source) })}
      </m3e-menu-item>
    {/if}
    {#if menuFor}
      {@const title = menuFor.item?.title ?? shown(menuFor.local?.name ?? "")}
      <m3e-menu-item onclick={() => reveal(menuPath)}>
        <m3e-icon variant="rounded" slot="icon" name="folder_open"></m3e-icon>{showInFiles()}
      </m3e-menu-item>
      <m3e-menu-item disabled={locked} onclick={() => toggle(menuPath, title)}>
        <m3e-icon variant="rounded" slot="icon" name={isDisabled(menuPath) ? "toggle_on" : "toggle_off"}></m3e-icon>{isDisabled(menuPath) ? t("common.enable") : t("common.disable")}
      </m3e-menu-item>
      <m3e-menu-item disabled={locked || menuInPack} title={menuInPack ? t("content.pack.cantRemove") : undefined} onclick={() => removePath(menuPath, title)}>
        <m3e-icon variant="rounded" slot="icon" name="delete"></m3e-icon>{t("common.remove")}
      </m3e-menu-item>
    {/if}
  </m3e-menu>
  <div class="logbar">
    {#if checking}
      <span class="status">{t("content.checkingUpdates")}</span>
    {:else if identifying}
      <span class="status">{t("content.lookingUp")}</span>
    {:else if checked && updateCount === 0 && items.some((i) => i.project_id)}
      <span class="status">{t("content.allUpToDate")}</span>
    {:else}
      <span class="status hint" title={t("content.selectHint", { key: modKey })}>{t("content.selectHint", { key: modKey })}</span>
    {/if}
    {#if updateCount > 0}
      <m3e-button variant="filled" size="small" disabled={!!updating || locked} title={locked ? lockedHint : undefined} onclick={() => update()}>
        <m3e-icon variant="rounded" slot="icon" name={updating === "all" ? "progress_activity" : "upgrade"} class:spin={updating === "all"}></m3e-icon>
        {updating === "all" ? t("content.updating") : t("content.updateAll", { n: updateCount })}
      </m3e-button>
    {:else if items.some((i) => i.project_id)}
      <m3e-button variant="text" size="small" disabled={checking} onclick={checkUpdates}><m3e-icon variant="rounded" slot="icon" name="refresh"></m3e-icon>{t("content.checkForUpdates")}</m3e-button>
    {/if}
    <m3e-button variant="tonal" size="small" onclick={() => browseFor(instance.id, kindFilter === "all" ? null : kindFilter)}><m3e-icon variant="rounded" slot="icon" name="add"></m3e-icon>{t("content.addContent")}</m3e-button>
    <m3e-icon-button aria-label={t("content.moreActions")}>
      <m3e-menu-trigger for="content-more-menu"><m3e-icon variant="rounded" name="more_vert"></m3e-icon></m3e-menu-trigger>
    </m3e-icon-button>
  </div>
  <m3e-menu id="content-more-menu">
    <m3e-menu-item disabled={identifying} onclick={() => identify(true)}>
      <m3e-icon variant="rounded" slot="icon" name="manage_search"></m3e-icon>{t("content.identifyLocal")}
    </m3e-menu-item>
    <m3e-menu-item disabled={locked} onclick={cleanupAll}>
      <m3e-icon variant="rounded" slot="icon" name="cleaning_services"></m3e-icon>{orphansFree.length ? t("content.removeUnusedN", { n: orphansFree.length }) : t("content.removeUnused")}
    </m3e-menu-item>
    {#if pack}
      <m3e-menu-item onclick={() => (pickingPackVersion = true)}>
        <m3e-icon variant="rounded" slot="icon" name="history"></m3e-icon>{t("content.packVersions")}
      </m3e-menu-item>
      <m3e-menu-item onclick={loadPack}>
        <m3e-icon variant="rounded" slot="icon" name="refresh"></m3e-icon>{t("content.checkPackUpdate")}
      </m3e-menu-item>
    {/if}
  </m3e-menu>

{#if versionsFor && versionsHit}
  {@const it = versionsFor}
  <VersionsDialog hit={versionsHit} kind={it.kind} inst={instance} installed={new Set([it, partnerOf(it)].filter((x) => !!x).map((x) => `${x!.source}:${x!.version_id}`))}
    action={t("content.switch")} busyText={t("content.switching")} installedText={t("common.installed")}
    scope={t("content.scopeItem")}
    oninstall={(f) => switchVersion(it, f)} onclose={() => (versionsFor = null)} />
{/if}

{#if pickingPackVersion && pack && packHit}
  <VersionsDialog hit={packHit} kind="modpack" inst={instance} installed={new Set(pack.current_id ? [`${pack.source}:${pack.current_id}`] : [])}
    action={t("content.switch")} busyText={t("content.switching")} installedText={t("content.current")}
    scope={t("content.scopePack")}
    oninstall={async (f) => { pickingPackVersion = false; dialog = { type: "pack-confirm", file: f }; }}
    onclose={() => (pickingPackVersion = false)} />
{/if}

{#if dialog?.type === "confirm"}
  {@const d = dialog}
  <Prompt icon="link_off" title={d.title} onclose={() => (dialog = null)} onsubmit={() => { const run = d.run; dialog = null; run(); }}>
    <p>{d.text}</p>
    {#snippet actions()}
      <m3e-button variant="text" onclick={() => (dialog = null)}>{t("common.cancel")}</m3e-button>
      <m3e-button variant="filled" onclick={() => { const run = d.run; dialog = null; run(); }}>{d.action}</m3e-button>
    {/snippet}
  </Prompt>
{:else if dialog?.type === "cleanup"}
  {@const d = dialog}
  <Prompt icon="cleaning_services" title={d.title} onclose={() => (dialog = null)} onsubmit={() => removeOrphans(d.orphans)}>
    <p>{t("content.cleanupText", { count: d.orphans.length, names: names(d.orphans.map((o) => o.title)) })}</p>
    {#snippet actions()}
      <m3e-button variant="text" onclick={() => (dialog = null)}>{t("content.keep")}</m3e-button>
      <m3e-button variant="filled" onclick={() => removeOrphans(d.orphans)}>{t("common.remove")}</m3e-button>
    {/snippet}
  </Prompt>
{:else if dialog?.type === "pack-confirm" && pack}
  {@const d = dialog}
  {@const mc = packMinecraft(d.file)}
  {@const target = d.file?.version_name ?? t("content.newestVersion")}
  <Prompt icon="deployed_code_update" title={t("content.switchPackQ", { pack: pack.title, version: target })} onclose={() => (dialog = null)} onsubmit={() => updatePack(d.file)}>
    <p>{t("content.switchPackText", { version: target })}</p>
    {#if !pack.recorded}<p>{t("content.bestEffort")}</p>{/if}
    {#if mc && mc !== instance.minecraft}<p><strong>{t("content.mcChange", { from: instance.minecraft, to: mc })}</strong> {t("content.mcChangeWarn")}</p>{/if}
    {#snippet actions()}
      <m3e-button variant="text" onclick={() => (dialog = null)}>{t("common.cancel")}</m3e-button>
      <m3e-button variant="filled" onclick={() => updatePack(d.file)}>{t("content.switchTo", { version: target })}</m3e-button>
    {/snippet}
  </Prompt>
{:else if dialog?.type === "pack-result"}
  {@const r = dialog.result}
  <Prompt icon="task_alt" title={t("content.packNow", { name: pack?.title ?? instance.name, version: r.to })} onclose={() => (dialog = null)} onsubmit={() => (dialog = null)}>
    <p>{r.removed.length
      ? t("content.packUpdatedRemoved", { from: r.from, to: r.to, downloaded: t("content.filesDownloaded", { count: r.changed }), removed: t("content.filesRemoved", { count: r.removed.length }) })
      : t("content.packUpdated", { from: r.from, to: r.to, downloaded: t("content.filesDownloaded", { count: r.changed }) })}</p>
    {#each r.notes as n}<p>{n}</p>{/each}
    {#if r.kept_changes.length}
      <p>{t("content.keptChanges", { count: r.kept_changes.length })}</p>
      <ul>{#each r.kept_changes as f}<li>{f}</li>{/each}</ul>
    {/if}
    {#if r.locked.length}<p>{t("content.lockedLeft", { names: names(r.locked) })}</p>{/if}
    {#if r.manual.length}<p>{t("content.manualPack", { count: r.manual.length })}</p>{/if}
    {#snippet actions()}
      <m3e-button variant="filled" onclick={() => (dialog = null)}>{t("common.done")}</m3e-button>
    {/snippet}
  </Prompt>
{:else if dialog?.type === "pack-restore"}
  {@const d = dialog}
  {@const turnOn = () => { dialog = null; setEnabled([d.path], true, d.title); }}
  <Prompt icon="restore" title={t("content.pack.restoreQ", { title: d.title })} onclose={() => (dialog = null)} onsubmit={turnOn}>
    <p>{t("content.pack.restoreText", { version: d.version })}</p>
    {#snippet actions()}
      <m3e-button variant="text" onclick={() => (dialog = null)}>{t("content.keep")}</m3e-button>
      <m3e-button variant="filled" onclick={turnOn}>{t("content.pack.restore")}</m3e-button>
    {/snippet}
  </Prompt>
{/if}

<style>
  .status { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-size: 13px; color: var(--md-sys-color-on-surface-variant); }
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
  /* The filters stay at the top of the list as it scrolls (the pack card scrolls away). */
  .sticky { position: sticky; top: 0; z-index: 1; padding: 0 0 8px; background: var(--md-sys-color-surface-container-low); }
  .content-list > :global(.packcard) { margin-bottom: 12px; flex: none; }
  .packsec {
    display: flex; align-items: center; gap: 8px; flex-wrap: wrap; margin: 6px 0 2px; padding: 6px 8px 6px 4px; border-radius: 20px;
    background: var(--md-sys-color-surface-container); transition: border-radius 300ms cubic-bezier(.2, 1.4, .4, 1);
  }
  .packsec.open { border-radius: 20px 20px 12px 12px; }
  .sechead {
    flex: 1; min-width: 0; display: flex; align-items: center; gap: 8px; font: inherit; color: inherit; text-align: left;
    background: none; border: 0; padding: 6px 8px; border-radius: 16px; cursor: pointer; --m3e-icon-size: 22px;
  }
  .sechead:hover:not(:disabled) { background: var(--md-sys-color-surface-container-high); }
  .sechead:disabled { cursor: default; }
  .sectitle { font-size: 15px; font-weight: 600; }
  .seccount { font-size: 13px; color: var(--md-sys-color-on-surface-variant); }
  .lockstate {
    display: inline-flex; align-items: center; gap: 4px; height: 28px; padding: 0 10px 0 8px; border-radius: 14px; font-size: 12px; font-weight: 600; --m3e-icon-size: 16px;
    background: var(--md-sys-color-secondary-container); color: var(--md-sys-color-on-secondary-container);
  }
  .packnote { margin: 4px 12px 6px; font-size: 13px; color: var(--md-sys-color-on-surface-variant); }
  .nolog.small { padding: 8px 14px; font-size: 13px; }
  .held-lock { color: var(--md-sys-color-secondary); display: grid; place-items: center; cursor: default; --m3e-icon-size: 20px; }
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
  .inline { font: inherit; background: none; border: 0; padding: 0; color: var(--md-sys-color-primary); cursor: pointer; text-decoration: underline; }
</style>
