<script lang="ts">
  // An instance's Sharing tab: share it with friends (Nostr + Blossom), push updates, choose what goes
  // along, see who has it; for a pack a friend shared, its updates. Export to .mrpack lives here too.
  import { onDestroy, onMount } from "svelte";
  import { SvelteSet } from "svelte/reactivity";
  import { api, listen, type Instance, type RecipientStatus, type ShareInfo, type ShareProgress } from "../../lib/api";
  import { app, refreshSharing, toast } from "../../lib/state.svelte";
  import { requestAction } from "../../lib/instanceActions";
  import { friendName, shareError } from "../../lib/shareActions.svelte";
  import { notify } from "../../lib/inbox.svelte";
  import { renderInstanceIcon } from "../../lib/iconRender";
  import { parseIcon } from "../../lib/icons";
  import { leaf, tick, toggle } from "../../lib/shareTree";
  import type { ShareEntry } from "../../lib/api";
  import { formatAgo, formatBytes, formatList, t } from "../../lib/i18n/index.svelte";
  import ShareChangesList from "../../components/ShareChangesList.svelte";
  import Modal from "../../components/Modal.svelte";
  import Prompt from "../../components/Prompt.svelte";

  let { instance }: { instance: Instance } = $props();
  let info = $state<ShareInfo | null>(null);
  let stage = $state<ShareProgress["stage"] | null>(null);
  const folders = new SvelteSet<string>();
  /** Folders opened in the "What goes" tree. */
  const opened = new SvelteSet<string>();
  function pick(path: string) {
    if (!info) return;
    const next = toggle(info.entries, folders, path);
    folders.clear();
    for (const p of next) folders.add(p);
  }
  let foldersFrom = "";

  async function load() {
    try {
      info = await api.shareInfo(instance.id);
      // The folder choice follows the share (or the defaults) until changed here.
      const key = info.owner ? `owner:${info.owner.folders.join("|")}` : "none";
      if (key !== foldersFrom) {
        foldersFrom = key;
        folders.clear();
        for (const f of info.owner?.folders ?? info.entries.filter((e) => e.default_on).map((e) => e.name)) folders.add(f);
      }
    } catch (e) { toast(String(e), true); }
  }
  const unlisten: (() => void)[] = [];
  onMount(() => {
    load();
    listen<ShareProgress>("share-progress", (p) => { if (p.instance === instance.id) stage = p.stage; }).then((u) => unlisten.push(u));
    listen("sharing-changed", () => { if (!pushing) load(); }).then((u) => unlisten.push(u));
  });
  onDestroy(() => unlisten.forEach((u) => u()));

  let me = $derived(app.sharing?.identity ?? null);
  let owner = $derived(info?.owner ?? null);
  let receiver = $derived(info?.receiver ?? null);
  let pushing = $state(false);
  const sameSet = (a: string[], b: Set<string>) => a.length === b.size && a.every((x) => b.has(x));
  let foldersChanged = $derived(!!owner && !sameSet(owner.folders, folders));
  let needsPush = $derived(!!owner && (owner.changed || foldersChanged));
  let recipients = $derived(owner?.recipients ?? []);
  let friends = $derived(app.sharing?.friends ?? []);

  const symbolPng = () => (parseIcon(instance.icon).type === "symbol" ? renderInstanceIcon(instance, 256) : Promise.resolve(null));

  async function push(to: string[]) {
    if (pushing) return;
    pushing = true; stage = null;
    try {
      const r = await api.sharePush(instance.id, to, [...folders], await symbolPng());
      info = r.info;
      foldersFrom = `owner:${r.info.owner?.folders.join("|") ?? ""}`;
      if (r.unsent.length) {
        const names = formatList(r.unsent.map(friendName));
        toast(t("sharing.tab.unsent", { names }), true);
        // A reminder to send it again later, wherever the person is by then.
        notify(null, "share-unsent", "packs", { name: instance.name, friends: names, instance: instance.id }, { failed: true, background: true });
      }
      else toast(t("sharing.tab.sent", { version: String(r.version) }));
      for (const s of r.skipped) toast(t("sharing.tab.skipped", { title: s.title, reason: s.reason }), true);
      refreshSharing();
    } catch (e) { toast(shareError(e, ""), true); }
    finally { pushing = false; stage = null; }
  }
  async function stop(pubkey: string | null) {
    try { info = await api.shareStop(instance.id, pubkey); if (!pubkey) foldersFrom = ""; load(); }
    catch (e) { toast(String(e), true); }
  }

  // ---------- picking friends ----------
  let picking = $state(false);
  const picked = new SvelteSet<string>();
  function openPicker() {
    picked.clear();
    picking = true;
  }
  let available = $derived(friends.filter((f) => !recipients.some((r) => r.pubkey === f.pubkey)));
  function sharePicked() {
    const to = [...picked];
    picking = false;
    if (to.length) push(to);
  }
  let stopping = $state<{ pubkey: string | null; name: string } | null>(null);

  const statusLabel = (s: RecipientStatus) => t(`sharing.status.${s}`);
  const statusIcon: Record<RecipientStatus, string> = { sent: "schedule_send", accepted: "check_circle", update_sent: "update", declined: "block" };
  const stageLabel = (s: ShareProgress["stage"] | null) => (s ? t(`sharing.stage.${s}`) : t("sharing.stage.building"));
  const ago = (secs: number) => formatAgo(new Date(secs * 1000));
  function openSettings() { app.settingsTab = "sharing"; app.view = "settings"; }
