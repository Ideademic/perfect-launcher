<script lang="ts">
  import { isSubmitEnter, modalDialog } from "../lib/dialogKeys";
  // Skins & capes of the active account. Every change starts from the live profile:
  // it's fetched when the view opens or the account changes, and again by the backend
  // right before applying anything.
  import { api, pickSkinFile, type DefaultSkin, type LibrarySkin, type SkinVariant, type SkinView } from "../lib/api";
  import { app, refreshAccounts, toast } from "../lib/state.svelte";
  import Head from "../components/Head.svelte";
  import Choice from "../components/Choice.svelte";
  import Field from "../components/Field.svelte";
  import SkinViewer from "../components/SkinViewer.svelte";
  import SkinFront from "../components/SkinFront.svelte";
  import { formatDate, t } from "../lib/i18n/index.svelte";
  import { looks } from "../lib/a11yPrefs.svelte";

  let account = $derived(app.accounts.accounts.find((a) => a.uuid === app.accounts.active) ?? null);

  let data = $state<SkinView | null>(null);
  let loading = $state(false);
  let error = $state<string | null>(null);
  /** What's being changed right now; all change controls are disabled meanwhile. */
  let busy = $state<string | null>(null);
  const reduced = $derived(looks(app.settings).motion === "reduced");
  // With reduced motion the model starts standing still; Idle and Walk still play when picked.
  let animation = $state<"idle" | "walk" | "none">(looks(app.settings).motion === "reduced" ? "none" : "idle");
  /** Hover previews on the 3D model. `cape: null` previews no cape. */
  let hoverSkin = $state<{ data: string; variant: SkinVariant } | null>(null);
  let hoverCape = $state<{ data: string | null } | null>(null);
  /** A picked file, previewed before it's applied or saved. */
  let pending = $state<{ path: string; name: string; data: string; variant: SkinVariant } | null>(null);
  let renaming = $state<LibrarySkin | null>(null);
  let renameText = $state("");
  let deleting = $state<LibrarySkin | null>(null);
  let menuFor = $state<LibrarySkin | null>(null);
  let viewer = $state<SkinViewer | null>(null);

  // Minecraft's default skins, read from a client jar (downloaded once if there's none yet).
  let defaults = $state<DefaultSkin[] | null>(null);
  let defaultsError = $state<string | null>(null);
  let defaultsAsked = false;
  function loadDefaults() {
    if (defaultsAsked) return;
    defaultsAsked = true; defaultsError = null;
    api.defaultSkins().then((d) => (defaults = d)).catch((e) => { defaultsError = String(e); defaultsAsked = false; });
  }
  /** Whether a default skin is the one being worn: same texture, or Minecraft's own alias for it. */
  const wearing = (d: DefaultSkin) => !!data?.skin && (data.skin.sha1 === d.sha1
    || (!!data.skin.alias && data.skin.alias.toLowerCase() === d.name.toLowerCase() && data.skin.variant === d.variant));
  const applyDefault = (d: DefaultSkin) =>
    change(t("skins.applying", { name: d.name }), t("skins.nowWearingVariant", { name: d.name, variant: variantLabel(d.variant) }), (uuid) => api.applyDefaultSkin(uuid, d.name, d.variant));

  let loadToken = 0;
  async function load(uuid: string) {
    const token = ++loadToken;
    loading = true; error = null;
    try {
      const v = await api.skinProfile(uuid);
      if (token !== loadToken) return;
      data = v;
      refreshAccounts();
    } catch (e) {
      if (token !== loadToken) return;
      data = null; error = String(e);
    } finally {
      if (token === loadToken) loading = false;
    }
  }

  // Follow the active account.
  let activeUuid = $derived(app.accounts.active);
  $effect(() => {
    const uuid = activeUuid;
    hoverSkin = null; hoverCape = null; pending = null;
    if (uuid) { load(uuid); loadDefaults(); }
    else { loadToken++; data = null; error = null; loading = false; }
  });

  let locked = $derived(loading || !!busy || !data || !!error);
  let activeCape = $derived(data?.capes.find((c) => c.active) ?? null);
  let shownSkin = $derived(hoverSkin ?? (pending ? { data: pending.data, variant: pending.variant } : null) ?? (data?.skin ? { data: data.skin.data, variant: data.skin.variant } : null));
  let shownCape = $derived(hoverCape ? hoverCape.data : activeCape?.data ?? null);
  let previewing = $derived(!!hoverSkin || !!hoverCape || !!pending);

  async function change(label: string, done: string, f: (uuid: string) => Promise<SkinView>) {
    const uuid = data?.uuid;
    if (!uuid || locked) return;
    busy = label;
    try {
      data = await f(uuid);
      await refreshAccounts();
      toast(done);
      return true;
    } catch (e) {
      toast(String(e), true);
      // Show whatever the server has now.
      if (app.accounts.active === uuid) load(uuid);
      return false;
    } finally {
      busy = null;
    }
  }

  async function pick() {
    const path = await pickSkinFile();
    if (!path) return;
    try {
      const f = await api.readSkinFile(path);
      pending = { path, name: f.name, data: f.data, variant: "classic" };
    } catch (e) { toast(String(e), true); }
  }
  async function applyPending() {
    const p = pending;
    if (!p) return;
    if (await change(t("skins.uploading"), t("skins.changed"), (uuid) => api.applySkinFile(uuid, p.path, p.name, p.variant))) pending = null;
  }
  async function savePending() {
    const p = pending;
    if (!p || !data) return;
    try {
      data.library = await api.addLibrarySkin(p.path, p.name, p.variant);
      pending = null;
      toast(t("skins.savedToLibrary"));
    } catch (e) { toast(String(e), true); }
  }

  const applyLib = (l: LibrarySkin, variant = l.variant) =>
    change(t("skins.applying", { name: l.name }), t("skins.nowWearing", { name: l.name }), (uuid) => api.applyLibrarySkin(uuid, l.id, variant));
  const resetSkin = () => change(t("skins.resetting"), t("skins.resetDone"), (uuid) => api.resetSkin(uuid));
  const equipCape = (id: string | null, name: string) =>
    change(id ? t("skins.equippingCape") : t("skins.hidingCape"), id ? t("skins.capeEquipped", { name }) : t("skins.capeHidden"), (uuid) => api.setCape(uuid, id));

  async function rename() {
    const l = renaming;
    if (!l || !data) return;
    try { data.library = await api.renameLibrarySkin(l.id, renameText); renaming = null; }
    catch (e) { toast(String(e), true); }
  }
  async function remove() {
    const l = deleting;
    if (!l || !data) return;
    try { data.library = await api.deleteLibrarySkin(l.id); deleting = null; if (data.current === l.id) data.current = null; }
    catch (e) { toast(String(e), true); }
  }

  const capeName = (alias: string | null) => alias ?? t("skins.cape");
  const variantLabel = (v: SkinVariant) => (v === "slim" ? t("skins.slim") : t("skins.classic"));
  const date = (iso: string) => formatDate(iso, { month: "short", day: "numeric", year: "numeric" });
