<script lang="ts">
  // A project's page inside Browse (loaded on demand): header, description, gallery, versions and the
  // instances that have it. Description, gallery and links come from Modrinth when the project is there,
  // else CurseForge, else a custom source; versions are merged from every source.
  import { api, kindIcon, openUrl, type FileRef, type Hit, type Instance, type InstanceFit, type Kind, type LoaderKind, type ProjectPage, type Source } from "../../lib/api";
  import { app } from "../../lib/state.svelte";
  import { browseUi, refsOf } from "../../lib/browseActions.svelte";
  import { renderRich, linkClicks } from "../../lib/richText";
  import { formatCompact, formatDate, t } from "../../lib/i18n/index.svelte";
  import { byPriority, sourceName } from "../../lib/sources.svelte";
  import Choice from "../../components/Choice.svelte";
  import InstanceIcon from "../../components/InstanceIcon.svelte";
  import SourceBadges from "../../components/SourceBadges.svelte";
  import VersionsList from "../../components/VersionsList.svelte";

  let { hit, kind, inst, installed, installedHere, busy, minecraft, loader, sources = null, oninstall, onback }: {
    hit: Hit; kind: Kind;
    /** Instance mode: installs go here. */
    inst: Instance | undefined;
    /** "source:version_id" installed in `inst`. */
    installed: Set<string>;
    installedHere: boolean; busy: boolean;
    /** Browse's filters, the Versions tab's starting filters. */
    minecraft: string | null; loader: LoaderKind | null;
    /** Browse's source filter (empty or null: every source). */
    sources?: Source[] | null;
    /** Install (null: the newest fitting version); Browse decides where. */
    oninstall: (f: FileRef | null) => Promise<unknown>;
    onback: () => void;
  } = $props();

  type Tab = "description" | "gallery" | "versions" | "instances";
  let tab = $state<Tab>("description");
  let page = $state<ProjectPage | null>(null);
  let error = $state("");
  let fits = $state<InstanceFit[] | null>(null);
  let viewing = $state<number | null>(null);

  $effect(() => {
    const refs = refsOf(hit);
    page = null; error = ""; tab = "description";
    api.projectDetails(kind, refs).then((p) => (page = p)).catch((e) => (error = String(e)));
  });
  $effect(() => {
    browseUi.installs;
    if (kind === "modpack") { fits = []; return; }
    api.compatibleInstances(kind, refsOf(hit)).then((c) => (fits = c.instances)).catch(() => (fits = []));
  });

  const body = $derived(page ? renderRich(page.body, page.body_format, page.source === "curseforge" ? "https://www.curseforge.com" : page.source === "modrinth" ? "https://modrinth.com" : null) : "");
  const sites = $derived(byPriority([hit.source, ...hit.others.map((o) => o.source)]).map((s) => [hit, ...hit.others].find((r) => r.source === s)!));
  const haveIt = $derived((fits ?? []).filter((f) => f.installed).map((f) => ({ fit: f, inst: app.instances.find((i) => i.id === f.instance) })).filter((x) => x.inst));
  const tabs = $derived([
    { value: "description" as Tab, label: t("project.description") },
    ...(page?.gallery.length ? [{ value: "gallery" as Tab, label: t("project.gallery") }] : []),
    { value: "versions" as Tab, label: t("browse.versions") },
    ...(kind !== "modpack" ? [{ value: "instances" as Tab, label: haveIt.length ? t("project.yourInstancesCount", { count: haveIt.length }) : t("project.yourInstances") }] : []),
  ]);
  const vStartMc = $derived(inst && kind !== "modpack" ? inst.minecraft : minecraft);
  const vStartLoader = $derived(inst && kind !== "modpack" ? (kind === "mod" && inst.loader.kind !== "vanilla" ? inst.loader.kind : null) : loader);

  function date(s: string) {
    const d = new Date(s);
    return isNaN(+d) ? "" : formatDate(d, { year: "numeric", month: "short", day: "numeric" });
  }
  const linkLabel = (k: string) => (k === "source" ? t("project.links.source") : k === "issues" ? t("project.links.issues") : k === "wiki" ? t("project.links.wiki")
    : k === "discord" ? t("project.links.discord") : k === "donation" ? t("project.links.donation") : t("project.links.website"));
  const linkIcon = (k: string) => (k === "source" ? "code" : k === "issues" ? "bug_report" : k === "wiki" ? "menu_book" : k === "discord" ? "forum" : k === "donation" ? "volunteer_activism" : "language");
  function env(p: ProjectPage): string | null {
    const c = p.client_side, s = p.server_side;
    if (!c || !s) return null;
    if (c !== "unsupported" && s === "unsupported") return t("project.env.client");
    if (c === "unsupported" && s !== "unsupported") return t("project.env.server");
    return t("project.env.both");
  }
  const onLinks = linkClicks(openUrl);
  const installLabel = $derived(kind === "modpack" ? t("browse.installPack") : inst ? t("project.installIn", { name: inst.name }) : t("common.install"));