</script>

<div class="tab">
  {#if !info}
    <div class="center"><m3e-loading-indicator></m3e-loading-indicator></div>
  {:else if receiver}
    <!-- A pack a friend shared -->
    <div class="card hero">
      <span class="badge-icon"><m3e-icon variant="rounded" name="group" filled></m3e-icon></span>
      <div class="grow">
        <h3>{t("sharing.tab.sharedBy", { name: friendName(receiver.from_name) })}</h3>
        <p class="note">{t("sharing.tab.receivedVersion", { version: String(receiver.installed ?? receiver.version) })}</p>
      </div>
    </div>
    {#if receiver.status === "revoked"}
      <p class="callout"><m3e-icon variant="rounded" name="link_off"></m3e-icon><span>{t("sharing.tab.revoked", { name: friendName(receiver.from_name) })}</span></p>
    {:else if receiver.update !== "none"}
      <div class="card">
        <div class="head">
          <span class="pill">{t("sharing.tab.updateAvailable")}</span>
          <span class="note">{t("sharing.tab.newVersion", { version: String(receiver.version) })}</span>
        </div>
        {#if receiver.update === "quiet"}<p class="note">{t("sharing.tab.notAsking")}</p>{/if}
        {#if receiver.changes}<ShareChangesList changes={receiver.changes} />{/if}
        <div class="actions">
          <m3e-button variant="filled" disabled={app.running.includes(instance.id)} onclick={() => (app.shareUpdate = { id: instance.id, play: false, quickPlay: null })}>
            <m3e-icon variant="rounded" slot="icon" name="download"></m3e-icon>{t("sharing.tab.reviewUpdate")}
          </m3e-button>
        </div>
      </div>
    {:else}
      <p class="callout ok"><m3e-icon variant="rounded" name="check_circle"></m3e-icon><span>{t("sharing.tab.upToDate", { name: friendName(receiver.from_name) })}</span></p>
    {/if}
  {:else if !me}
    <div class="card hero">
      <span class="badge-icon"><m3e-icon variant="rounded" name="group_add"></m3e-icon></span>
      <div class="grow">
        <h3>{t("sharing.tab.setUpTitle")}</h3>
        <p class="note">{t("sharing.tab.setUpText")}</p>
      </div>
      <m3e-button variant="filled" onclick={() => (app.sharingSetup = true)}>{t("sharing.settings.setUp")}</m3e-button>
    </div>
  {:else}
    <!-- This person's instance -->
    <div class="card hero" class:attention={needsPush}>
      <span class="badge-icon"><m3e-icon variant="rounded" name={owner ? "cloud_done" : "share"} filled={!!owner}></m3e-icon></span>
      <div class="grow">
        {#if owner}
          <h3>{t("sharing.tab.shared", { version: String(owner.version) })}</h3>
          <p class="note">{t("sharing.tab.pushedAgo", { when: ago(owner.pushed_at) })}</p>
        {:else}
          <h3>{t("sharing.tab.notShared")}</h3>
          <p class="note">{t("sharing.tab.notSharedText")}</p>
        {/if}
      </div>
      {#if needsPush}<span class="pill">{t("sharing.tab.pushBadge")}</span>{/if}
    </div>

    {#if pushing}
      <div class="card working"><m3e-loading-indicator></m3e-loading-indicator><span>{stageLabel(stage)}</span></div>
    {/if}

    {#if owner && needsPush && !pushing}
      <div class="card">
        <h4>{t("sharing.tab.sinceLast")}</h4>
        {#if owner.changed && owner.changes}<ShareChangesList changes={owner.changes} receiving={false} />{/if}
        {#if foldersChanged}<p class="note">{t("sharing.tab.foldersChanged")}</p>{/if}
        <div class="actions">
          <m3e-button variant="filled" disabled={!recipients.some((r) => r.status !== "declined")} onclick={() => push([])}>
            <m3e-icon variant="rounded" slot="icon" name="cloud_upload"></m3e-icon>{t("sharing.tab.push")}
          </m3e-button>
        </div>
      </div>
    {/if}

    <div class="card">
      <div class="head">
        <h4>{t("sharing.tab.friends")}</h4>
        <m3e-button variant={owner ? "tonal" : "filled"} size="small" disabled={pushing} onclick={openPicker}>
          <m3e-icon variant="rounded" slot="icon" name="person_add"></m3e-icon>{owner ? t("sharing.tab.shareMore") : t("sharing.tab.share")}
        </m3e-button>
      </div>
      {#if recipients.length === 0}
        <p class="note">{t("sharing.tab.noRecipients")}</p>
      {:else}
        <ul class="people">
          {#each recipients as r (r.pubkey)}
            <li>
              <span class="avatar">{friendName(r.name).slice(0, 1).toUpperCase()}</span>
              <span class="who"><b>{friendName(r.name)}</b>
                <span class="status s-{r.status}"><m3e-icon variant="rounded" name={statusIcon[r.status]}></m3e-icon>{statusLabel(r.status)}
                  {#if r.status === "accepted" || r.status === "update_sent"}<span class="note"> · {t("sharing.tab.hasVersion", { version: String(r.accepted ?? "?") })}</span>{/if}</span>
              </span>
              {#if r.status === "declined"}
                <m3e-button variant="outlined" size="small" disabled={pushing} onclick={() => push([r.pubkey])}>{t("sharing.tab.retry")}</m3e-button>
              {:else if r.status === "sent"}
                <m3e-button variant="text" size="small" disabled={pushing} onclick={() => push([r.pubkey])}>{t("sharing.tab.sendAgain")}</m3e-button>
              {/if}
              <m3e-icon-button aria-label={t("sharing.tab.stopWith", { name: friendName(r.name) })} title={t("sharing.tab.stopWith", { name: friendName(r.name) })}
                               onclick={() => (stopping = { pubkey: r.pubkey, name: friendName(r.name) })}><m3e-icon variant="rounded" name="person_remove"></m3e-icon></m3e-icon-button>
            </li>
          {/each}
        </ul>
      {/if}
    </div>

    <div class="card">
      <h4>{t("sharing.tab.whatGoes")}</h4>
      <p class="note">{t("sharing.tab.whatGoesText")}</p>
      <div class="entries">
        {#each info.entries as e (e.name)}
          {@render entryRow(e, 0)}
        {:else}
          <p class="note">{t("sharing.tab.noEntries")}</p>
        {/each}
      </div>
      {#if !owner && friends.length === 0}
        <p class="note">{t("sharing.tab.noFriendsYet")} <button class="link" onclick={openSettings}>{t("sharing.tab.addFriends")}</button></p>
      {/if}
    </div>

    {#if owner}
      <div class="row-end">
        <m3e-button variant="text" onclick={() => (stopping = { pubkey: null, name: "" })}><m3e-icon variant="rounded" slot="icon" name="link_off"></m3e-icon>{t("sharing.tab.stopAll")}</m3e-button>
      </div>
    {/if}
  {/if}

  {#if info}
    <div class="card export">
      <div class="grow">
        <h4>{t("sharing.tab.exportTitle")}</h4>
        <p class="note">{instance.loader.kind === "horizon" ? t("sharing.tab.exportHpackText") : t("sharing.tab.exportText")}</p>
      </div>
      {#if instance.loader.kind === "horizon"}
        <m3e-button variant="outlined" onclick={() => requestAction(instance, "export-hpack")}><m3e-icon variant="rounded" slot="icon" name="save"></m3e-icon>{t("library.exportHpack")}</m3e-button>
      {:else}
        <m3e-button variant="outlined" onclick={() => requestAction(instance, "export-mrpack")}><m3e-icon variant="rounded" slot="icon" name="save"></m3e-icon>{t("library.exportMrpack")}</m3e-button>
      {/if}
    </div>
  {/if}
</div>

{#snippet entryRow(e: ShareEntry, depth: number)}
  {@const state = tick(e, folders)}
  {@const worlds = e.name === "saves"}
  {@const world = e.name.startsWith("saves/")}
  {@const kids = e.children ?? []}
  <div class="entry" class:worlds={worlds || world} style:padding-left="{10 + depth * 28}px">
    {#if kids.length}
      <m3e-icon-button class="twisty" aria-label={e.name} aria-expanded={opened.has(e.name)}
                       onclick={() => (opened.has(e.name) ? opened.delete(e.name) : opened.add(e.name))}>
        <m3e-icon variant="rounded" name={opened.has(e.name) ? "expand_more" : "chevron_right"}></m3e-icon>
      </m3e-icon-button>
    {:else}<span class="twisty-space"></span>{/if}
    <m3e-checkbox checked={state === "on"} indeterminate={state === "some"} aria-label={e.name} onchange={() => pick(e.name)}></m3e-checkbox>
    <button class="pick-name" onclick={() => pick(e.name)}>
      <m3e-icon variant="rounded" name={worlds || world ? "public" : e.folder ? "folder" : "description"}></m3e-icon>
      <span class="grow">{worlds ? t("sharing.tab.worlds") : e.folder ? `${leaf(e.name)}/` : leaf(e.name)}
        {#if worlds}<span class="sub">{t("sharing.tab.worldsHint")}</span>{/if}</span>
    </button>
    <span class="size">{e.folder ? t("sharing.tab.files", { count: e.files }) + " · " : ""}{formatBytes(e.size)}</span>
  </div>
  {#if kids.length && opened.has(e.name)}
    {#each kids as k (k.name)}{@render entryRow(k, depth + 1)}{/each}
  {/if}
{/snippet}

{#if picking}
  <Modal title={t("sharing.pick.title", { name: instance.name })} onclose={() => (picking = false)} onsubmit={sharePicked} width={480}>
    {#if friends.length === 0}
      <p class="note">{t("sharing.pick.noFriends")}</p>
    {:else if available.length === 0}
      <p class="note">{t("sharing.pick.everyone")}</p>
    {:else}
      <p class="note">{t("sharing.pick.text")}</p>
      <div class="pick">
        {#each available as f (f.pubkey)}
          <!-- svelte-ignore a11y_label_has_associated_control -->
          <label class="entry" class:disabled={!f.mutual}>
            <m3e-checkbox disabled={!f.mutual} checked={picked.has(f.pubkey)} onchange={() => (picked.has(f.pubkey) ? picked.delete(f.pubkey) : picked.add(f.pubkey))}></m3e-checkbox>
            <span class="avatar small">{friendName(f.username).slice(0, 1).toUpperCase()}</span>
            <span class="grow">{f.username ?? `${f.npub.slice(0, 16)}…`}{#if !f.mutual}<span class="sub">{t("sharing.settings.waiting")}</span>{/if}</span>
          </label>
        {/each}
      </div>
    {/if}
    <p class="note small">{t("sharing.pick.privacy")}</p>
    {#snippet actions()}
      <m3e-button variant="text" onclick={openSettings}>{t("sharing.tab.addFriends")}</m3e-button>
      <m3e-button variant="text" onclick={() => (picking = false)}>{t("common.cancel")}</m3e-button>
      <m3e-button variant="filled" disabled={picked.size === 0} onclick={sharePicked}><m3e-icon variant="rounded" slot="icon" name="send"></m3e-icon>{t("sharing.pick.share", { count: picked.size })}</m3e-button>
    {/snippet}
  </Modal>
{/if}
{#if stopping}
  {@const s = stopping}
  <Prompt icon="link_off" title={s.pubkey ? t("sharing.tab.stopWith", { name: s.name }) : t("sharing.tab.stopAllTitle")} onclose={() => (stopping = null)}>
    <p>{s.pubkey ? t("sharing.tab.stopWithText", { name: s.name }) : t("sharing.tab.stopAllText")}</p>
    {#snippet actions()}
      <m3e-button variant="text" onclick={() => (stopping = null)}>{t("common.cancel")}</m3e-button>
      <m3e-button variant="filled" onclick={() => { stopping = null; stop(s.pubkey); }}>{t("sharing.tab.stop")}</m3e-button>
    {/snippet}
  </Prompt>
{/if}

<style>
  .tab { display: flex; flex-direction: column; gap: 12px; overflow: auto; min-height: 0; padding-bottom: 8px; }
  .center { display: grid; place-items: center; padding: 32px; }
  .card { display: flex; flex-direction: column; gap: 12px; padding: 18px 20px; border-radius: 24px; background: var(--md-sys-color-surface-container); }
  .card.hero { flex-direction: row; align-items: center; gap: 16px; flex-wrap: wrap; }
  .card.hero.attention { background: var(--md-sys-color-tertiary-container); color: var(--md-sys-color-on-tertiary-container); }
  .card.export { flex-direction: row; align-items: center; flex-wrap: wrap; background: var(--md-sys-color-surface-container-low); }
  .card.working { flex-direction: row; align-items: center; font-size: 14px; }
  .badge-icon { width: 52px; height: 52px; border-radius: 18px; display: grid; place-items: center; flex: none; --m3e-icon-size: 28px;
    background: var(--md-sys-color-primary-container); color: var(--md-sys-color-on-primary-container); }
  .grow { flex: 1; min-width: 0; }
  h3 { margin: 0 0 2px; font-size: 18px; font-weight: 500; }
  h4 { margin: 0; font-size: 15px; font-weight: 600; }
  .note { margin: 0; font-size: 13px; line-height: 1.45; color: var(--md-sys-color-on-surface-variant); }
  .attention .note { color: inherit; opacity: .85; }
  .small { font-size: 12px; }
  .head { display: flex; align-items: center; gap: 10px; flex-wrap: wrap; justify-content: space-between; }
  .pill { font-size: 12px; font-weight: 600; padding: 4px 10px; border-radius: 10px; white-space: nowrap;
    background: var(--md-sys-color-tertiary); color: var(--md-sys-color-on-tertiary); }
  .actions, .row-end { display: flex; gap: 8px; justify-content: flex-end; flex-wrap: wrap; }
  .callout { margin: 0; display: flex; gap: 10px; align-items: flex-start; padding: 14px 16px; border-radius: 20px; font-size: 14px; line-height: 1.45;
    background: var(--md-sys-color-surface-container); --m3e-icon-size: 20px; }
  .callout m3e-icon { flex: none; color: var(--md-sys-color-on-surface-variant); }
  .callout.ok m3e-icon { color: var(--md-sys-color-primary); }
  .people { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 4px; }
  .people li { display: flex; align-items: center; gap: 12px; padding: 6px 4px 6px 6px; border-radius: 18px; }
  .people li:hover { background: var(--md-sys-color-surface-container-high); }
  .avatar { width: 40px; height: 40px; border-radius: 14px; display: grid; place-items: center; font-weight: 600; flex: none;
    background: var(--md-sys-color-secondary-container); color: var(--md-sys-color-on-secondary-container); }
  .avatar.small { width: 32px; height: 32px; border-radius: 11px; font-size: 13px; }
  .who { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 2px; font-size: 14px; }
  .who b { font-weight: 500; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .status { display: inline-flex; align-items: center; gap: 4px; font-size: 12px; color: var(--md-sys-color-on-surface-variant); --m3e-icon-size: 16px; }
  .s-accepted { color: var(--md-sys-color-primary); }
  .s-update_sent { color: var(--md-sys-color-tertiary); }
  .s-declined { color: var(--md-sys-color-error); }
  .entries, .pick { display: flex; flex-direction: column; gap: 2px; }
  .entry { display: flex; align-items: center; gap: 6px; padding: 2px 10px; border-radius: 14px; font-size: 14px; min-height: 44px; --m3e-icon-size: 20px; }
  .twisty, .twisty-space { flex: none; width: 36px; }
  .twisty { --m3e-icon-button-small-container-size: 36px; }
  .pick-name { all: unset; flex: 1; min-width: 0; display: flex; align-items: center; gap: 10px; cursor: pointer; padding: 6px 0; }
  .pick-name:focus-visible { outline: 2px solid var(--md-sys-color-primary); outline-offset: 2px; border-radius: 8px; }
  .entry:hover { background: var(--md-sys-color-surface-container-high); }
  .entry.disabled { opacity: .6; cursor: default; }
  .entry m3e-checkbox { flex: none; }
  .entry m3e-icon { color: var(--md-sys-color-on-surface-variant); flex: none; }
  .entry.worlds m3e-icon { color: var(--md-sys-color-tertiary); }
  .sub { display: block; font-size: 12px; color: var(--md-sys-color-on-surface-variant); line-height: 1.4; }
  .size { font-size: 12px; color: var(--md-sys-color-on-surface-variant); white-space: nowrap; }
  .link { font: inherit; color: var(--md-sys-color-primary); background: none; border: 0; padding: 0; cursor: pointer; font-weight: 600; }
</style>
