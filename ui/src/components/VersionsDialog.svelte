<script lang="ts">
  import { kindIcon, api, openUrl, loaderLabel, type FileRef, type Hit, type Instance, type Kind, type LoaderKind, type VersionList } from "../lib/api";
  import { t, formatDate } from "../lib/i18n/index.svelte";

  let { hit, kind, inst, installed, oninstall, onclose, action, busyText, installedText, scope }: {
    hit: Hit; kind: Kind; inst: Instance | undefined;
    /** "source:version_id" of what's installed in `inst`. */
    installed: Set<string>;
    oninstall: (f: FileRef) => Promise<void>;
    onclose: () => void;
    /** Labels for other uses (e.g. picking a modpack version for an existing instance). */
    action?: string; busyText?: string; installedText?: string; scope?: string;
  } = $props();

  let list = $state<VersionList | null>(null);
  let error = $state("");
  let busy = $state<string | null>(null);
  // Modpacks install as a new instance, so they're never filtered by one.
  let filtered = $derived(kind !== "modpack" && !!inst);
  let both = $derived(hit.others.length > 0);

  $effect(() => {
    const refs = [{ source: hit.source, id: hit.id }, ...hit.others.map((o) => ({ source: o.source, id: o.id }))];
    list = null; error = "";
    api.contentVersions(filtered ? inst!.id : null, kind, refs).then((r) => (list = r)).catch((e) => (error = String(e)));
  });

  const vkey = (f: FileRef) => `${f.source}:${f.version_id}`;
  const site = (s: string) => (s === "modrinth" ? "Modrinth" : "CurseForge");
  function date(s: string) {
    const d = new Date(s);
    return isNaN(+d) ? "" : formatDate(d, { year: "numeric", month: "short", day: "numeric" });
  }
  function detail(f: FileRef) {
    const loaders = f.loaders.map((l) => loaderLabel[l as LoaderKind] ?? l).join(", ");
    const mc = f.game_versions.length > 3 ? `${f.game_versions.slice(0, 3).join(", ")} +${f.game_versions.length - 3}` : f.game_versions.join(", ");
    return [mc, loaders].filter(Boolean).join(" · ");
  }
  async function install(f: FileRef) {
    busy = vkey(f);
    try { await oninstall(f); } finally { busy = null; }
  }
</script>