</script>

<div class="page">
  <header data-tauri-drag-region>
    <m3e-heading variant="headline" size="large" emphasized>{t("nav.skins")}</m3e-heading>
    {#if account}
      <button class="who" title={t("skins.switchAccount")}>
        <m3e-menu-trigger for="account-menu"><Head skin={account.skin_url} size={28} /><span>{account.name}</span><m3e-icon variant="rounded" name="swap_horiz"></m3e-icon></m3e-menu-trigger>
      </button>
      <m3e-icon-button aria-label={t("skins.refresh")} title={t("skins.refresh")} disabled={loading || !!busy} onclick={() => account && load(account.uuid)}>
        <m3e-icon variant="rounded" name="refresh"></m3e-icon>
      </m3e-icon-button>
    {/if}
  </header>

  {#if !account}
    <div class="empty">
      <m3e-icon variant="rounded" name="checkroom" class="hero"></m3e-icon>
      <h3>{t("skins.signInTitle")}</h3>
      <p class="muted">{t("skins.signInHint")}</p>
      <m3e-button variant="filled" onclick={() => (app.signingIn = true)}><m3e-icon variant="rounded" slot="icon" name="login"></m3e-icon>{t("accounts.signIn")}</m3e-button>
    </div>
  {:else if error && !loading}
    <div class="empty">
      <m3e-icon variant="rounded" name="cloud_off" class="hero"></m3e-icon>
      <h3>{t("skins.loadFailed", { name: account.name })}</h3>
      <p class="muted">{error}</p>
      <m3e-button variant="filled" onclick={() => load(account.uuid)}><m3e-icon variant="rounded" slot="icon" name="refresh"></m3e-icon>{t("skins.retry")}</m3e-button>
    </div>
  {:else}
    <div class="layout">
      <section class="stage">
        <div class="model" class:dim={loading || !!busy}>
          {#if shownSkin?.data}
            <SkinViewer bind:this={viewer} skin={shownSkin.data} variant={shownSkin.variant} cape={shownCape} back={!!hoverCape} {animation} {reduced} width={300} height={400} />
          {:else}
            <div class="noskin">{loading ? "" : t("skins.noSkin")}</div>
          {/if}
          {#if loading || busy}
            <div class="overlay"><m3e-loading-indicator></m3e-loading-indicator><span>{busy ?? t("skins.gettingProfile")}</span></div>
          {/if}
          {#if previewing && !busy}<span class="badge">{t("skins.preview")}</span>{/if}
        </div>
        <div class="stage-controls">
          <Choice label={t("skins.animation")} options={[{ value: "none", label: t("skins.still") }, { value: "idle", label: t("skins.idle") }, { value: "walk", label: t("skins.walk") }]} bind:value={animation} />
          <m3e-icon-button aria-label={t("skins.resetCamera")} title={t("skins.resetCamera")} onclick={() => viewer?.resetView()}><m3e-icon variant="rounded" name="center_focus_strong"></m3e-icon></m3e-icon-button>
        </div>
        {#if data?.skin}
          <div class="muted small center">
            {data.skin.alias ? t("skins.defaultSkinNamed", { name: data.skin.alias.toLowerCase() }) : t("skins.currentSkin")} · {t("skins.model", { variant: variantLabel(data.skin.variant) })}
          </div>
        {/if}
        <p class="muted small center">{t("skins.dragHint")}</p>
      </section>

      <section class="side">
        {#if pending}
          <div class="pending">
            <div class="pending-head">
              <SkinFront src={pending.data} variant={pending.variant} height={72} />
              <div class="grow">
                <Field label={t("common.name")}><input bind:value={pending.name} maxlength="64" /></Field>
              </div>
            </div>
            <div class="row">
              <span class="label">{t("skins.arms")}</span>
              <Choice label={t("skins.armWidth")} options={[{ value: "classic", label: t("skins.classicWide") }, { value: "slim", label: t("skins.slim") }]} bind:value={pending.variant} />
            </div>
            <div class="actions">
              <m3e-button variant="text" onclick={() => (pending = null)}>{t("common.cancel")}</m3e-button>
              <m3e-button variant="tonal" disabled={!!busy} onclick={savePending}>{t("skins.saveToLibrary")}</m3e-button>
              <m3e-button variant="filled" disabled={locked} onclick={applyPending}><m3e-icon variant="rounded" slot="icon" name="check"></m3e-icon>{t("skins.apply")}</m3e-button>
            </div>
          </div>
        {:else}
          <div class="toolbar">
            <m3e-button variant="filled" disabled={locked} onclick={pick}><m3e-icon variant="rounded" slot="icon" name="upload"></m3e-icon>{t("skins.upload")}</m3e-button>
            <m3e-button variant="tonal" disabled={locked}>
              <m3e-menu-trigger for="skin-more"><m3e-icon variant="rounded" slot="icon" name="more_horiz"></m3e-icon>{t("common.more")}</m3e-menu-trigger>
            </m3e-button>
            <m3e-menu id="skin-more">
              <m3e-menu-item onclick={resetSkin}><m3e-icon variant="rounded" slot="icon" name="restart_alt"></m3e-icon>{t("skins.reset")}</m3e-menu-item>
              {#if data?.skin && data.current}
                {@const cur = data.library.find((l) => l.id === data!.current)}
                {#if cur}
                  <m3e-menu-item onclick={() => applyLib(cur, data!.skin!.variant === "slim" ? "classic" : "slim")}>
                    <m3e-icon variant="rounded" slot="icon" name="accessibility_new"></m3e-icon>{data.skin.variant === "slim" ? t("skins.switchToClassic") : t("skins.switchToSlim")}
                  </m3e-menu-item>
                {/if}
              {/if}
            </m3e-menu>
          </div>
          <p class="muted small">{t("skins.uploadHint")}</p>
        {/if}

        <h3>{t("skins.capes")}</h3>
        {#if data && data.capes.length === 0}
          <p class="muted small">{t("skins.noCapes")}</p>
        {:else if data}
          <div class="capes" onmouseleave={() => (hoverCape = null)} role="group" aria-label={t("skins.capes")}>
            <button class="cape" class:on={!activeCape} disabled={locked}
                    onmouseenter={() => (hoverCape = { data: null })} onfocus={() => (hoverCape = { data: null })}
                    onclick={() => activeCape && equipCape(null, "")} title={t("skins.noCape")}>
              <span class="cape-art none"><m3e-icon variant="rounded" name="block"></m3e-icon></span>
              <span class="cape-name">{t("skins.noCape")}</span>
              {#if !activeCape}<m3e-icon variant="rounded" name="check_circle" filled class="tick"></m3e-icon>{/if}
            </button>
            {#each data.capes as c (c.id)}
              <button class="cape" class:on={c.active} disabled={locked}
                      onmouseenter={() => (hoverCape = { data: c.data })} onfocus={() => (hoverCape = { data: c.data })}
                      onclick={() => !c.active && equipCape(c.id, capeName(c.alias))} title={capeName(c.alias)}>
                {#if c.data}<span class="cape-art" style:background-image="url({c.data})"></span>
                {:else}<span class="cape-art none"><m3e-icon variant="rounded" name="flag"></m3e-icon></span>{/if}
                <span class="cape-name">{capeName(c.alias)}</span>
                {#if c.active}<m3e-icon variant="rounded" name="check_circle" filled class="tick"></m3e-icon>{/if}
              </button>
            {/each}
          </div>
        {/if}

        <h3>{t("nav.library")}</h3>
        {#if data && data.library.length === 0}
          <p class="muted small">{t("skins.libraryEmpty")}</p>
        {:else if data}
          <div class="library" onmouseleave={() => (hoverSkin = null)} role="list">
            {#each data.library as l (l.id)}
              {@const current = data.current === l.id}
              <div class="tile" class:on={current} role="listitem" onmouseenter={() => (hoverSkin = { data: l.data, variant: l.variant })}>
                <button class="tile-main" disabled={locked || current} onclick={() => applyLib(l)} title={current ? t("skins.yourCurrent") : t("skins.wearName", { name: l.name })}>
                  <SkinFront src={l.data} variant={l.variant} height={96} />
                  <span class="tile-name">{l.name}</span>
                  <span class="tile-sub">{current ? t("skins.current") : `${variantLabel(l.variant)} · ${date(l.added)}`}</span>
                </button>
                {#if current}<m3e-icon variant="rounded" name="check_circle" filled class="tick"></m3e-icon>{/if}
                <m3e-icon-button class="tile-more" aria-label={t("skins.moreFor", { name: l.name })} onclick={() => (menuFor = l)}>
                  <m3e-menu-trigger for="lib-menu"><m3e-icon variant="rounded" name="more_vert"></m3e-icon></m3e-menu-trigger>
                </m3e-icon-button>
              </div>
            {/each}
          </div>
          <m3e-menu id="lib-menu">
            {#if menuFor}
              {@const l = menuFor}
              {@const current = data.current === l.id}
              {#if !current}
                <m3e-menu-item disabled={locked} onclick={() => applyLib(l)}><m3e-icon variant="rounded" slot="icon" name="checkroom"></m3e-icon>{t("skins.wear")}</m3e-menu-item>
              {/if}
              <m3e-menu-item disabled={locked} onclick={() => applyLib(l, l.variant === "slim" ? "classic" : "slim")}>
                <m3e-icon variant="rounded" slot="icon" name="accessibility_new"></m3e-icon>{l.variant === "slim" ? t("skins.wearWithClassic") : t("skins.wearWithSlim")}
              </m3e-menu-item>
              <m3e-menu-item onclick={() => { renaming = l; renameText = l.name; }}><m3e-icon variant="rounded" slot="icon" name="edit"></m3e-icon>{t("common.rename")}</m3e-menu-item>
              <m3e-menu-item onclick={() => (deleting = l)}><m3e-icon variant="rounded" slot="icon" name="delete"></m3e-icon>{t("skins.deleteFromLibrary")}</m3e-menu-item>
            {/if}
          </m3e-menu>
        {/if}

        <h3>{t("skins.defaultSkins")}</h3>
        {#if defaultsError}
          <p class="muted small">{defaultsError} <button class="inline" onclick={loadDefaults}>{t("common.retry")}</button></p>
        {:else if !defaults}
          <p class="muted small">{t("skins.gettingDefaults")}</p>
        {:else}
          <div class="library" onmouseleave={() => (hoverSkin = null)} role="list">
            {#each defaults as d (d.name + d.variant)}
              {@const on = wearing(d)}
              <div class="tile" class:on role="listitem" onmouseenter={() => d.data && (hoverSkin = { data: d.data, variant: d.variant })}>
                <button class="tile-main" disabled={locked || on} onclick={() => applyDefault(d)} title={on ? t("skins.yourCurrent") : t("skins.wearNameVariant", { name: d.name, variant: variantLabel(d.variant) })}>
                  {#if d.data}<SkinFront src={d.data} variant={d.variant} height={96} />{:else}<span class="noart"><m3e-icon variant="rounded" name="person"></m3e-icon></span>{/if}
                  <span class="tile-name">{d.name}</span>
                  <span class="tile-sub">{on ? t("skins.current") : variantLabel(d.variant)}</span>
                </button>
                {#if on}<m3e-icon variant="rounded" name="check_circle" filled class="tick"></m3e-icon>{/if}
              </div>
            {/each}
          </div>
        {/if}
      </section>
    </div>
  {/if}
</div>

{#if renaming || deleting}
  <div class="scrim" onclick={() => { renaming = null; deleting = null; }} role="presentation"></div>
  <div class="dialog" role="dialog" aria-modal="true" aria-labelledby="skin-dlg"
       use:modalDialog={{ onescape: () => { renaming = null; deleting = null; }, onkey: (e) => { if (deleting && isSubmitEnter(e)) { e.preventDefault(); remove(); } } }}>
    {#if renaming}
      <h2 id="skin-dlg">{t("skins.renameTitle")}</h2>
      <form onsubmit={(e) => { e.preventDefault(); rename(); }}>
        <Field label={t("common.name")}><input bind:value={renameText} maxlength="64" /></Field>
      </form>
      <div class="actions">
        <m3e-button variant="text" onclick={() => (renaming = null)}>{t("common.cancel")}</m3e-button>
        <m3e-button variant="filled" disabled={!renameText.trim()} onclick={rename}>{t("common.rename")}</m3e-button>
      </div>
    {:else if deleting}
      <h2 id="skin-dlg">{t("skins.deleteTitle", { name: deleting.name })}</h2>
      <p class="muted">{t("skins.deleteText")} {data?.current === deleting.id ? t("skins.deleteKeepWearing") : ""}</p>
      <div class="actions">
        <m3e-button variant="text" onclick={() => (deleting = null)}>{t("common.cancel")}</m3e-button>
        <m3e-button variant="filled" onclick={remove}>{t("common.delete")}</m3e-button>
      </div>
    {/if}
  </div>
{/if}

<style>
  .page { height: 100%; overflow: auto; }
  header { padding: 28px 28px 12px; display: flex; align-items: center; gap: 12px; }
  header m3e-heading { flex: 1; }
  .who {
    display: inline-flex; align-items: center; gap: 10px; padding: 6px 14px 6px 6px; border: 0; border-radius: 20px; cursor: pointer;
    font: inherit; font-size: 15px; font-weight: 500;
    background: var(--md-sys-color-secondary-container); color: var(--md-sys-color-on-secondary-container);
    transition: border-radius 300ms cubic-bezier(.2, 1.4, .4, 1); --m3e-icon-size: 18px;
  }
  .who:hover { border-radius: 12px; }
  .who :global(.head) { border-radius: 8px; overflow: hidden; }
  .who m3e-menu-trigger { display: inline-flex; align-items: center; gap: 10px; }
  .empty { display: flex; flex-direction: column; align-items: center; gap: 10px; text-align: center; padding: 64px 28px; }
  .empty h3 { margin: 4px 0 0; font-size: 22px; font-weight: 500; }
  .empty p { margin: 0 0 8px; max-width: 460px; }
  :global(.page .hero) { --m3e-icon-size: 48px; color: var(--md-sys-color-primary); }
  .layout { display: grid; grid-template-columns: 332px minmax(0, 1fr); gap: 24px; padding: 8px 28px 28px; align-items: start; }
  @media (max-width: 820px) { .layout { grid-template-columns: 1fr; } }
  .stage { position: sticky; top: 0; display: flex; flex-direction: column; align-items: center; gap: 10px; padding: 16px; border-radius: 28px; background: var(--md-sys-color-surface-container-low); }
  .model { position: relative; width: 300px; height: 400px; border-radius: 20px; overflow: hidden;
    background: radial-gradient(circle at 50% 40%, var(--md-sys-color-surface-container-highest), var(--md-sys-color-surface-container-low) 70%); }
  .model.dim :global(canvas) { opacity: .45; transition: opacity 200ms; }
  .noskin { display: grid; place-items: center; height: 100%; color: var(--md-sys-color-on-surface-variant); font-size: 13px; }
  .overlay { position: absolute; inset: 0; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 12px; font-size: 13px; text-align: center; padding: 24px; }
  .badge { position: absolute; top: 12px; left: 12px; padding: 4px 10px; border-radius: 10px; font-size: 12px; font-weight: 600;
    background: var(--md-sys-color-tertiary-container); color: var(--md-sys-color-on-tertiary-container); }
  .stage-controls { display: flex; align-items: center; gap: 8px; }
  .side { display: flex; flex-direction: column; gap: 12px; min-width: 0; }
  .toolbar { display: flex; gap: 8px; flex-wrap: wrap; }
  h3 { margin: 12px 0 0; font-size: 16px; font-weight: 600; }
  .muted { color: var(--md-sys-color-on-surface-variant); }
  .small { font-size: 12px; margin: 0; }
  .center { text-align: center; }
  .grow { flex: 1; min-width: 0; }
  .pending { display: flex; flex-direction: column; gap: 12px; padding: 16px; border-radius: 24px; background: var(--md-sys-color-secondary-container); color: var(--md-sys-color-on-secondary-container); animation: rise 350ms cubic-bezier(.2, 1.3, .4, 1); }
  .pending-head { display: flex; gap: 16px; align-items: center; }
  .row { display: flex; align-items: center; gap: 12px; flex-wrap: wrap; }
  .label { font-size: 13px; font-weight: 500; }
  .actions { display: flex; justify-content: flex-end; gap: 8px; flex-wrap: wrap; }
  .capes { display: grid; grid-template-columns: repeat(auto-fill, minmax(104px, 1fr)); gap: 8px; }
  .cape, .tile { position: relative; border-radius: 20px; background: var(--md-sys-color-surface-container-low); color: inherit;
    transition: border-radius 300ms cubic-bezier(.2, 1.4, .4, 1), background 150ms; }
  .cape { display: flex; flex-direction: column; align-items: center; gap: 8px; padding: 14px 8px 10px; border: 0; font: inherit; cursor: pointer; }
  .cape:hover:not(:disabled), .tile:hover { background: var(--md-sys-color-surface-container-high); border-radius: 28px; }
  .cape.on, .tile.on { background: var(--md-sys-color-primary-container); color: var(--md-sys-color-on-primary-container); }
  .cape:disabled { cursor: default; }
  /* Cape front: the 10x16 area at (1,1) of a 64x32 texture. */
  .cape-art { width: 40px; height: 64px; border-radius: 4px; background-size: 640% 200%; background-position: 1.852% 6.25%; image-rendering: pixelated; box-shadow: 0 2px 4px rgb(0 0 0 / .25); }
  .cape-art.none { display: grid; place-items: center; box-shadow: none; background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface-variant); }
  .cape-name { font-size: 13px; text-align: center; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; max-width: 100%; }
  :global(.capes .tick), :global(.library .tick) { position: absolute; top: 8px; left: 8px; --m3e-icon-size: 20px; color: var(--md-sys-color-primary); }
  .library { display: grid; grid-template-columns: repeat(auto-fill, minmax(132px, 1fr)); gap: 8px; }
  .tile-main { width: 100%; display: flex; flex-direction: column; align-items: center; gap: 6px; padding: 16px 8px 12px; border: 0; background: none; color: inherit; font: inherit; cursor: pointer; border-radius: inherit; }
  .tile-main:disabled { cursor: default; }
  .noart { width: 48px; height: 96px; display: grid; place-items: center; border-radius: 8px; background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface-variant); }
  .inline { font: inherit; background: none; border: 0; padding: 0; color: var(--md-sys-color-primary); cursor: pointer; text-decoration: underline; }
  .tile-name { font-size: 14px; font-weight: 500; max-width: 100%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .tile-sub { font-size: 12px; opacity: .75; }
  .tile :global(.tile-more) { position: absolute; top: 2px; right: 2px; }
  .scrim { position: fixed; inset: 0; background: rgb(0 0 0 / .32); z-index: 10; }
  .dialog {
    position: fixed; z-index: 11; left: 50%; top: 50%; transform: translate(-50%, -50%);
    width: min(420px, calc(100vw - 48px)); padding: 24px; border-radius: 28px;
    background: var(--md-sys-color-surface-container-high); color: var(--md-sys-color-on-surface);
    display: flex; flex-direction: column; gap: 16px;
  }
  .dialog h2 { margin: 0; font-size: 24px; font-weight: 500; }
  .dialog p { margin: 0; font-size: 14px; }
  @keyframes rise { from { opacity: 0; transform: translateY(12px); } }
</style>
