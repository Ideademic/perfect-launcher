<script lang="ts">
  import { focusFirst, isSubmitEnter } from "../lib/dialogKeys";
  import { onMount } from "svelte";
  import { api, buildLabel, loaderLabel, LOADER_ORDER, versionNote, type HorizonBuildList, type LoaderKind, type LoaderVersionItem, type VersionItem } from "../lib/api";
  import { randomIcon } from "../lib/icons";
  import { app, refreshInstances, toast } from "../lib/state.svelte";
  import Choice from "../components/Choice.svelte";
  import Field from "../components/Field.svelte";
  import { t } from "../lib/i18n/index.svelte";

  let { onclose }: { onclose: () => void } = $props();

  let versions = $state<VersionItem[]>([]);
  let minecraft = $state("");
  let kind = $state<LoaderKind>("fabric");
  let allLoaderVersions = $state<LoaderVersionItem[]>([]);
  let snapshots = $state(!!app.settings?.show_snapshots);
  let prereleases = $state(false);
  let loaderVersions = $derived(allLoaderVersions.filter((v) => prereleases || !v.pre));
  let onlyPre = $derived(loaderVersions.length === 0 && allLoaderVersions.length > 0);
  let loaderVersion = $state("");
  let name = $state("");
  let nameTouched = $state(false);
  let loadingLoaders = $state(false);
  let busy = $state(false);
  // Horizon: Minecraft is fixed to the build's version; its "loader versions" are Horizon builds.
  const horizon = $derived(kind === "horizon");
  let builds = $state<HorizonBuildList | null>(null);
  let buildsError = $state("");
  let build = $state("");
  $effect(() => {
    if (!horizon || builds) return;
    loadingLoaders = true;
    api.horizonBuilds().then((l) => { builds = l; build = l.builds[0]?.id ?? ""; })
      .catch((e) => (buildsError = String(e))).finally(() => (loadingLoaders = false));
  });
  const hzMinecraft = $derived(builds?.minecraft ?? "26.3");

  let shown = $derived(versions.filter((v) => v.kind === "release" || snapshots || v.id === minecraft));
  // Turning snapshots off while one is picked goes back to the newest release.
  $effect(() => { if (!snapshots && versions.length && versions.find((v) => v.id === minecraft)?.kind !== "release") minecraft = versions.find((v) => v.kind === "release")?.id ?? ""; });

  onMount(async () => {
    try {
      versions = await api.listVersions();
      minecraft = versions.find((v) => v.kind === "release")?.id ?? "";
    } catch (e) { toast(String(e), true); }
  });

  $effect(() => {
    const mc = minecraft, k = kind;
    if (!nameTouched) name = k === "vanilla" ? `Minecraft ${mc}` : k === "horizon" ? `Horizon ${hzMinecraft}` : `${loaderLabel[k]} ${mc}`;
    allLoaderVersions = []; loaderVersion = "";
    if (!mc || k === "vanilla" || k === "horizon") return;
    loadingLoaders = true;
    api.loaderVersions(k, mc).then((v) => {
      if (mc !== minecraft || k !== kind) return;
      allLoaderVersions = v;
    }).catch((e) => toast(String(e), true)).finally(() => (loadingLoaders = false));
  });

  // Keep the chosen loader version while it's still offered; otherwise the newest one shown.
  $effect(() => { const list = loaderVersions; if (!list.some((v) => v.version === loaderVersion)) loaderVersion = list[0]?.version ?? ""; });
  let unsupported = $derived(kind !== "vanilla" && !horizon && !loadingLoaders && loaderVersions.length === 0 && !!minecraft);
  let canCreate = $derived(horizon ? !busy && !!build : !busy && !!minecraft && !unsupported && (kind === "vanilla" || !!loaderVersion));
  /** Why there's no Horizon build to pick (none for this computer, or the list couldn't load). */
  const noBuilds = $derived(buildsError || (builds && !builds.builds.length
    ? [builds.platform_supported ? t("horizon.noBuilds") : t("horizon.notForThisComputer"), ...builds.notices].join(" ") : ""));

  async function create() {
    busy = true;
    try {
      const inst = horizon
        ? await api.createInstance(name.trim() || `Horizon ${hzMinecraft}`, hzMinecraft, { kind, version: build }, randomIcon())
        : await api.createInstance(name.trim() || `Minecraft ${minecraft}`, minecraft, { kind, version: kind === "vanilla" ? null : loaderVersion }, randomIcon());
      await refreshInstances();
      app.selected = inst.id;
      onclose();
    } catch (e) { toast(String(e), true); }
    busy = false;
  }
</script>

