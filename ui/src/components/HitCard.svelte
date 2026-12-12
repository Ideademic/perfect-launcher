<script lang="ts">
  // One search result in Browse (and in Perfect Source Tool's "Preview in Browse"): icon, title with source badges,
  // summary, author and downloads, then Versions and Install. The title is the button that opens the project
  // (keyboard and screen readers); the rest of the card opens it on click too.
  import { kindIcon, type Hit, type Kind } from "../lib/api";
  import { formatCompact, t } from "../lib/i18n/index.svelte";
  import SourceBadges from "./SourceBadges.svelte";

  let { hit: h, kind, platformTag = false, done = false, busy = false, installLabel, installDisabled = false, installTitle, onopen, onversions, oninstall }: {
    hit: Hit; kind: Kind;
    /** Tag Java and Horizon packs (Horizon's resource packs list both). */
    platformTag?: boolean;
    /** Installed where installs go. */
    done?: boolean; busy?: boolean;
    installLabel: string;
    /** No installing here (a preview), with `installTitle` saying why. */
    installDisabled?: boolean; installTitle?: string;
    onopen: () => void; onversions: () => void; oninstall: () => void;
  } = $props();
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="hit" onclick={onopen}>
  {#if h.icon}<img src={h.icon} alt="" loading="lazy" />{:else}<span class="ph"><m3e-icon variant="rounded" name={kindIcon(kind)}></m3e-icon></span>{/if}
  <div class="text">
    <div class="title"><button class="name" onclick={(e) => { e.stopPropagation(); onopen(); }}>{h.title}</button><SourceBadges keys={[h.source, ...h.others.map((o) => o.source)]} />
      {#if platformTag}<span class="tag">{h.platform === "horizon" ? t("horizon.horizonPack") : t("horizon.javaPack")}</span>{/if}
      {#if h.native}<span class="tag build" title={t("horizon.nativeHint")}><m3e-icon variant="rounded" name="build"></m3e-icon>{t("horizon.needsBuilding")}</span>{/if}
    </div>
    <div class="summary">{h.summary}</div>
    <div class="meta">{#if h.author}{t("browse.byAuthor", { author: h.author })}{/if}{#if h.downloads || h.platform !== "horizon"}{#if h.author}{" · "}{/if}<m3e-icon variant="rounded" name="download"></m3e-icon> {formatCompact(h.downloads)}{/if}</div>
  </div>
  <div class="actions" onclick={(e) => e.stopPropagation()}>
    <m3e-button variant="text" size="small" onclick={onversions}><m3e-icon variant="rounded" slot="icon" name="history"></m3e-icon>{t("browse.versions")}</m3e-button>
    {#if done}
      <m3e-button variant="tonal" size="small" disabled><m3e-icon variant="rounded" slot="icon" name="check"></m3e-icon>{t("common.installed")}</m3e-button>
    {:else}
      <m3e-button variant="filled" size="small" disabled={busy || installDisabled} title={installTitle} onclick={oninstall}>
        {#if busy}{t("common.installing")}{:else}<m3e-icon variant="rounded" slot="icon" name="download"></m3e-icon>{installLabel}{/if}
      </m3e-button>
    {/if}
  </div>
</div>

<style>
  .tag { display: inline-flex; align-items: center; gap: 4px; font-size: 11px; font-weight: 600; padding: 2px 8px; border-radius: 8px;
    background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface-variant); --m3e-icon-size: 14px; }
  .tag.build { background: var(--md-sys-color-tertiary-container); color: var(--md-sys-color-on-tertiary-container); }
  .hit { display: flex; gap: 16px; align-items: center; padding: 12px; border-radius: 20px; transition: background 200ms; cursor: pointer; }
  .hit:hover, .hit:focus-visible { background: var(--md-sys-color-surface-container-low); outline: none; }
  .hit img, .ph { width: 64px; height: 64px; border-radius: 16px; flex: none; object-fit: cover; background: var(--md-sys-color-surface-container-high); }
  .ph { display: grid; place-items: center; color: var(--md-sys-color-on-surface-variant); }
  .text { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 3px; }
  .title { display: flex; align-items: center; gap: 6px; flex-wrap: wrap; }
  .name { font-size: 16px; font-weight: 600; }
  .hit:hover .name { text-decoration: underline; }
  .summary { font-size: 14px; color: var(--md-sys-color-on-surface-variant); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .meta { font-size: 12px; color: var(--md-sys-color-on-surface-variant); display: flex; align-items: center; gap: 4px; --m3e-icon-size: 14px; }
  .actions { display: flex; align-items: center; gap: 4px; flex: none; }
  /* The title is a real button: it looks like the title, and keyboard focus shows on the card. */
  button.name { font-family: inherit; line-height: inherit; text-align: left; color: inherit; background: none; border: 0; padding: 0; cursor: pointer; border-radius: 4px; }
  button.name:focus-visible { outline: 2px solid var(--md-sys-color-primary); outline-offset: 2px; }
  .hit:has(button.name:focus-visible) { background: var(--md-sys-color-surface-container-low); }
</style>
