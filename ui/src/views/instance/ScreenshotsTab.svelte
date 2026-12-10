<script lang="ts">
  import { showInFiles, movedToTrash, trashName } from "../../lib/platform";
  import { api, assetUrl, openPath, revealPath, type Instance, type Screenshot } from "../../lib/api";
  import { toast } from "../../lib/state.svelte";
  import Modal from "../../components/Modal.svelte";
  import { formatDateTime, t } from "../../lib/i18n/index.svelte";

  let { instance }: { instance: Instance } = $props();
  let shots = $state<Screenshot[]>([]);
  let loaded = $state(false);
  async function load() {
    const id = instance.id;
    try { const s = await api.listScreenshots(id); if (id === instance.id) shots = s; } catch (e) { toast(String(e), true); }
    loaded = true;
  }
  $effect(() => { instance.id; load(); });

  const date = (ms: number) => formatDateTime(ms);
  const revealLabel = $derived(showInFiles());

  // One shared "…" menu; the screenshot that opened it is remembered here.
  let menuShot = $state<Screenshot | null>(null);
  let viewing = $state<number | null>(null);
  let current = $derived(viewing === null ? null : shots[viewing] ?? null);
  let confirmDelete = $state<Screenshot | null>(null);
  let deleting = $state(false);

  async function open(s: Screenshot) { try { await openPath(s.path); } catch (e) { toast(String(e), true); } }
  async function reveal(s: Screenshot) { try { await revealPath(s.path); } catch (e) { toast(String(e), true); } }
  async function copy(s: Screenshot) {
    try {
      // Hand ClipboardItem a promise so the write still counts as part of the click.
      const blob = api.screenshotBytes(instance.id, s.name).then((b) => new Blob([b], { type: "image/png" }));
      await navigator.clipboard.write([new ClipboardItem({ "image/png": blob })]);
      toast(t("screenshots.imageCopied"));
    } catch (e) { toast(t("screenshots.copyFailed", { error: String(e) }), true); }
  }
  async function remove(s: Screenshot) {
    deleting = true;
    try {
      await api.deleteScreenshot(instance.id, s.name);
      const i = shots.findIndex((x) => x.name === s.name);
      shots = shots.filter((x) => x.name !== s.name);
      if (viewing !== null) viewing = shots.length === 0 ? null : Math.min(i, shots.length - 1);
      toast(`${movedToTrash()}: ${s.name}`);
    } catch (e) { toast(String(e), true); }
    deleting = false; confirmDelete = null;
  }
  function step(by: number) {
    if (viewing === null || shots.length === 0) return;
    viewing = (viewing + by + shots.length) % shots.length;
  }
  function onkey(e: KeyboardEvent) {
    if (viewing === null || confirmDelete) return;
    if (e.key === "ArrowLeft") { step(-1); e.preventDefault(); }
    else if (e.key === "ArrowRight") { step(1); e.preventDefault(); }
    else if (e.key === "Escape") viewing = null;
  }
</script>

<svelte:window onkeydown={onkey} />

