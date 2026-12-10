<script lang="ts">
  import { api, openUrl, type Instance, type InstalledItem, type LocalFile, type ManualDownload, type Update } from "../../lib/api";
  import { app, toast } from "../../lib/state.svelte";

  let { instance }: { instance: Instance } = $props();
  let items = $state<InstalledItem[]>([]);
  let local = $state<LocalFile[]>([]);
  let icons = $state<Record<string, string>>({});
  async function loadContent() {
    const id = instance.id;
    try { const c = await api.listContent(id); items = c.items; local = c.local; } catch { items = []; local = []; }
    api.contentIcons(id).then((m) => { if (id === instance.id) icons = m; }).catch(() => {});
  }
  const byName = (a: string, b: string) => a.localeCompare(b, undefined, { sensitivity: "base", numeric: true });
  const shown = (name: string) => name.replace(/\.disabled$/, "");
  const isDisabled = (path: string) => path.endsWith(".disabled");
  let sortedItems = $derived([...items].sort((a, b) => byName(a.title, b.title)));
  let sortedLocal = $derived([...local].sort((a, b) => byName(shown(a.name), shown(b.name))));
  const kindIcon = (k: string) => (k === "mod" ? "extension" : k === "shader" ? "wb_sunny" : "palette");

  // One shared "…" menu; the row that opened it is remembered here.
  let menuFor = $state<{ item?: InstalledItem; local?: LocalFile } | null>(null);
  let menuPath = $derived(menuFor?.item?.path ?? menuFor?.local?.path ?? "");
  async function setEnabled(path: string, enabled: boolean) {
    try {
      const np = await api.setContentEnabled(instance.id, path, enabled);
      if (icons[path]) { icons[np] = icons[path]; delete icons[path]; }
      await loadContent();
    } catch (e) { toast(String(e), true); }
  }
  async function removePath(path: string, title: string) {
    try { await api.removeContentFile(instance.id, path); toast(`Removed ${title}`); await loadContent(); } catch (e) { toast(String(e), true); }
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
      await loadContent(); // the check can identify modpack files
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

  $effect(() => { instance.id; updates = []; checked = false; manual = []; icons = {}; });
  $effect(() => { instance.id; loadContent().then(() => { if (!checked && !checking && items.some((i) => i.project_id || i.source === "modrinth")) checkUpdates(); }); });
</script>

  {#if manual.length}
    <div class="manual">
      <m3e-icon variant="rounded" name="info"></m3e-icon>
      <div>
        <strong>{manual.length === 1 ? "One update" : `${manual.length} updates`} can only be downloaded from CurseForge's website</strong> because the author doesn't allow other apps to fetch them.
        Download {manual.length === 1 ? "it" : "them"} and drop {manual.length === 1 ? "it" : "them"} into the instance's mods folder:
        <div class="links">{#each manual as m}<m3e-button variant="text" size="small" onclick={() => openUrl(m.url)}>{m.name}</m3e-button>{/each}</div>
      </div>
      <m3e-icon-button onclick={() => (manual = [])} aria-label="Dismiss"><m3e-icon variant="rounded" name="close"></m3e-icon></m3e-icon-button>
    </div>
  {/if}
  <div class="content-list">
    {#if items.length === 0 && local.length === 0}
      <div class="nolog">No mods yet. <button class="inline" onclick={() => { app.selected = instance.id; app.view = "browse"; }}>Browse mods</button> to add some{instance.loader.kind === "vanilla" ? " (resource packs and shaders work on vanilla too)" : ""}.</div>
    {:else}
      {#each sortedItems as i (key(i) + i.path)}
        {@const u = updateOf.get(key(i))}
        {@const off = isDisabled(i.path)}
        <div class="item" class:off>
          {#if icons[i.path]}<img class="cicon" src={icons[i.path]} alt="" loading="lazy" />
          {:else}<span class="cicon sym"><m3e-icon variant="rounded" name={kindIcon(i.kind)}></m3e-icon></span>{/if}
          <div class="itext">
            <div>{i.title}</div>
            <div class="iver">
              {#if u && !i.locked}{i.version_name} <span class="arrow">→</span> <span class="newver">{u.latest}</span>
              {:else}{i.version_name || shown(i.path.split("/").pop() ?? "")}{/if}
              {#if i.dependency}<span class="tag">· Dependency</span>{/if}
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
      <m3e-menu-item onclick={() => setEnabled(menuPath, isDisabled(menuPath))}>
        <m3e-icon variant="rounded" slot="icon" name={isDisabled(menuPath) ? "toggle_on" : "toggle_off"}></m3e-icon>{isDisabled(menuPath) ? "Enable" : "Disable"}
      </m3e-menu-item>
      <m3e-menu-item onclick={() => removePath(menuPath, menuFor?.item?.title ?? shown(menuFor?.local?.name ?? ""))}>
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
  </div>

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
  .links { display: flex; flex-wrap: wrap; gap: 4px; margin-top: 6px; }
  .content-list { flex: 1; overflow: auto; display: flex; flex-direction: column; gap: 2px; }
  .item { display: flex; align-items: center; gap: 12px; padding: 8px 8px 8px 14px; border-radius: 16px; }
  .item:hover { background: var(--md-sys-color-surface-container); }
  .itext { flex: 1; min-width: 0; font-size: 15px; }
  .iver { font-size: 12px; color: var(--md-sys-color-on-surface-variant); }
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