</script>

<svelte:window onkeydown={(e) => { if (e.key === "Escape") { if (viewing !== null) viewing = null; } }} />
<div class="project">
  <div class="top" data-tauri-drag-region>
    <m3e-icon-button onclick={onback} aria-label={t("project.back")}><m3e-icon variant="rounded" name="arrow_back"></m3e-icon></m3e-icon-button>
    <span class="crumb">{t("project.back")}</span>
  </div>

  <div class="scroll">
    <header>
      {#if page?.icon ?? hit.icon}<img class="icon" src={page?.icon ?? hit.icon} alt="" />{:else}<span class="icon ph"><m3e-icon variant="rounded" name={kindIcon(kind)}></m3e-icon></span>{/if}
      <div class="titles">
        <h1>{page?.title ?? hit.title}</h1>
        <div class="summary">{page?.summary || hit.summary}</div>
        <div class="meta">
          {#if page?.author || hit.author}<span>{t("browse.byAuthor", { author: page?.author || hit.author })}</span>{/if}
          <span class="stat"><m3e-icon variant="rounded" name="download"></m3e-icon>{formatCompact(hit.downloads)}</span>
          {#if page?.followers}<span class="stat"><m3e-icon variant="rounded" name="favorite"></m3e-icon>{formatCompact(page.followers)}</span>{/if}
          {#if page?.updated}<span>{t("project.updated", { date: date(page.updated) })}</span>{/if}
          <SourceBadges keys={[hit.source, ...hit.others.map((o) => o.source)]} />
        </div>
      </div>
      <div class="cta">
        {#if installedHere}
          <m3e-button variant="tonal" disabled><m3e-icon variant="rounded" slot="icon" name="check"></m3e-icon>{t("common.installed")}</m3e-button>
        {:else}
          <m3e-button variant="filled" disabled={busy} onclick={() => oninstall(null)}>
            {#if busy}{t("common.installing")}{:else}<m3e-icon variant="rounded" slot="icon" name="download"></m3e-icon>{installLabel}{/if}
          </m3e-button>
        {/if}
      </div>
    </header>

    <div class="links">
      {#each sites as r (r.source)}
        {#if r.url && r.url !== "#"}
          <button class="linkchip" onclick={() => openUrl(r.url)}><m3e-icon variant="rounded" name="open_in_new"></m3e-icon>{sourceName(r.source)}</button>
        {/if}
      {/each}
      {#each page?.links ?? [] as l (l.url)}
        <button class="linkchip" onclick={() => openUrl(l.url)} title={l.url}><m3e-icon variant="rounded" name={linkIcon(l.kind)}></m3e-icon>{linkLabel(l.kind)}</button>
      {/each}
    </div>

    <div class="tabs"><Choice bind:value={tab} label={t("project.sections")} options={tabs} /></div>

    {#if error && !page}
      <div class="empty">{error}</div>
    {:else if tab === "description"}
      {#if !page}
        <div class="empty"><m3e-loading-indicator></m3e-loading-indicator></div>
      {:else}
        <div class="columns">
          <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
          <article class="rich" onclick={onLinks}>
            {#if body.trim()}{@html body}{:else}<p class="muted">{page.summary || t("project.noDescription")}</p>{/if}
          </article>
          <aside>
            {#if page.notices.length}<div class="notices">{#each page.notices as n}<div>{n}</div>{/each}</div>{/if}
            {#if page.source !== hit.source || hit.others.length}<div class="fact"><h4>{t("project.from")}</h4><SourceBadges keys={[page.source]} /></div>{/if}
            {#if page.categories.length}
              <div class="fact"><h4>{t("browse.tags")}</h4><div class="cats">{#each page.categories as c}<span class="cat">{c}</span>{/each}</div></div>
            {/if}
            {#if env(page)}<div class="fact"><h4>{t("project.environment")}</h4><span>{env(page)}</span></div>{/if}
            {#if page.license}
              <div class="fact"><h4>{t("project.license")}</h4>
                {#if page.license.url}<button class="inline" onclick={() => openUrl(page!.license!.url!)}>{page.license.name || page.license.id}</button>{:else}<span>{page.license.name || page.license.id}</span>{/if}
              </div>
            {/if}
            {#if page.published}<div class="fact"><h4>{t("project.published")}</h4><span>{date(page.published)}</span></div>{/if}
          </aside>
        </div>
      {/if}
    {:else if tab === "gallery" && page}
      <div class="gallery">
        {#each page.gallery as g, n (g.url)}
          <button class="shot" onclick={() => (viewing = n)}>
            <img src={g.thumbnail} alt={g.title} loading="lazy" referrerpolicy="no-referrer" />
            {#if g.title || g.description}<span class="cap"><strong>{g.title}</strong>{#if g.description}<span>{g.description}</span>{/if}</span>{/if}
          </button>
        {/each}
      </div>
    {:else if tab === "versions"}
      <div class="vers">
        <VersionsList {hit} {kind} {installed} oninstall={(f) => oninstall(f)} minecraft={vStartMc} loader={vStartLoader} {sources}
          action={kind === "modpack" ? t("browse.installPack") : undefined} />
      </div>
    {:else if tab === "instances"}
      <div class="mine">
        {#if fits === null}
          <div class="empty"><m3e-loading-indicator></m3e-loading-indicator></div>
        {:else if haveIt.length === 0}
          <div class="empty">{t("project.notInstalled")}</div>
        {:else}
          {#each haveIt as { fit, inst: i } (fit.instance)}
            <div class="irow">
              <InstanceIcon instance={i!} size={44} />
              <div class="itext">
                <div class="iname">{i!.name}</div>
                <div class="imeta"><SourceBadges keys={[fit.installed!.source]} small />{fit.installed!.version_name}
                  {#if fit.file && (fit.file.source !== fit.installed!.source || fit.file.version_id !== fit.installed!.version_id)} · {t("project.newer", { version: fit.file.version_name })}{/if}
                </div>
              </div>
              <m3e-button variant="text" size="small" onclick={() => { app.view = "library"; app.selected = i!.id; }}>{t("common.open")}</m3e-button>
            </div>
          {/each}
        {/if}
      </div>
    {/if}
  </div>
</div>

{#if viewing !== null && page?.gallery[viewing]}
  {@const g = page.gallery[viewing]}
  <div class="viewer" role="dialog" aria-modal="true" aria-label={g.title || t("project.gallery")}>
    <button class="vclose" onclick={() => (viewing = null)} aria-label={t("common.close")}></button>
    <img src={g.url} alt={g.title} referrerpolicy="no-referrer" />
    {#if g.title || g.description}<div class="vcap"><strong>{g.title}</strong> {g.description}</div>{/if}
    <div class="vnav">
      <m3e-icon-button disabled={viewing === 0} onclick={() => (viewing = viewing! - 1)} aria-label={t("browse.previous")}><m3e-icon variant="rounded" name="chevron_left"></m3e-icon></m3e-icon-button>
      <span>{viewing + 1} / {page.gallery.length}</span>
      <m3e-icon-button disabled={viewing === page.gallery.length - 1} onclick={() => (viewing = viewing! + 1)} aria-label={t("common.next")}><m3e-icon variant="rounded" name="chevron_right"></m3e-icon></m3e-icon-button>
      <m3e-icon-button onclick={() => (viewing = null)} aria-label={t("common.close")}><m3e-icon variant="rounded" name="close"></m3e-icon></m3e-icon-button>
    </div>
  </div>
{/if}

<style>
  .project { height: 100%; display: flex; flex-direction: column; overflow: hidden; }
  .top { display: flex; align-items: center; gap: 4px; padding: 20px 20px 4px; }
  .crumb { font-size: 14px; color: var(--md-sys-color-on-surface-variant); }
  .scroll { flex: 1; overflow: auto; padding: 8px 28px 32px; display: flex; flex-direction: column; gap: 16px; }
  header { display: flex; gap: 20px; align-items: flex-start; }
  .icon { width: 96px; height: 96px; border-radius: 24px; flex: none; object-fit: cover; background: var(--md-sys-color-surface-container-high); }
  .ph { display: grid; place-items: center; color: var(--md-sys-color-on-surface-variant); --m3e-icon-size: 40px; }
  .titles { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 6px; }
  h1 { margin: 0; font-size: 32px; font-weight: 500; line-height: 1.15; overflow-wrap: anywhere; }
  .summary { font-size: 15px; color: var(--md-sys-color-on-surface-variant); }
  .meta { display: flex; flex-wrap: wrap; align-items: center; gap: 6px 14px; font-size: 13px; color: var(--md-sys-color-on-surface-variant); }
  .stat { display: inline-flex; align-items: center; gap: 4px; --m3e-icon-size: 16px; }
  .cta { flex: none; padding-top: 4px; }
  .links { display: flex; flex-wrap: wrap; gap: 8px; }
  .linkchip {
    font: inherit; font-size: 13px; font-weight: 500; height: 34px; padding: 0 14px 0 10px; border-radius: 17px; cursor: pointer;
    display: inline-flex; align-items: center; gap: 6px; --m3e-icon-size: 18px;
    border: 0; background: var(--md-sys-color-surface-container-high); color: var(--md-sys-color-on-surface);
    transition: background 150ms;
  }
  .linkchip:hover { background: var(--md-sys-color-surface-container-highest); }
  .tabs { padding: 4px 0; }
  .empty { display: grid; place-items: center; padding: 48px; color: var(--md-sys-color-on-surface-variant); text-align: center; }
  .columns { display: grid; grid-template-columns: minmax(0, 1fr) 240px; gap: 32px; align-items: start; }
  @container (max-width: 760px) { .columns { grid-template-columns: minmax(0, 1fr); } }
  .scroll { container-type: inline-size; }
  article { font-size: 15px; max-width: 860px; }
  aside { display: flex; flex-direction: column; gap: 16px; font-size: 14px; padding: 16px; border-radius: 24px; background: var(--md-sys-color-surface-container-low); }
  .fact { display: flex; flex-direction: column; gap: 6px; }
  .fact h4 { margin: 0; font-size: 12px; font-weight: 600; color: var(--md-sys-color-on-surface-variant); }
  .cats { display: flex; flex-wrap: wrap; gap: 6px; }
  .cat { font-size: 12px; padding: 3px 10px; border-radius: 10px; background: var(--md-sys-color-secondary-container); color: var(--md-sys-color-on-secondary-container); }
  .notices { padding: 8px 12px; border-radius: 12px; font-size: 12px; background: var(--md-sys-color-surface-container-high); color: var(--md-sys-color-on-surface-variant); }
  .muted { color: var(--md-sys-color-on-surface-variant); }
  .inline { font: inherit; background: none; border: 0; padding: 0; color: var(--md-sys-color-primary); cursor: pointer; text-decoration: underline; text-align: left; }
  .gallery { display: grid; grid-template-columns: repeat(auto-fill, minmax(260px, 1fr)); gap: 12px; }
  .shot { position: relative; border: 0; padding: 0; border-radius: 20px; overflow: hidden; cursor: zoom-in; background: var(--md-sys-color-surface-container-high); aspect-ratio: 16 / 9; }
  .shot img { width: 100%; height: 100%; object-fit: cover; display: block; transition: transform 300ms; }
  .shot:hover img { transform: scale(1.03); }
  .cap {
    position: absolute; left: 0; right: 0; bottom: 0; padding: 18px 14px 10px; text-align: left; font: inherit; font-size: 13px;
    display: flex; flex-direction: column; gap: 2px; color: white; background: linear-gradient(transparent, rgb(0 0 0 / .7));
  }
  .cap span { opacity: .85; font-size: 12px; }
  .vers { display: flex; flex-direction: column; gap: 12px; min-height: 360px; }
  .mine { display: flex; flex-direction: column; gap: 2px; }
  .irow { display: flex; align-items: center; gap: 14px; padding: 10px 12px; border-radius: 18px; }
  .irow:hover { background: var(--md-sys-color-surface-container-low); }
  .itext { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 2px; }
  .iname { font-weight: 600; }
  .imeta { font-size: 12px; color: var(--md-sys-color-on-surface-variant); display: flex; align-items: center; gap: 6px; flex-wrap: wrap; }
  .viewer { position: fixed; inset: 0; z-index: 30; display: grid; place-items: center; grid-template-rows: 1fr auto auto; padding: 32px; gap: 12px; background: rgb(0 0 0 / .86); animation: fade 200ms; }
  .vclose { position: absolute; inset: 0; border: 0; background: none; cursor: zoom-out; }
  .viewer img { position: relative; max-width: 100%; max-height: 100%; min-height: 0; border-radius: 12px; object-fit: contain; pointer-events: none; }
  .vcap { position: relative; color: white; font-size: 14px; text-align: center; max-width: 720px; }
  .vnav { position: relative; display: flex; align-items: center; gap: 8px; color: white; --m3e-icon-button-icon-color: white; }
  @keyframes fade { from { opacity: 0; } }
</style>