<div class="scroll">
  {#if loaded && shots.length === 0}
    <div class="nolog">{t("screenshots.empty", { key: "F2" })}</div>
  {/if}
  <div class="grid">
    {#each shots as s, i (s.name)}
      <div class="shot">
        <button class="thumb" onclick={() => (viewing = i)} aria-label={t("screenshots.viewName", { name: s.name })}>
          <img src={assetUrl(s.path)} alt={s.name} loading="lazy" />
        </button>
        <div class="meta">
          <span class="date">{date(s.modified)}</span>
          <m3e-icon-button aria-label={t("screenshots.moreFor", { name: s.name })} onclick={() => (menuShot = s)}>
            <m3e-menu-trigger for="shot-menu"><m3e-icon variant="rounded" name="more_horiz"></m3e-icon></m3e-menu-trigger>
          </m3e-icon-button>
        </div>
      </div>
    {/each}
  </div>
</div>

<m3e-menu id="shot-menu">
  {#if menuShot}
    {@const s = menuShot}
    <m3e-menu-item onclick={() => open(s)}><m3e-icon variant="rounded" slot="icon" name="open_in_new"></m3e-icon>{t("common.open")}</m3e-menu-item>
    <m3e-menu-item onclick={() => reveal(s)}><m3e-icon variant="rounded" slot="icon" name="folder_open"></m3e-icon>{revealLabel}</m3e-menu-item>
    <m3e-menu-item onclick={() => copy(s)}><m3e-icon variant="rounded" slot="icon" name="content_copy"></m3e-icon>{t("screenshots.copyImage")}</m3e-menu-item>
    <m3e-divider></m3e-divider>
    <m3e-menu-item onclick={() => (confirmDelete = s)}><m3e-icon variant="rounded" slot="icon" name="delete"></m3e-icon>{t("common.delete")}</m3e-menu-item>
  {/if}
</m3e-menu>

{#if current && viewing !== null}
  {@const s = current}
  <div class="scrim" onclick={() => (viewing = null)} role="presentation"></div>
  <div class="viewer" role="dialog" aria-modal="true" aria-label={s.name}>
    <div class="vbar">
      <div class="vtitle"><div>{date(s.modified)}</div><div class="vsub">{s.name} · {t("screenshots.position", { n: viewing + 1, total: shots.length })}</div></div>
      <m3e-icon-button aria-label={t("common.open")} title={t("common.open")} onclick={() => open(s)}><m3e-icon variant="rounded" name="open_in_new"></m3e-icon></m3e-icon-button>
      <m3e-icon-button aria-label={revealLabel} title={revealLabel} onclick={() => reveal(s)}><m3e-icon variant="rounded" name="folder_open"></m3e-icon></m3e-icon-button>
      <m3e-icon-button aria-label={t("screenshots.copyImage")} title={t("screenshots.copyImage")} onclick={() => copy(s)}><m3e-icon variant="rounded" name="content_copy"></m3e-icon></m3e-icon-button>
      <m3e-icon-button aria-label={t("common.delete")} title={t("common.delete")} onclick={() => (confirmDelete = s)}><m3e-icon variant="rounded" name="delete"></m3e-icon></m3e-icon-button>
      <m3e-icon-button aria-label={t("common.close")} title={t("common.close")} onclick={() => (viewing = null)}><m3e-icon variant="rounded" name="close"></m3e-icon></m3e-icon-button>
    </div>
    <div class="stage">
      <m3e-icon-button class="nav" aria-label={t("screenshots.previous")} title={t("screenshots.previousKey", { key: "←" })} disabled={shots.length < 2} onclick={() => step(-1)}><m3e-icon variant="rounded" name="chevron_left"></m3e-icon></m3e-icon-button>
      {#key s.name}<img src={assetUrl(s.path)} alt={s.name} />{/key}
      <m3e-icon-button class="nav" aria-label={t("screenshots.next")} title={t("screenshots.nextKey", { key: "→" })} disabled={shots.length < 2} onclick={() => step(1)}><m3e-icon variant="rounded" name="chevron_right"></m3e-icon></m3e-icon-button>
    </div>
  </div>
{/if}

{#if confirmDelete}
  {@const s = confirmDelete}
  <Modal title={t("screenshots.deleteTitle")} onclose={() => !deleting && (confirmDelete = null)} busy={deleting} onsubmit={() => remove(s)}>
    <p class="text">{t("screenshots.deleteText", { name: s.name, trash: trashName() })}</p>
    {#snippet actions()}
      <m3e-button variant="text" disabled={deleting} onclick={() => (confirmDelete = null)}>{t("common.cancel")}</m3e-button>
      <m3e-button variant="filled" disabled={deleting} onclick={() => remove(s)}>{t("common.delete")}</m3e-button>
    {/snippet}
  </Modal>
{/if}

<style>
  .scroll { flex: 1; overflow: auto; }
  .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(200px, 1fr)); gap: 12px; }
  .shot { border-radius: 20px; overflow: hidden; background: var(--md-sys-color-surface-container); }
  .thumb { display: block; width: 100%; aspect-ratio: 16 / 9; border: 0; padding: 0; cursor: zoom-in; background: var(--md-sys-color-surface-container-highest); }
  .thumb img { width: 100%; height: 100%; object-fit: cover; display: block; transition: transform 300ms cubic-bezier(.2, 1.2, .4, 1); }
  .thumb:hover img { transform: scale(1.04); }
  .meta { display: flex; align-items: center; gap: 4px; padding: 2px 4px 2px 14px; }
  .date { flex: 1; font-size: 12px; color: var(--md-sys-color-on-surface-variant); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .scrim { position: fixed; inset: 0; background: rgb(0 0 0 / .7); z-index: 10; animation: fade 200ms; }
  .viewer {
    position: fixed; z-index: 11; inset: 32px; display: flex; flex-direction: column; gap: 8px; padding: 12px 16px 16px;
    border-radius: 28px; background: var(--md-sys-color-surface-container-high); color: var(--md-sys-color-on-surface);
    animation: rise 350ms cubic-bezier(.2, 1.3, .4, 1);
  }
  .vbar { display: flex; align-items: center; gap: 4px; }
  .vtitle { flex: 1; min-width: 0; font-size: 15px; }
  .vsub { font-size: 12px; color: var(--md-sys-color-on-surface-variant); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .stage { flex: 1; min-height: 0; display: flex; align-items: center; gap: 8px; }
  .stage img { flex: 1; min-width: 0; height: 100%; object-fit: contain; border-radius: 16px; animation: fade 200ms; }
  .text { margin: 0; word-break: break-all; }
  @keyframes fade { from { opacity: 0; } }
  @keyframes rise { from { opacity: 0; transform: scale(.97); } }
</style>
