// The in-app inbox (the bell in the rail): live items derived from sharing and the app update, plus events
// recorded with `notify()`. Never system notifications. Pure logic is in inboxDerive.ts.
import { api, listen, type InboxCategory, type InboxFile } from "./api";
import { app } from "./state.svelte";
import { updater } from "./updates.svelte";
import { deriveLive, inboxItems, shouldRecord, unreadCount, type InboxItem, type TaskStart } from "./inboxDerive";

export const inbox = $state({
  file: { since: Date.now(), events: [], read: [], dismissed: [] } as InboxFile,
  loaded: false,
  /** The panel is open. */
  open: false,
  /** Since when sharing has had no relay (ms), while it has an identity. */
  offlineSince: null as number | null,
});

const input = () => ({
  sharing: app.sharing,
  appUpdate: updater.available && updater.mode === "auto" ? { version: updater.available.version, at: updater.available.date ? Date.parse(updater.available.date) || null : null } : null,
  offlineSince: inbox.offlineSince,
  now: app.now,
  file: inbox.file,
  muted: (app.settings?.inbox_muted ?? []) as InboxCategory[],
});

/** What the inbox shows now (call from a template or $derived so it stays live). */
export const inboxList = (): InboxItem[] => inboxItems(input());
export const inboxUnread = (): number => unreadCount(inboxList());

async function load() {
  try { inbox.file = await api.inboxGet(); inbox.loaded = true; } catch { /* the inbox is optional */ }
}

let pruneTimer: ReturnType<typeof setTimeout> | null = null;
/** Forget marks of live items that are gone (an offer accepted, a request answered), a little after sharing changed. */
function schedulePrune() {
  if (pruneTimer) clearTimeout(pruneTimer);
  pruneTimer = setTimeout(() => {
    pruneTimer = null;
    if (!app.sharing) return;
    const live = deriveLive({ ...input(), offlineSince: inbox.offlineSince }).map((i) => i.key);
    api.inboxPrune(live).catch(() => {});
  }, 2500);
}

let started = false;
/** Load the inbox and follow its changes (once, after the app's init). */
export function startInbox() {
  if (started) return;
  started = true;
  load();
  listen("inbox-changed", () => load());
  $effect.root(() => {
    $effect(() => {
      const s = app.sharing;
      // Offline: has an identity and no relay. The clock starts when that's first seen.
      if (s?.identity && s.connected === 0) inbox.offlineSince ??= Date.now();
      else inbox.offlineSince = null;
      if (s) schedulePrune();
    });
  });
}

export async function markRead(keys: string[]) {
  const fresh = keys.filter((k) => !inbox.file.read.includes(k));
  if (!fresh.length) return;
  inbox.file.read = [...inbox.file.read, ...fresh];
  try { await api.inboxMark(fresh); } catch { /* shown as read this session anyway */ }
}

export async function dismissItems(keys: string[]) {
  inbox.file.dismissed = [...inbox.file.dismissed, ...keys.filter((k) => !k.startsWith("event:"))];
  inbox.file.events = inbox.file.events.filter((e) => !keys.includes(`event:${e.id}`));
  try { await api.inboxDismiss(keys); } catch { load(); }
}

export async function clearInbox() {
  const keys = inboxList().filter((i) => !i.event).map((i) => i.key);
  try { await api.inboxClear(keys); await load(); } catch { load(); }
}

/** Where the person is now, to compare with where a task started. */
const here = () => ({ view: app.view as string, selected: app.selected });

/** Start timing a task that may end up in the inbox. */
export const startTask = (): TaskStart => ({ at: Date.now(), ...here() });

/** A task ended: record it in the inbox if it took over 20 s, the person left the view it started in,
 *  or (`background`) it failed where nobody was looking. `kind` + `params` become the sentence when shown. */
export function notify(task: TaskStart | null, kind: string, category: InboxCategory, params: Record<string, string | number>, opts: { failed?: boolean; background?: boolean } = {}) {
  if (!shouldRecord(task, Date.now(), here(), !!opts.failed, !!opts.background)) return;
  api.inboxAdd(kind, category, params).catch(() => {});
}
