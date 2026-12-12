// The inbox's items, as a pure function of live state and the stored inbox file (no Svelte, no API),
// so it's unit-tested. Live items come from sharing (offers, updates, revoked packs, friend requests,
// friends who added us back, being offline) and the app update; stored ones are events the UI recorded.
// Keys carry versions ("offer:<share>:<from>:<version>"), so a newer version shows up again after
// the older one was read or dismissed.
import type { InboxCategory, InboxEvent, InboxFile, SharingOverview } from "./api";

/** What an item's buttons do (the panel runs them). */
export type InboxAction = "accept" | "decline" | "add" | "ignore" | "update" | "open" | "install-update" | "sharing-settings";

export interface InboxItem {
  key: string;
  category: InboxCategory;
  /** Which sentence: "offer", "share-update", "revoked", "mutual", "request", "app-update", "offline", or an event's kind. */
  kind: string;
  params: Record<string, string | number>;
  /** Unix ms. */
  at: number;
  read: boolean;
  actions: InboxAction[];
  /** What the actions work on. */
  share?: { share_id: string; from: string; instance: string | null };
  pubkey?: string;
  instance?: string;
  /** A stored event (dismissing removes it) rather than live state. */
  event: boolean;
}

export interface DeriveInput {
  sharing: SharingOverview | null;
  /** An app update ready to install, with when it was published (Unix ms, or null). */
  appUpdate: { version: string; at: number | null } | null;
  /** Since when sharing has been offline (Unix ms), or null while connected. */
  offlineSince: number | null;
  now: number;
  file: InboxFile;
  muted: InboxCategory[];
}

/** Sharing offline for longer than this shows up. */
export const OFFLINE_AFTER_MS = 2 * 60_000;
/** A task that took longer than this is recorded when it ends. */
export const LONG_TASK_MS = 20_000;

const short = (npub: string) => (npub.length > 24 ? `${npub.slice(0, 12)}…${npub.slice(-6)}` : npub);

/** Every live item (muted or dismissed ones included), unread state left false. */
export function deriveLive(input: Pick<DeriveInput, "sharing" | "appUpdate" | "offlineSince" | "now">): InboxItem[] {
  const { sharing, appUpdate, offlineSince, now } = input;
  const out: InboxItem[] = [];
  const base = { read: false, event: false };
  for (const i of sharing?.incoming ?? []) {
    const share = { share_id: i.share_id, from: i.from, instance: i.instance };
    const params = { friend: i.from_name, name: i.name, version: String(i.version) };
    if (i.status === "pending") {
      out.push({ ...base, key: `offer:${i.share_id}:${i.from}:${i.version}`, category: "packs", kind: "offer", params, at: i.received_at * 1000, actions: ["accept", "decline"], share });
    } else if (i.status === "accepted" && i.update === "ask" && i.instance) {
      out.push({ ...base, key: `update:${i.share_id}:${i.version}`, category: "packs", kind: "share-update", params, at: i.received_at * 1000, actions: ["update"], share, instance: i.instance });
    } else if (i.status === "revoked" && i.instance) {
      out.push({ ...base, key: `revoked:${i.share_id}`, category: "packs", kind: "revoked", params, at: (i.revoked_at ?? i.received_at) * 1000, actions: ["open"], share, instance: i.instance });
    }
  }
  for (const f of sharing?.friends ?? []) {
    if (f.mutual && f.mutual_at) {
      out.push({ ...base, key: `mutual:${f.pubkey}`, category: "friends", kind: "mutual", params: { friend: f.username || short(f.npub) }, at: f.mutual_at * 1000, actions: [], pubkey: f.pubkey });
    }
  }
  for (const r of sharing?.requests ?? []) {
    out.push({ ...base, key: `request:${r.pubkey}`, category: "friends", kind: "request", params: { friend: r.username || short(r.npub) }, at: r.at * 1000, actions: ["add", "ignore"], pubkey: r.pubkey });
  }
  if (appUpdate) {
    out.push({ ...base, key: `app-update:${appUpdate.version}`, category: "updates", kind: "app-update", params: { version: appUpdate.version }, at: appUpdate.at ?? now, actions: ["install-update"] });
  }
  if (sharing?.identity && offlineSince !== null && now - offlineSince > OFFLINE_AFTER_MS) {
    out.push({ ...base, key: `offline:${offlineSince}`, category: "problems", kind: "offline", params: {}, at: offlineSince, actions: ["sharing-settings"] });
  }
  return out;
}

const eventItem = (e: InboxEvent): InboxItem => ({
  key: `event:${e.id}`, category: e.category, kind: e.kind, params: e.params, at: e.at, read: false, event: true,
  actions: typeof e.params.instance === "string" && e.params.instance ? ["open"] : [], instance: typeof e.params.instance === "string" ? e.params.instance : undefined,
});

/** What the inbox shows: live items and stored events, minus muted categories and dismissed items, newest first.
 *  Live items from before the inbox existed count as read. */
export function inboxItems(input: DeriveInput): InboxItem[] {
  const { file, muted } = input;
  const read = new Set(file.read), dismissed = new Set(file.dismissed), mute = new Set(muted);
  const live = deriveLive(input).map((i) => ({ ...i, read: read.has(i.key) || i.at < file.since }));
  const events = file.events.map(eventItem).map((i) => ({ ...i, read: read.has(i.key) }));
  return [...live, ...events].filter((i) => !mute.has(i.category) && !dismissed.has(i.key)).sort((a, b) => b.at - a.at);
}

export const unreadCount = (items: InboxItem[]) => items.filter((i) => !i.read).length;

/** Items from today (the local day of `now`) and earlier. */
export function byDay(items: InboxItem[], now: number): { today: InboxItem[]; earlier: InboxItem[] } {
  const start = new Date(now);
  start.setHours(0, 0, 0, 0);
  return { today: items.filter((i) => i.at >= +start), earlier: items.filter((i) => i.at < +start) };
}

/** Where the person was when a task started (to tell whether they left it). */
export interface TaskStart { at: number; view: string; selected: string | null }

/** Whether a finished task goes into the inbox: it took long, the person left the view it started in
 *  (or the instance it was for), or it failed in the background. */
export function shouldRecord(task: TaskStart | null, now: number, where: { view: string; selected: string | null }, failed: boolean, background = false): boolean {
  if (background && failed) return true;
  if (!task) return false;
  if (now - task.at > LONG_TASK_MS) return true;
  return where.view !== task.view || (task.view === "library" && where.selected !== task.selected);
}