<svelte:window onkeydown={(e) => {
  if (e.key === "Escape") onclose();
  else if (isSubmitEnter(e) && canCreate) { e.preventDefault(); create(); }
}} />
<div class="scrim" onclick={onclose} role="presentation"></div>
<div class="dialog" role="dialog" aria-modal="true" aria-labelledby="ni-title" use:focusFirst>
  <h2 id="ni-title">{t("library.newInstance")}</h2>

  <Field label={t("common.loader")}>
    <Choice bind:value={kind} label={t("common.loader")} options={LOADER_ORDER.map((k) => ({ value: k, label: loaderLabel[k] }))} />
  </Field>

  {#if horizon}
  <p class="about">{t("horizon.about", { minecraft: hzMinecraft })}</p>
  <div class="two">
    <Field label={t("common.minecraftVersion")} hint={t("horizon.minecraftLocked")}>
      <select disabled><option>{hzMinecraft}</option></select>
    </Field>
    <Field label={t("horizon.build")} hint={noBuilds || undefined}>
      <select bind:value={build} disabled={loadingLoaders || !builds?.builds.length}>
        {#if loadingLoaders}<option>{t("common.loading")}</option>{/if}
        {#each builds?.builds ?? [] as b, i (b.id)}
          <option value={b.id}>{buildLabel(b.id)}{i === 0 && b.online ? t("newInstance.latest") : ""}{b.downloaded ? t("horizon.downloadedNote") : ""}</option>
        {/each}
      </select>
    </Field>
  </div>
  {:else}
  <div class="two">
    <Field label={t("common.minecraftVersion")}>
      <select bind:value={minecraft}>
        {#each shown as v}<option value={v.id}>{v.id}{versionNote(v)}</option>{/each}
      </select>
    </Field>
    {#if kind !== "vanilla"}
      <Field label={t("newInstance.loaderVersion", { loader: loaderLabel[kind] })} hint={onlyPre ? t("newInstance.onlyPre", { loader: loaderLabel[kind], minecraft }) : unsupported ? t("newInstance.unsupported", { loader: loaderLabel[kind], minecraft }) : undefined}>
        <select bind:value={loaderVersion} disabled={loadingLoaders || unsupported}>
          {#if loadingLoaders}<option>{t("common.loading")}</option>{/if}
          {#each loaderVersions as v, i}<option value={v.version}>{v.version}{v.pre ? t("versionNote.preRelease") : ""}{i === 0 ? t("newInstance.latest") : ""}</option>{/each}
        </select>
      </Field>
    {/if}
  </div>

  <div class="toggles">
    <label class="row"><span>{t("newInstance.snapshots")}</span><input type="checkbox" class="switch" bind:checked={snapshots} /></label>
    {#if kind !== "vanilla"}
      <label class="row"><span>{t("newInstance.loaderPre", { loader: loaderLabel[kind] })}</span><input type="checkbox" class="switch" bind:checked={prereleases} /></label>
    {/if}
  </div>
  {/if}

  <Field label={t("common.name")}>
    <input bind:value={name} oninput={() => (nameTouched = true)} />
  </Field>

  <div class="actions">
    <m3e-button variant="text" onclick={onclose}>{t("common.cancel")}</m3e-button>
    <m3e-button variant="filled" disabled={!canCreate} onclick={create}>{t("newInstance.create")}</m3e-button>
  </div>
</div>

<style>
  .scrim { position: fixed; inset: 0; background: rgb(0 0 0 / .32); animation: fade 200ms; z-index: 10; }
  .dialog {
    position: fixed; z-index: 11; left: 50%; top: 50%; transform: translate(-50%, -50%);
    width: min(560px, calc(100vw - 48px)); padding: 24px; border-radius: 28px;
    background: var(--md-sys-color-surface-container-high); color: var(--md-sys-color-on-surface);
    display: flex; flex-direction: column; gap: 20px;
    animation: rise 400ms cubic-bezier(.2, 1.3, .4, 1);
  }
  h2 { margin: 0; font-size: 24px; font-weight: 500; }
  .about { margin: 0; font-size: 14px; color: var(--md-sys-color-on-surface-variant); }
  .toggles { display: flex; flex-direction: column; gap: 10px; }
  .row { display: flex; align-items: center; justify-content: space-between; gap: 12px; font-size: 14px; }
  .two { display: grid; grid-template-columns: 1fr 1fr; gap: 12px; }
  .actions { display: flex; justify-content: flex-end; gap: 8px; }
  @keyframes fade { from { opacity: 0; } }
  @keyframes rise { from { opacity: 0; transform: translate(-50%, -46%) scale(.96); } }
</style>
