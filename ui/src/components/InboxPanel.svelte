<script lang="ts">
  // The inbox, opened from the bell in the rail: packs friends shared, friend requests, updates and what finished
  // or failed while the person was elsewhere. In-app only: Perfect Launcher never sends system notifications.
  import { app } from "../lib/state.svelte";
  import { formatAgo, t } from "../lib/i18n/index.svelte";
  import { clearInbox, dismissItems, inbox, inboxList, markRead } from "../lib/inbox.svelte";
  import { byDay, type InboxAction, type InboxItem } from "../lib/inboxDerive";
  import { acceptRequest, acceptShare, declineShare, friendName, ignoreRequest, shareBusy } from "../lib/shareActions.svelte";
  import { updateAndRestart, updater } from "../lib/updates.svelte";
  import { focusFirst } from "../lib/dialogKeys";
  import type { InboxCategory } from "../lib/api";

  const items = $derived(inboxList());
  const days = $derived(byDay(items, app.now));
  const close = () => (inbox.open = false);

  // What's on screen counts as read after a moment.
  $effect(() => {
    const unread = items.filter((i) => !i.read).map((i) => i.key);
    if (!unread.length) return;
    const timer = setTimeout(() => markRead(unread), 1500);
    return () => clearTimeout(timer);
  });

  const ICONS: Record<InboxCategory, string> = { friends: "group", packs: "inventory_2", downloads: "download_done", updates: "system_update", problems: "error" };

  function sentence(i: InboxItem): string {
    const p = (k: string) => String(i.params[k] ?? "");
    const friend = friendName(p("friend"));
    switch (i.kind) {
      case "offer": return t("inbox.offer", { friend, name: p("name") });
      case "share-update": return t("inbox.shareUpdate", { friend, name: p("name") });
      case "revoked": return t("inbox.revoked", { friend, name: p("name") });
      case "mutual": return t("inbox.mutual", { friend });
      case "request": return t("inbox.request", { friend });
      case "app-update": return t("inbox.appUpdate", { version: p("version") });
      case "offline": return t("inbox.offline");
      case "pack-installed": return t("inbox.packInstalled", { name: p("name") });
      case "pack-failed": return t("inbox.packFailed", { name: p("name"), error: p("error") });
      case "share-accepted": return t("inbox.shareAccepted", { name: p("name"), friend });
      case "share-accept-failed": return t("inbox.shareAcceptFailed", { name: p("name"), friend, error: p("error") });
      case "share-updated": return t("inbox.shareUpdated", { name: p("name") });
      case "share-update-failed": return t("inbox.shareUpdateFailed", { name: p("name"), error: p("error") });
      case "native-built": return t("inbox.nativeBuilt", { name: p("name") });
      case "native-failed": return t("inbox.nativeFailed", { name: p("name"), error: p("error") });
      case "retargeted": return t("inbox.retargeted", { name: p("name"), target: p("target") });
      case "retarget-failed": return t("inbox.retargetFailed", { name: p("name"), error: p("error") });
      case "java-downloaded": return t("inbox.javaDownloaded", { major: p("major") });
      case "java-failed": return t("inbox.javaFailed", { major: p("major"), error: p("error") });
      case "share-unsent": return t("inbox.shareUnsent", { name: p("name"), friends: p("friends") });
      case "app-update-failed": return t("inbox.appUpdateFailed", { error: p("error") });
      default: return t("inbox.unknown");
    }
  }

  const label = (a: InboxAction): string => ({
    accept: t("inbox.accept"), decline: t("inbox.decline"), add: t("inbox.add"), ignore: t("inbox.ignore"), update: t("inbox.update"),
    open: t("inbox.openItem"), "install-update": t("inbox.installUpdate"), "sharing-settings": t("inbox.sharingSettings"),
  })[a];

  const incoming = (i: InboxItem) => app.sharing?.incoming.find((x) => x.share_id === i.share?.share_id && x.from === i.share?.from) ?? null;
  const request = (i: InboxItem) => app.sharing?.requests.find((r) => r.pubkey === i.pubkey) ?? null;
  const working = (i: InboxItem) => (i.share ? !!shareBusy[i.share.share_id] : false) || (i.kind === "app-update" && updater.phase !== "idle");

  function run(i: InboxItem, a: InboxAction) {
    markRead([i.key]);
    const inc = incoming(i), req = request(i);
    switch (a) {
      case "accept": if (inc) acceptShare(inc); break;
      case "decline": if (inc) declineShare(inc); break;
      case "add": if (req) acceptRequest(req); break;
      case "ignore": if (req) ignoreRequest(req); break;
      case "update": if (i.instance) { app.shareUpdate = { id: i.instance, play: false, quickPlay: null }; close(); } break;
      case "open": if (i.instance && app.instances.some((x) => x.id === i.instance)) { app.view = "library"; app.selected = i.instance; close(); } break;
      case "install-update": updateAndRestart(); break;
      case "sharing-settings": app.view = "settings"; app.settingsTab = "sharing"; close(); break;
    }
  }

  function openSettings() { app.view = "settings"; app.settingsTab = "general"; close(); }

  let panel: HTMLElement;
  function outside(e: PointerEvent) {
    const target = e.target as Element | null;
    if (!target || panel.contains(target) || target.closest("[data-inbox-bell]")) return;
    // Dialogs opened from the inbox (or over it) take their own clicks.
    if (target.closest("[role=dialog]")) return;
    close();
  }
</script>

