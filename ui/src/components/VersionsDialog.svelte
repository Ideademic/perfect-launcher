<script lang="ts">
  import { modalDialog } from "../lib/dialogKeys";
  import { kindIcon, openUrl, type FileRef, type Hit, type Instance, type Kind, type LoaderKind, type Source } from "../lib/api";
  import { t } from "../lib/i18n/index.svelte";
  import { sourceName } from "../lib/sources.svelte";
  import SourceBadges from "./SourceBadges.svelte";
  import VersionsList from "./VersionsList.svelte";

  let { hit, kind, inst, installed, oninstall, onclose, action, busyText, installedText, scope, minecraft = null, loader = null, sources = null }: {
    hit: Hit; kind: Kind;
    /** The instance installs go into: the filters start at its Minecraft version and loader (not for modpacks). */
    inst: Instance | undefined;
    /** "source:version_id" of what's installed in `inst`. */
    installed: Set<string>;
    oninstall: (f: FileRef) => Promise<unknown>;
    onclose: () => void;
    /** Labels for other uses (e.g. picking a modpack version for an existing instance). */
    action?: string; busyText?: string; installedText?: string; scope?: string;
    /** Starting filters when there's no instance (Browse's filters). */
    minecraft?: string | null; loader?: LoaderKind | null;
    /** Browse's source filter (empty or null: every source). */
    sources?: Source[] | null;
  } = $props();

  // svelte-ignore state_referenced_locally
  const forInst = kind !== "modpack" && !!inst;
  // svelte-ignore state_referenced_locally
  const startMc = forInst ? inst!.minecraft : minecraft;
  // svelte-ignore state_referenced_locally
  const startLoader = forInst ? (kind === "mod" && inst!.loader.kind !== "vanilla" ? inst!.loader.kind : null) : loader;
</script>

<div class="scrim" onclick={onclose} role="presentation"></div>
<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="vd-title" use:modalDialog={{ onescape: onclose }}>
  <div class="head">
    {#if hit.icon}<img src={hit.icon} alt="" />{:else}<span class="ph"><m3e-icon variant="rounded" name={kindIcon(kind)}></m3e-icon></span>{/if}
    <div class="titles">
      <h2 id="vd-title">{hit.title}</h2>
      <div class="sub">
        {#if hit.others.length}<SourceBadges keys={[hit.source, ...hit.others.map((o) => o.source)]} />{/if}
        {#each [hit, ...hit.others] as r}
          {#if r.url && r.url !== "#"}<button class="link" onclick={() => openUrl(r.url)}>{sourceName(r.source)}<m3e-icon variant="rounded" name="open_in_new"></m3e-icon></button>{/if}
        {/each}
      </div>
    </div>
    <m3e-icon-button onclick={onclose} aria-label={t("common.close")}><m3e-icon variant="rounded" name="close"></m3e-icon></m3e-icon-button>
  </div>

  {#if scope}<p class="scope">{scope}</p>
  {:else if kind === "modpack"}<p class="scope">{t("versions.allModpack")}</p>{/if}

  <VersionsList {hit} {kind} {installed} {oninstall} {action} {busyText} {installedText} minecraft={startMc} loader={startLoader} {sources} />
</div>

<style>
  .scrim { position: fixed; inset: 0; background: rgb(0 0 0 / .32); animation: fade 200ms; z-index: 10; }
  .dialog {
    position: fixed; z-index: 11; left: 50%; top: 50%; transform: translate(-50%, -50%);
    width: min(720px, calc(100vw - 48px)); height: min(720px, calc(100vh - 64px)); padding: 24px 16px 16px; border-radius: 28px;
    background: var(--md-sys-color-surface-container-high); color: var(--md-sys-color-on-surface);
    display: flex; flex-direction: column; gap: 12px;
    animation: rise 400ms cubic-bezier(.2, 1.3, .4, 1);
  }
  .head { display: flex; align-items: center; gap: 14px; padding: 0 8px; }
  .head img, .ph { width: 48px; height: 48px; border-radius: 12px; flex: none; object-fit: cover; background: var(--md-sys-color-surface-container-highest); }
  .ph { display: grid; place-items: center; color: var(--md-sys-color-on-surface-variant); }
  .titles { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 4px; }
  h2 { margin: 0; font-size: 22px; font-weight: 400; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .sub { display: flex; align-items: center; gap: 10px; font-size: 13px; flex-wrap: wrap; }
  .link {
    font: inherit; display: inline-flex; align-items: center; gap: 2px; background: none; border: 0; padding: 0; cursor: pointer;
    color: var(--md-sys-color-primary); --m3e-icon-size: 14px;
  }
  .link:hover { text-decoration: underline; }
  .scope { margin: 0; padding: 0 8px; font-size: 13px; color: var(--md-sys-color-on-surface-variant); }
  @keyframes fade { from { opacity: 0; } }
  @keyframes rise { from { opacity: 0; transform: translate(-50%, -46%) scale(.96); } }
</style>
