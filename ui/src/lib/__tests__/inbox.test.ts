import { describe, expect, it } from "vitest";
import { byDay, deriveLive, inboxItems, OFFLINE_AFTER_MS, shouldRecord, unreadCount, type DeriveInput } from "../inboxDerive";
import type { IncomingShare, InboxFile, SharingOverview } from "../api";

const NOW = Date.UTC(2026, 11, 11, 15, 0, 0);
const S = (ms: number) => Math.floor(ms / 1000);
const inc = (over: Partial<IncomingShare>): IncomingShare => ({
  share_id: "s1", from: "aa", from_name: "Ana", name: "Skyblock", version: 2, minecraft: "1.21.1", loader: "fabric 0.16", size: 1,
  status: "pending", instance: null, installed: null, update: "none", changes: null, received_at: S(NOW - 3600e3), revoked_at: null, ...over,
});
const sharing = (over: Partial<SharingOverview> = {}): SharingOverview => ({
  identity: { username: "Me", npub: "npub1me", pubkey: "ee" }, onboarding: false, connected: 3, relays: 5,
  friends: [], incoming: [], requests: [], ...over,
});
const file = (over: Partial<InboxFile> = {}): InboxFile => ({ since: NOW - 86400e3 * 5, events: [], read: [], dismissed: [], ...over });
const input = (over: Partial<DeriveInput> = {}): DeriveInput => ({ sharing: sharing(), appUpdate: null, offlineSince: null, now: NOW, file: file(), muted: [], ...over });

describe("deriveLive", () => {
  it("turns sharing state into items with versioned keys", () => {
    const s = sharing({
      incoming: [inc({}), inc({ share_id: "s2", status: "accepted", instance: "smp", installed: 1, update: "ask", version: 3 }),
        inc({ share_id: "s3", status: "revoked", instance: "old", revoked_at: S(NOW - 60e3) }), inc({ share_id: "s4", status: "accepted", instance: "x", update: "quiet" })],
      friends: [{ pubkey: "bb", npub: "npub1bb", username: "Bo", mutual: true, added: 1, mutual_at: S(NOW - 120e3) },
        { pubkey: "cc", npub: "npub1cc", username: null, mutual: false, added: 1, mutual_at: null }],
      requests: [{ pubkey: "dd", npub: "npub1dddddddddddddddddddddddddddddd", username: "", at: S(NOW - 10e3) }],
    });
    const items = deriveLive({ sharing: s, appUpdate: { version: "1.6.0", at: null }, offlineSince: null, now: NOW });
    expect(items.map((i) => i.key)).toEqual(["offer:s1:aa:2", "update:s2:3", "revoked:s3", "mutual:bb", "request:dd", "app-update:1.6.0"]);
    expect(items[0].actions).toEqual(["accept", "decline"]);
    expect(items[2].at).toBe(S(NOW - 60e3) * 1000);
    expect(items[4].params.friend).toBe("npub1ddddddd…dddddd");
    expect(items[5].at).toBe(NOW);
  });

  it("shows sharing offline only after two minutes, keyed by when it went offline", () => {
    const s = sharing({ connected: 0 });
    expect(deriveLive({ sharing: s, appUpdate: null, offlineSince: NOW - 60e3, now: NOW })).toEqual([]);
    const items = deriveLive({ sharing: s, appUpdate: null, offlineSince: NOW - OFFLINE_AFTER_MS - 1, now: NOW });
    expect(items.map((i) => i.key)).toEqual([`offline:${NOW - OFFLINE_AFTER_MS - 1}`]);
    // Without an identity there's nothing to be offline from.
    expect(deriveLive({ sharing: sharing({ identity: null }), appUpdate: null, offlineSince: 0, now: NOW })).toEqual([]);
  });
});

describe("inboxItems", () => {
  const offer = sharing({ incoming: [inc({})] });

  it("merges events, sorts newest first and counts unread", () => {
    const f = file({ events: [{ id: "e1", kind: "pack-installed", category: "downloads", params: { name: "X", instance: "x" }, at: NOW - 10e3 }] });
    const items = inboxItems(input({ sharing: offer, file: f }));
    expect(items.map((i) => i.key)).toEqual(["event:e1", "offer:s1:aa:2"]);
    expect(items[0].actions).toEqual(["open"]);
    expect(unreadCount(items)).toBe(2);
    expect(unreadCount(inboxItems(input({ sharing: offer, file: { ...f, read: ["event:e1"] } })))).toBe(1);
  });

  it("drops muted categories and dismissed keys, and a newer version shows again", () => {
    expect(inboxItems(input({ sharing: offer, muted: ["packs"] }))).toEqual([]);
    expect(inboxItems(input({ sharing: offer, file: file({ dismissed: ["offer:s1:aa:2"] }) }))).toEqual([]);
    const v3 = sharing({ incoming: [inc({ version: 3 })] });
    const items = inboxItems(input({ sharing: v3, file: file({ dismissed: ["offer:s1:aa:2"], read: ["offer:s1:aa:2"] }) }));
    expect(items.map((i) => [i.key, i.read])).toEqual([["offer:s1:aa:3", false]]);
  });

  it("counts live items from before the inbox existed as read", () => {
    const items = inboxItems(input({ sharing: offer, file: file({ since: NOW }) }));
    expect(items[0].read).toBe(true);
  });
});

describe("byDay and shouldRecord", () => {
  it("splits today from earlier", () => {
    const midnight = new Date(NOW); midnight.setHours(0, 0, 0, 0);
    const mk = (at: number) => ({ key: String(at), category: "packs" as const, kind: "x", params: {}, at, read: false, actions: [], event: true });
    const d = byDay([mk(NOW), mk(+midnight - 1)], NOW);
    expect([d.today.length, d.earlier.length]).toEqual([1, 1]);
  });

  it("records long tasks, tasks the person left and background failures only", () => {
    const start = { at: NOW, view: "browse", selected: null };
    expect(shouldRecord(start, NOW + 5e3, { view: "browse", selected: null }, false)).toBe(false);
    expect(shouldRecord(start, NOW + 21e3, { view: "browse", selected: null }, false)).toBe(true);
    expect(shouldRecord(start, NOW + 5e3, { view: "library", selected: null }, false)).toBe(true);
    expect(shouldRecord({ at: NOW, view: "library", selected: "a" }, NOW + 1e3, { view: "library", selected: "b" }, true)).toBe(true);
    expect(shouldRecord(null, NOW, { view: "library", selected: null }, true, true)).toBe(true);
    expect(shouldRecord(null, NOW, { view: "library", selected: null }, false, true)).toBe(false);
  });
});
