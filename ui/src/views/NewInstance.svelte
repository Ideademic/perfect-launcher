<script lang="ts">
  import { focusFirst, isSubmitEnter } from "../lib/dialogKeys";
  import { onMount } from "svelte";
  import { api, loaderLabel, type LoaderKind, type VersionItem } from "../lib/api";
  import { randomIcon } from "../lib/icons";
  import { app, refreshInstances, toast } from "../lib/state.svelte";
  import Choice from "../components/Choice.svelte";
  import Field from "../components/Field.svelte";

  let { onclose }: { onclose: () => void } = $props();

  let versions = $state<VersionItem[]>([]);
  let minecraft = $state("");
  let kind = $state<LoaderKind>("fabric");
  let loaderVersions = $state<string[]>([]);
  let loaderVersion = $state("");
  let name = $state("");
  let nameTouched = $state(false);
  let loadingLoaders = $state(false);
  let busy = $state(false);

  let shown = $derived(versions.filter((v) => v.kind === "release" || app.settings?.show_snapshots));

  onMount(async () => {
    try {
      versions = await api.listVersions();
      minecraft = versions.find((v) => v.kind === "release")?.id ?? "";
    } catch (e) { toast(String(e), true); }
  });

  $effect(() => {
    const mc = minecraft, k = kind;
    if (!nameTouched) name = k === "vanilla" ? `Minecraft ${mc}` : `${loaderLabel[k]} ${mc}`;
    loaderVersions = []; loaderVersion = "";
    if (!mc || k === "vanilla") return;
    loadingLoaders = true;
    api.loaderVersions(k, mc).then((v) => {
      if (mc !== minecraft || k !== kind) return;
      loaderVersions = v; loaderVersion = v[0] ?? "";
    }).catch((e) => toast(String(e), true)).finally(() => (loadingLoaders = false));
  });

  let unsupported = $derived(kind !== "vanilla" && !loadingLoaders && loaderVersions.length === 0 && !!minecraft);
  let canCreate = $derived(!busy && !!minecraft && !unsupported && (kind === "vanilla" || !!loaderVersion));

  async function create() {
    busy = true;
    try {
      const inst = await api.createInstance(name.trim() || `Minecraft ${minecraft}`, minecraft, { kind, version: kind === "vanilla" ? null : loaderVersion }, randomIcon());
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
  <h2 id="ni-title">New instance</h2>

  <Field label="Mod loader">
    <Choice bind:value={kind} label="Mod loader" options={[
      { value: "vanilla", label: "Vanilla" }, { value: "fabric", label: "Fabric" }, { value: "quilt", label: "Quilt" },
      { value: "neoforge", label: "NeoForge" }, { value: "forge", label: "Forge" },
    ]} />
  </Field>

  <div class="two">
    <Field label="Minecraft version">
      <select bind:value={minecraft}>
        {#each shown as v}<option value={v.id}>{v.id}{v.kind !== "release" ? " (snapshot)" : ""}</option>{/each}
      </select>
    </Field>
    {#if kind !== "vanilla"}
      <Field label="{loaderLabel[kind]} version" hint={unsupported ? `${loaderLabel[kind]} isn't available for ${minecraft}` : undefined}>
        <select bind:value={loaderVersion} disabled={loadingLoaders || unsupported}>
          {#if loadingLoaders}<option>Loading…</option>{/if}
          {#each loaderVersions as v, i}<option value={v}>{v}{i === 0 ? " (latest)" : ""}</option>{/each}
        </select>
      </Field>
    {/if}
  </div>

  <Field label="Name">
    <input bind:value={name} oninput={() => (nameTouched = true)} />
  </Field>

  <div class="actions">
    <m3e-button variant="text" onclick={onclose}>Cancel</m3e-button>
    <m3e-button variant="filled" disabled={!canCreate} onclick={create}>Create</m3e-button>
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
  .two { display: grid; grid-template-columns: 1fr 1fr; gap: 12px; }
  .actions { display: flex; justify-content: flex-end; gap: 8px; }
  @keyframes fade { from { opacity: 0; } }
  @keyframes rise { from { opacity: 0; transform: translate(-50%, -46%) scale(.96); } }
</style>