<svelte:window onkeydown={(e) => { if (e.key === "Escape" && !document.querySelector("[aria-modal=true]")) { e.stopPropagation(); close(); } }} onpointerdown={outside} />

<div class="panel" role="dialog" aria-label={t("inbox.title")} bind:this={panel} use:focusFirst>
  <header>
    <h2>{t("inbox.title")}</h2>
    <m3e-icon-button aria-label={t("inbox.markAllRead")} title={t("inbox.markAllRead")} disabled={!items.some((i) => !i.read)} onclick={() => markRead(items.map((i) => i.key))}>
      <m3e-icon variant="rounded" name="done_all"></m3e-icon></m3e-icon-button>
    <m3e-icon-button aria-label={t("inbox.clearAll")} title={t("inbox.clearAll")} disabled={!items.length} onclick={clearInbox}>
      <m3e-icon variant="rounded" name="clear_all"></m3e-icon></m3e-icon-button>
    <m3e-icon-button aria-label={t("inbox.settings")} title={t("inbox.settings")} onclick={openSettings}>
      <m3e-icon variant="rounded" name="settings"></m3e-icon></m3e-icon-button>
  </header>
  <div class="list">
    {#if !items.length}
      <div class="empty">
        <m3e-icon variant="rounded" name="notifications"></m3e-icon>
        <b>{t("inbox.empty")}</b>
        <span>{t("inbox.emptyHint")}</span>
      </div>
    {/if}
    {#each [{ title: t("inbox.today"), list: days.today }, { title: t("inbox.earlier"), list: days.earlier }] as day}
      {#if day.list.length}
        <h3>{day.title}</h3>
        <ul>
          {#each day.list as i (i.key)}
            <li class:unread={!i.read}>
              <span class="icon {i.category}"><m3e-icon variant="rounded" name={ICONS[i.category]}></m3e-icon></span>
              <div class="main">
                <span class="text">{sentence(i)}</span>
                <span class="when">{formatAgo(i.at, app.now)}</span>
                {#if i.actions.length}
                  <div class="actions">
                    {#if working(i)}
                      <m3e-loading-indicator class="small"></m3e-loading-indicator>
                    {:else}
                      {#each i.actions as a, n}
                        <m3e-button variant={n === 0 ? "tonal" : "text"} size="small" onclick={() => run(i, a)}>{label(a)}</m3e-button>
                      {/each}
                    {/if}
                  </div>
                {/if}
              </div>
              <m3e-icon-button class="dismiss" aria-label={t("inbox.dismiss")} title={t("inbox.dismiss")} onclick={() => dismissItems([i.key])}>
                <m3e-icon variant="rounded" name="close"></m3e-icon></m3e-icon-button>
            </li>
          {/each}
        </ul>
      {/if}
    {/each}
  </div>
</div>

<style>
  .panel {
    position: fixed; left: 92px; bottom: 16px; z-index: 9; width: min(400px, calc(100vw - 112px)); max-height: min(620px, calc(100vh - 48px));
    display: flex; flex-direction: column; border-radius: 24px; overflow: hidden;
    background: var(--md-sys-color-surface-container-high); color: var(--md-sys-color-on-surface);
    box-shadow: 0 8px 32px rgb(0 0 0 / .28);
    animation: rise 300ms cubic-bezier(.2, 1.3, .4, 1); transform-origin: bottom left;
  }
  header { display: flex; align-items: center; gap: 2px; padding: 14px 10px 6px 20px; }
  h2 { flex: 1; margin: 0; font-size: 20px; font-weight: 500; }
  .list { overflow: auto; padding: 0 10px 12px; }
  h3 { margin: 10px 10px 6px; font-size: 13px; font-weight: 600; color: var(--md-sys-color-on-surface-variant); }
  ul { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 4px; }
  li { display: flex; gap: 12px; align-items: flex-start; padding: 10px 4px 10px 10px; border-radius: 18px; }
  li.unread { background: color-mix(in srgb, var(--md-sys-color-primary-container) 45%, transparent); }
  .icon { flex: none; width: 36px; height: 36px; border-radius: 12px; display: grid; place-items: center; --m3e-icon-size: 20px;
    background: var(--md-sys-color-secondary-container); color: var(--md-sys-color-on-secondary-container); }
  .icon.problems { background: var(--md-sys-color-error-container); color: var(--md-sys-color-on-error-container); }
  .icon.friends { background: var(--md-sys-color-tertiary-container); color: var(--md-sys-color-on-tertiary-container); }
  .main { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 2px; }
  .text { font-size: 14px; line-height: 1.4; overflow-wrap: anywhere; }
  .when { font-size: 12px; color: var(--md-sys-color-on-surface-variant); }
  .actions { display: flex; flex-wrap: wrap; gap: 4px; margin: 4px 0 0 -8px; align-items: center; }
  .dismiss { flex: none; --m3e-icon-button-small-container-size: 32px; opacity: .7; }
  .empty { display: flex; flex-direction: column; align-items: center; gap: 6px; padding: 32px 20px 28px; text-align: center; color: var(--md-sys-color-on-surface-variant); --m3e-icon-size: 36px; }
  .empty b { color: var(--md-sys-color-on-surface); font-weight: 500; font-size: 16px; }
  .empty span { font-size: 13px; }
  m3e-loading-indicator.small { width: 28px; height: 28px; }
  @keyframes rise { from { opacity: 0; transform: translateY(12px) scale(.96); } }
</style>
