<script lang="ts">
  // Export a Horizon instance as Horizon's own modpack (.hpack): its registry mods by id, version and SHA-256,
  // settings, resource packs and the mods' saved settings. Whatever Horizon's format can't hold is listed after.
  import { untrack } from "svelte";
  import { api, pickSavePath, type Exported, type Instance } from "../lib/api";
  import { toast } from "../lib/state.svelte";
  import { formatBytes, t } from "../lib/i18n/index.svelte";
  import Modal from "./Modal.svelte";
  import Field from "./Field.svelte";

  let { instance, onclose }: { instance: Instance; onclose: () => void } = $props();
  let name = $state(untrack(() => instance.name)), version = $state("1.0.0"), description = $state("");
  let working = $state(false);
  let result = $state<Exported | null>(null);

  async function start() {
    const n = name.trim() || instance.name, v = version.trim() || "1.0.0";
    const path = await pickSavePath(`${n} ${v}.hpack`.replace(/[\\/:*?"<>|]/g, "-"), "hpack");
    if (!path) return;
    working = true;
    try { result = await api.exportHpack(instance.id, { name: n, version: v, description: description.trim() }, path); }
    catch (e) { toast(String(e), true); }
    working = false;
  }
</script>

<Modal title={t("horizon.hpackTitle")} onclose={() => !working && onclose()} busy={working} width={520} onsubmit={() => (result ? onclose() : !working && start())}>
  {#if result}
    <div class="done">
      <m3e-icon variant="rounded" name="check_circle"></m3e-icon>
      <span>{t("export.savedTo", { size: formatBytes(result.size) })}</span>
      <code>{result.path}</code>
    </div>
    {#if result.skipped.length}
      <div class="skipped">
        <m3e-icon variant="rounded" name="info"></m3e-icon>
        <div>
          <strong>{t("horizon.hpackSkipped", { count: result.skipped.length })}</strong>
          {#each result.skipped as s}<div class="skip">{s.title} <span>· {s.reason}</span></div>{/each}
        </div>
      </div>
    {/if}
  {:else}
    <p class="muted">{t("horizon.hpackIntro")}</p>
    <div class="two">
      <Field label={t("export.packName")}><input bind:value={name} disabled={working} /></Field>
      <Field label={t("common.version")}><input bind:value={version} placeholder="1.0.0" disabled={working} /></Field>
    </div>
    <Field label={t("horizon.hpackDescription")}><input bind:value={description} disabled={working} /></Field>
    {#if working}<div class="done"><m3e-loading-indicator></m3e-loading-indicator><span class="muted">{t("export.building")}</span></div>{/if}
  {/if}
  {#snippet actions()}
    {#if result}
      <m3e-button variant="filled" onclick={onclose}>{t("common.done")}</m3e-button>
    {:else}
      <m3e-button variant="text" disabled={working} onclick={onclose}>{t("common.cancel")}</m3e-button>
      <m3e-button variant="filled" disabled={working} onclick={start}><m3e-icon variant="rounded" slot="icon" name="save"></m3e-icon>{t("export.export")}</m3e-button>
    {/if}
  {/snippet}
</Modal>

<style>
  p { margin: 0; }
  .muted { font-size: 13px; color: var(--md-sys-color-on-surface-variant); }
  .two { display: grid; grid-template-columns: 2fr 1fr; gap: 12px; }
  .done { display: flex; flex-direction: column; align-items: center; gap: 8px; padding: 8px; text-align: center; }
  .done m3e-icon { font-size: 40px; color: var(--md-sys-color-primary); }
  code { font-size: 12px; word-break: break-all; }
  .skipped { display: flex; gap: 12px; padding: 12px 16px; border-radius: 16px; background: var(--md-sys-color-surface-container-highest); font-size: 13px; }
  .skip span { color: var(--md-sys-color-on-surface-variant); }
</style>