<svelte:window onkeydown={(e) => e.key === "Escape" && onclose()} />
<div class="scrim" onclick={onclose} role="presentation"></div>
<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="vd-title">
  <div class="head">
    {#if hit.icon}<img src={hit.icon} alt="" />{:else}<span class="ph"><m3e-icon variant="rounded" name={kindIcon(kind)}></m3e-icon></span>{/if}
    <div class="titles">
      <h2 id="vd-title">{hit.title}</h2>
      <div class="sub">
        {#if both}<span class="both">{t("versions.bothPlatforms")}</span>{/if}
        {#each [hit, ...hit.others] as r}
          <button class="link" onclick={() => openUrl(r.url)}>{site(r.source)}<m3e-icon variant="rounded" name="open_in_new"></m3e-icon></button>
        {/each}
      </div>
    </div>
    <m3e-icon-button onclick={onclose} aria-label={t("common.close")}><m3e-icon variant="rounded" name="close"></m3e-icon></m3e-icon-button>
  </div>

  <p class="scope">
    {#if scope}{scope}
    {:else if filtered}{kind === "mod" && inst!.loader.kind !== "vanilla"
      ? t("versions.forInstanceLoader", { name: inst!.name, minecraft: inst!.minecraft, loader: loaderLabel[inst!.loader.kind] })
      : t("versions.forInstance", { name: inst!.name, minecraft: inst!.minecraft })}
    {:else if kind === "modpack"}{t("versions.allModpack")}
    {:else}{t("versions.all")}{/if}
  </p>

  {#if list?.notices.length}<div class="notices">{#each list.notices as n}<div>{n}</div>{/each}</div>{/if}

  <div class="versions">
    {#if error}
      <div class="empty">{error}</div>
    {:else if !list}
      <div class="empty"><m3e-loading-indicator></m3e-loading-indicator></div>
    {:else if list.versions.length === 0}
      <div class="empty">{filtered ? t("versions.noneFor", { minecraft: inst!.minecraft }) : t("versions.none")}</div>
    {:else}
      {#each list.versions as f (vkey(f))}
        {@const isIn = installed.has(vkey(f))}
        <div class="ver">
          <div class="vtext">
            <div class="vname"><span class="src {f.source}">{site(f.source)}</span><span class="name" title={f.filename}>{f.version_name}</span></div>
            <div class="vmeta">
              {date(f.published)}{#if detail(f)} · {detail(f)}{/if}
              {#if !f.url}· <m3e-icon variant="rounded" name="open_in_new"></m3e-icon> {t("versions.websiteOnly")}{/if}
            </div>
          </div>
          {#if isIn}
            <m3e-button variant="tonal" size="small" disabled><m3e-icon variant="rounded" slot="icon" name="check"></m3e-icon>{installedText ?? t("common.installed")}</m3e-button>
          {:else}
            <m3e-button variant="outlined" size="small" disabled={busy !== null || (kind !== "modpack" && !inst)} onclick={() => install(f)}>
              {#if busy === vkey(f)}{busyText ?? t("common.installing")}{:else}<m3e-icon variant="rounded" slot="icon" name="download"></m3e-icon>{action ?? t("common.install")}{/if}
            </m3e-button>
          {/if}
        </div>
      {/each}
    {/if}
  </div>
</div>

<style>
  .scrim { position: fixed; inset: 0; background: rgb(0 0 0 / .32); animation: fade 200ms; z-index: 10; }
  .dialog {
    position: fixed; z-index: 11; left: 50%; top: 50%; transform: translate(-50%, -50%);
    width: min(640px, calc(100vw - 48px)); max-height: calc(100vh - 64px); padding: 24px 16px 16px; border-radius: 28px;
    background: var(--md-sys-color-surface-container-high); color: var(--md-sys-color-on-surface);
    display: flex; flex-direction: column; gap: 12px;
    animation: rise 400ms cubic-bezier(.2, 1.3, .4, 1);
  }
  .head { display: flex; align-items: center; gap: 14px; padding: 0 8px; }
  .head img, .ph { width: 48px; height: 48px; border-radius: 12px; flex: none; object-fit: cover; background: var(--md-sys-color-surface-container-highest); }
  .ph { display: grid; place-items: center; color: var(--md-sys-color-on-surface-variant); }
  .titles { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 4px; }
  h2 { margin: 0; font-size: 22px; font-weight: 400; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .sub { display: flex; align-items: center; gap: 10px; font-size: 13px; }
  .link {
    font: inherit; display: inline-flex; align-items: center; gap: 2px; background: none; border: 0; padding: 0; cursor: pointer;
    color: var(--md-sys-color-primary); --m3e-icon-size: 14px;
  }
  .link:hover { text-decoration: underline; }
  .scope { margin: 0; padding: 0 8px; font-size: 13px; color: var(--md-sys-color-on-surface-variant); }
  .notices { margin: 0 8px; padding: 8px 14px; border-radius: 14px; font-size: 13px; background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface-variant); }
  .versions { flex: 1; min-height: 120px; overflow: auto; display: flex; flex-direction: column; gap: 2px; }
  .empty { display: grid; place-items: center; padding: 32px; color: var(--md-sys-color-on-surface-variant); font-size: 14px; }
  .ver { display: flex; align-items: center; gap: 12px; padding: 8px 8px 8px 12px; border-radius: 16px; transition: background 200ms; }
  .ver:hover { background: var(--md-sys-color-surface-container-highest); }
  .vtext { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 2px; }
  .vname { display: flex; align-items: center; gap: 8px; min-width: 0; }
  .name { font-size: 14px; font-weight: 600; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; user-select: text; }
  .vmeta { font-size: 12px; color: var(--md-sys-color-on-surface-variant); display: flex; align-items: center; gap: 4px; flex-wrap: wrap; --m3e-icon-size: 13px; }
  .src { flex: none; font-size: 11px; font-weight: 600; padding: 2px 8px; border-radius: 6px; }
  .src.modrinth { background: var(--md-sys-color-primary-container); color: var(--md-sys-color-on-primary-container); }
  .src.curseforge { background: var(--md-sys-color-tertiary-container); color: var(--md-sys-color-on-tertiary-container); }
  /* Same yellow as the search badge: mixed with the theme so it reads in light and dark. */
  .both {
    font-size: 11px; font-weight: 600; padding: 2px 8px; border-radius: 6px;
    background: color-mix(in oklab, #ffcc00 34%, var(--md-sys-color-surface));
    color: color-mix(in oklab, #c79a00 40%, var(--md-sys-color-on-surface));
  }
  @keyframes fade { from { opacity: 0; } }
  @keyframes rise { from { opacity: 0; transform: translate(-50%, -46%) scale(.96); } }
</style>
