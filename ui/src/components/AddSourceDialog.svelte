<script lang="ts">
  // Add a custom source: a git repository on any host (or a plain HTTPS folder) in the
  // Modrinth-shaped format described in SOURCES.md. Reading it checks it.
  import { api, openUrl, type HostKind } from "../lib/api";
  import { t } from "../lib/i18n/index.svelte";
  import { toast } from "../lib/state.svelte";
  import { loadSources, ON_PALETTE, PALETTE, sources } from "../lib/sources.svelte";
  import Field from "./Field.svelte";
  import Modal from "./Modal.svelte";

  let { onclose }: { onclose: () => void } = $props();
  let url = $state(""), gitRef = $state(""), host = $state<"" | HostKind>(""), name = $state(""), key = $state("");
  let color = $state<string | null>(null);
  let more = $state(false);
  let busy = $state(false);
  let error = $state<string | null>(null);
  const used = $derived(new Set(sources.list.map((s) => s.color)));

  async function add() {
    if (!url.trim() || busy) return;
    busy = true; error = null;
    try {
      const s = await api.addSource(url.trim(), gitRef.trim() || null, host || null, name.trim() || null, color, key.trim() || null);
      await loadSources();
      toast(t("sources.add.added", { name: s.name }));
      onclose();
    } catch (e) { error = String(e); }
    finally { busy = false; }
  }
</script>

<Modal title={t("sources.add.title")} {onclose} onsubmit={add} {busy} width={560}>
  <p class="note">{t("sources.add.intro")}
    <button class="link" onclick={() => openUrl("https://github.com/LazerThings/perfect-launcher/blob/main/SOURCES.md")}>{t("sources.add.howTo")}</button></p>
  <Field label={t("sources.add.url")} hint={t("sources.add.urlHint")}>
    <input bind:value={url} placeholder="https://github.com/owner/repository" autocomplete="off" spellcheck="false" />
  </Field>
  <Field label={t("sources.add.apiKey")} hint={t("sources.add.apiKeyHint")}>
    <input type="password" bind:value={key} autocomplete="off" />
  </Field>
  <button class="more" onclick={() => (more = !more)}><m3e-icon variant="rounded" name={more ? "expand_less" : "expand_more"}></m3e-icon>{t("sources.add.moreOptions")}</button>
  {#if more}
    <div class="two">
      <Field label={t("sources.add.branch")} hint={t("sources.add.branchHint")}><input bind:value={gitRef} placeholder="main" spellcheck="false" /></Field>
      <Field label={t("sources.add.host")}>
        <select bind:value={host}>
          <option value="">{t("sources.add.hostAuto")}</option>
          <option value="github">GitHub</option>
          <option value="gitlab">GitLab</option>
          <option value="gitea">Gitea / Forgejo</option>
          <option value="plain">{t("sources.add.hostPlain")}</option>
        </select>
      </Field>
    </div>
    <Field label={t("sources.add.name")} hint={t("sources.add.nameHint")}><input bind:value={name} /></Field>
    <div class="palette" role="radiogroup" aria-label={t("sources.add.color")}>
      {#each Object.entries(PALETTE) as [n, hex] (n)}
        <button class="sw" class:on={color === n} class:used={used.has(n)} style:background={hex} title={n} aria-label={n} role="radio" aria-checked={color === n}
                onclick={() => (color = color === n ? null : n)}>{#if color === n}<m3e-icon variant="rounded" name="check" style:color={ON_PALETTE}></m3e-icon>{/if}</button>
      {/each}
    </div>
  {/if}
  {#if error}<div class="error">{error}</div>{/if}
  {#snippet actions()}
    <m3e-button variant="text" disabled={busy} onclick={onclose}>{t("common.cancel")}</m3e-button>
    <m3e-button variant="filled" disabled={busy || !url.trim()} onclick={add}>{busy ? t("sources.add.reading") : t("common.add")}</m3e-button>
  {/snippet}
</Modal>

<style>
  .note { margin: 0; color: var(--md-sys-color-on-surface-variant); }
  .link { font: inherit; color: var(--md-sys-color-primary); background: none; border: 0; padding: 0; cursor: pointer; text-decoration: underline; }
  .more { display: flex; align-items: center; gap: 4px; font: inherit; font-weight: 600; background: none; border: 0; padding: 0; cursor: pointer; color: var(--md-sys-color-primary); align-self: flex-start; }
  .two { display: grid; grid-template-columns: 1fr 1fr; gap: 12px; }
  .palette { display: grid; grid-template-columns: repeat(auto-fill, 30px); gap: 8px; }
  .sw { width: 30px; height: 30px; border-radius: 10px; border: 0; cursor: pointer; display: grid; place-items: center; padding: 0; transition: border-radius 300ms; }
  .sw.used { opacity: .55; }
  .sw.on { border-radius: 50%; opacity: 1; }
  .error { padding: 10px 14px; border-radius: 14px; font-size: 13px; background: var(--md-sys-color-error-container); color: var(--md-sys-color-on-error-container); user-select: text; }
</style>
