<script lang="ts">
  // The modpack a modpack instance came from, at the top of its Content tab: icon, title, author, summary,
  // the description (from the project page, rendered by the lazy-loaded richText, a few lines until "More"),
  // links, the installed version and the pack's update action.
  import { api, openUrl, type PackStatus, type ProjectPage } from "../../lib/api";
  import { t } from "../../lib/i18n/index.svelte";
  import { sourceName } from "../../lib/sources.svelte";
  import SourceBadges from "../../components/SourceBadges.svelte";

  let { pack, busy, locked, lockedHint, onversions, onupdate }: {
    pack: PackStatus;
    /** An update or version change is running. */
    busy: boolean;
    /** The game is running or starting. */
    locked: boolean; lockedHint: string;
    onversions: () => void;
    onupdate: () => void;
  } = $props();

  let page = $state<ProjectPage | null>(null);
  let body = $state("");
  let expanded = $state(false);
  let overflows = $state(false);
  let bodyEl = $state<HTMLElement | null>(null);
  let rich: typeof import("../../lib/richText") | null = null;

  $effect(() => {
    const key = `${pack.source}:${pack.project}`;
    page = null; body = ""; expanded = false;
    Promise.all([api.projectDetails("modpack", [{ source: pack.source, id: pack.project }]), import("../../lib/richText")])
      .then(([p, r]) => {
        if (key !== `${pack.source}:${pack.project}`) return;
        rich = r; page = p;
        body = p.body.trim() ? r.renderRich(p.body, p.body_format as "markdown" | "html", p.source === "curseforge" ? "https://www.curseforge.com" : p.source === "modrinth" ? "https://modrinth.com" : null) : "";
      })
      .catch(() => {}); // the card still shows what pack_status knows
  });
  // "More" only when the description is taller than the collapsed height.
  $effect(() => {
    body;
    if (!bodyEl) return;
    const el = bodyEl;
    const measure = () => (overflows = el.scrollHeight > el.clientHeight + 4);
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  });
  function onLinks(e: MouseEvent) { rich?.linkClicks(openUrl)(e); }

  const linkLabel = (k: string) => (k === "source" ? t("project.links.source") : k === "issues" ? t("project.links.issues") : k === "wiki" ? t("project.links.wiki")
    : k === "discord" ? t("project.links.discord") : k === "donation" ? t("project.links.donation") : t("project.links.website"));
  const linkIcon = (k: string) => (k === "source" ? "code" : k === "issues" ? "bug_report" : k === "wiki" ? "menu_book" : k === "discord" ? "forum" : k === "donation" ? "volunteer_activism" : "language");
  const icon = $derived(pack.icon ?? page?.icon ?? null);
</script>

<section class="packcard" aria-label={t("content.pack.aria", { pack: pack.title })}>
  <div class="top">
    {#if icon}<img class="picon" src={icon} alt="" />{:else}<span class="picon sym"><m3e-icon variant="rounded" name="deployed_code"></m3e-icon></span>{/if}
    <div class="titles">
      <div class="eyebrow">{t("content.pack.eyebrow")}</div>
      <h3><button class="title" onclick={() => pack.url && openUrl(pack.url)} title={pack.url || undefined}>{page?.title ?? pack.title}</button></h3>
      <div class="meta">
        {#if page?.author}<span>{t("browse.byAuthor", { author: page.author })}</span>{/if}
        {#if pack.current}<span class="ver"><m3e-icon variant="rounded" name="check_circle"></m3e-icon>{t("content.pack.installedVersion", { version: pack.current })}</span>{/if}
        <SourceBadges keys={[pack.source]} />
      </div>
    </div>
  </div>

  {#if page?.summary}<p class="summary">{page.summary}</p>{/if}

  {#if body}
    <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
    <div class="desc rich" class:open={expanded} class:fade={!expanded && overflows} bind:this={bodyEl} onclick={onLinks}>{@html body}</div>
    {#if overflows || expanded}
      <button class="more" onclick={() => (expanded = !expanded)} aria-expanded={expanded}>
        <m3e-icon variant="rounded" name={expanded ? "expand_less" : "expand_more"}></m3e-icon>{expanded ? t("content.pack.less") : t("content.pack.more")}
      </button>
    {/if}
  {/if}

  {#if pack.url || page?.links.length}
    <div class="links">
      {#if pack.url}<button class="linkchip" onclick={() => openUrl(pack.url)}><m3e-icon variant="rounded" name="open_in_new"></m3e-icon>{sourceName(pack.source)}</button>{/if}
      {#each page?.links ?? [] as l (l.url)}
        <button class="linkchip" onclick={() => openUrl(l.url)} title={l.url}><m3e-icon variant="rounded" name={linkIcon(l.kind)}></m3e-icon>{linkLabel(l.kind)}</button>
      {/each}
    </div>
  {/if}

  <div class="status">
    <div class="state">
      {#if busy}<m3e-icon variant="rounded" name="progress_activity" class="spin"></m3e-icon>{t("content.updatingPack")}
      {:else if pack.latest}<m3e-icon variant="rounded" name="new_releases"></m3e-icon>{#each t("content.packAvailable", { version: "\u0000" }).split("\u0000") as part, n}{#if n}<strong>{pack.latest.version_name}</strong>{/if}{part}{/each}
      {:else}<m3e-icon variant="rounded" name="task_alt"></m3e-icon>{t("content.upToDate")}{/if}
    </div>
    <m3e-button variant="text" size="small" disabled={busy} onclick={onversions}>
      <m3e-icon variant="rounded" slot="icon" name="history"></m3e-icon>{t("content.versions")}
    </m3e-button>
    {#if pack.latest}
      <m3e-button variant="filled" size="small" disabled={busy || locked} title={locked ? lockedHint : undefined} onclick={onupdate}>
        <m3e-icon variant="rounded" slot="icon" name="upgrade"></m3e-icon>{t("content.updateTo", { version: pack.latest.version_name })}
      </m3e-button>
    {/if}
  </div>
</section>

<style>
  .packcard {
    display: flex; flex-direction: column; gap: 12px; padding: 20px 20px 14px; border-radius: 28px;
    background: var(--md-sys-color-surface-container-high); color: var(--md-sys-color-on-surface);
  }
  .top { display: flex; align-items: center; gap: 16px; }
  .picon { width: 64px; height: 64px; border-radius: 18px; flex: none; object-fit: cover; }
  .picon.sym { display: grid; place-items: center; background: var(--md-sys-color-secondary-container); color: var(--md-sys-color-on-secondary-container); --m3e-icon-size: 32px; }
  .titles { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 2px; }
  .eyebrow { font-size: 12px; font-weight: 600; letter-spacing: .04em; text-transform: uppercase; color: var(--md-sys-color-primary); }
  h3 { margin: 0; font-size: 22px; font-weight: 500; line-height: 1.25; min-width: 0; }
  .title { font: inherit; color: inherit; background: none; border: 0; padding: 0; cursor: pointer; text-align: left; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; max-width: 100%; }
  .title:hover { text-decoration: underline; }
  .meta { display: flex; flex-wrap: wrap; align-items: center; gap: 4px 12px; font-size: 13px; color: var(--md-sys-color-on-surface-variant); }
  .ver { display: inline-flex; align-items: center; gap: 4px; --m3e-icon-size: 16px; }
  .summary { margin: 0; font-size: 14px; color: var(--md-sys-color-on-surface-variant); }
  .desc { font-size: 14px; max-height: 6.5em; overflow: hidden; position: relative; }
  .desc.open { max-height: none; }
  .desc.fade { -webkit-mask-image: linear-gradient(to bottom, #000 55%, transparent); mask-image: linear-gradient(to bottom, #000 55%, transparent); }
  .desc :global(img) { max-width: 100%; height: auto; }
  .more {
    align-self: flex-start; font: inherit; font-size: 13px; font-weight: 600; display: inline-flex; align-items: center; gap: 4px; --m3e-icon-size: 18px;
    background: none; border: 0; padding: 4px 8px 4px 4px; margin-top: -6px; border-radius: 12px; cursor: pointer; color: var(--md-sys-color-primary);
  }
  .more:hover { background: var(--md-sys-color-surface-container-highest); }
  .links { display: flex; flex-wrap: wrap; gap: 8px; }
  .linkchip {
    font: inherit; font-size: 13px; font-weight: 500; height: 32px; padding: 0 14px 0 10px; border-radius: 16px; cursor: pointer;
    display: inline-flex; align-items: center; gap: 6px; --m3e-icon-size: 18px;
    border: 0; background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface);
  }
  .status { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; padding-top: 2px; }
  .state { flex: 1; min-width: 0; display: flex; align-items: center; gap: 6px; font-size: 14px; color: var(--md-sys-color-on-surface-variant); --m3e-icon-size: 18px; }
  .state strong { color: var(--md-sys-color-primary); }
  .spin { animation: spin 1s linear infinite; }
  @keyframes spin { to { transform: rotate(360deg); } }
</style>
