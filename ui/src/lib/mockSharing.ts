// Browser mock of sharing (src-tauri/src/sharing_cmds.rs): the first-launch dialog, friends (one still
// waiting), a shared instance with friends in every state and a "Push update", a pack waiting in the
// Library for Accept/Decline (and one whose upload is gone), a received pack with an update, one a friend stopped
// sharing, and a friend request (for the inbox and Settings → Sharing).
/* eslint-disable @typescript-eslint/no-explicit-any */
import type { Friend, FriendRequest, IncomingShare, ShareChanges, ShareInfo, ShareOwner, SharingOverview } from "./api";

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
const now = () => Math.floor(Date.now() / 1000);
const DAY = 86400;
const hex = (c: string) => c.repeat(64);
const MY_NPUB = "npub1perfectlauncher0mock0identity0abcdefghjklmnpqrstuvwxyz02468ace";

const friends: Friend[] = [
  { pubkey: hex("a"), npub: "npub1ana0mock0friend0key0qqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqq", username: "Ana", mutual: true, added: now() - 30 * DAY, mutual_at: now() - 29 * DAY },
  { pubkey: hex("b"), npub: "npub1bo0mock0friend0key0qqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqq", username: "Bo", mutual: true, added: now() - 12 * DAY, mutual_at: now() - 2 * 3600 },
  { pubkey: hex("c"), npub: "npub1cy0mock0friend0key0qqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqq", username: "Cy", mutual: true, added: now() - 5 * DAY, mutual_at: now() - 5 * DAY },
  // Added, but they haven't added us back yet.
  { pubkey: hex("d"), npub: "npub1dee0waiting0friend0qqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqq", username: null, mutual: false, added: now() - 3600, mutual_at: null },
];
const name = (pk: string) => friends.find((f) => f.pubkey === pk)?.username ?? "";
/** Someone who added us; not a friend here yet. */
const requests: FriendRequest[] = [
  { pubkey: hex("f"), npub: "npub1fern0request0key0qqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqq", username: "Fern", at: now() - 1800 },
];

const smpChanges: ShareChanges = { added: ["Create", "Farmer's Delight"], removed: ["Old Minimap"], updated: ["Just Enough Items", "Sodium"], folders: ["config", "kubejs"], minecraft: null, loader: null };
const incoming: (IncomingShare & { gone?: boolean })[] = [
  { share_id: "sky", from: hex("a"), from_name: "Ana", name: "Ana's Skyblock", version: 2, minecraft: "1.20.1", loader: "fabric 0.15.11", size: 2_400_000,
    status: "pending", instance: null, installed: null, update: "none", changes: null, received_at: now() - 3600, revoked_at: null },
  { share_id: "old", from: hex("c"), from_name: "Cy", name: "Cy's Old Pack", version: 1, minecraft: "1.19.2", loader: "forge 43.3.0", size: 9_100_000,
    status: "pending", instance: null, installed: null, update: "none", changes: null, received_at: now() - 9 * DAY, revoked_at: null, gone: true },
  { share_id: "smp", from: hex("b"), from_name: "Bo", name: "Friends SMP", version: 4, minecraft: "1.21.1", loader: "neoforge 21.1.77", size: 3_800_000,
    status: "accepted", instance: "friends-smp", installed: 3, update: "ask", changes: smpChanges, received_at: now() - 7200, revoked_at: null },
  // Cy stopped sharing this one: it stays installed, without updates.
  { share_id: "neo-share", from: hex("c"), from_name: "Cy", name: "NeoForge playground", version: 2, minecraft: "1.21.1", loader: "neoforge 21.1.77", size: 1_200_000,
    status: "revoked", instance: "neo", installed: 2, update: "none", changes: null, received_at: now() - 6 * DAY, revoked_at: now() - 26 * 3600 },
];

/** survival is shared by "me": friends in every state, and changes since the last push. */
const outgoing: Record<string, ShareOwner & { lastFolders: string[] }> = {
  survival: {
    share_id: "survival-share", version: 3, pushed_at: now() - 2 * DAY, folders: ["config"], lastFolders: ["config"], changed: true,
    changes: { added: ["Mod Menu"], removed: [], updated: ["Sodium"], folders: ["config"], minecraft: null, loader: null },
    recipients: [
      { pubkey: hex("a"), name: "Ana", status: "accepted", offered: 3, accepted: 3, offered_at: now() - 2 * DAY },
      { pubkey: hex("b"), name: "Bo", status: "update_sent", offered: 3, accepted: 2, offered_at: now() - 2 * DAY },
      { pubkey: hex("c"), name: "Cy", status: "declined", offered: 3, accepted: null, offered_at: now() - 2 * DAY },
    ],
  },
};

let identity: { username: string } | null = null;
let onboarded = false;

const file = (name: string, size: number) => ({ name, folder: false, files: 1, size, default_on: name.startsWith("config") || name.startsWith("kubejs") });
const dir = (name: string, children: any[], on = false): any => ({
  name, folder: true, files: children.reduce((n, c) => n + c.files, 0), size: children.reduce((n, c) => n + c.size, 0), default_on: on, children,
});
const entries = (id: string) => [
  dir("config", [
    dir("config/sodium", [file("config/sodium/options.json", 2_100), file("config/sodium/mixins.properties", 400)], true),
    dir("config/xaero", [dir("config/xaero/minimap", [file("config/xaero/minimap/settings.txt", 9_800)], true), file("config/xaero/world-map.txt", 3_100)], true),
    ...Array.from({ length: id === "survival" ? 6 : 3 }, (_, i) => file(`config/mod${i + 1}.toml`, 1_200 + i * 300)),
  ], true),
  dir("kubejs", [dir("kubejs/server_scripts", [file("kubejs/server_scripts/recipes.js", 14_000)], true), file("kubejs/README.txt", 700)], true),
  file("options.txt", 5_400),
  file("servers.dat", 700),
  { ...dir("saves", [dir("saves/Survival World", [file("saves/Survival World/level.dat", 40_000_000)]), dir("saves/Creative", [file("saves/Creative/level.dat", 8_000_000)])]),
    children: [{ name: "saves/Survival World", folder: true, files: 300, size: 40_000_000, default_on: false }, { name: "saves/Creative", folder: true, files: 80, size: 8_000_000, default_on: false }] },
];

export function sharingHandlers(ctx: { instances: any[]; content: Record<string, any[]>; emit: (ev: string, p: unknown) => void }): Record<string, (a: any) => unknown> {
  // The pack Bo shared, already accepted, with an update waiting.
  if (!ctx.instances.some((i) => i.id === "friends-smp")) {
    ctx.instances.push({ id: "friends-smp", name: "Friends SMP", minecraft: "1.21.1", loader: { kind: "neoforge", version: "21.1.77" }, memory_mb: 6144, java_path: null, jvm_args: [],
      icon: "symbol:clover8:#2f6db5:groups", created: new Date(Date.now() - 86400e3 * 20).toISOString(), last_played: new Date(Date.now() - 86400e3).toISOString(), source: null,
      resolution: null, playtime_secs: 9 * 3600, last_session_secs: 2400, pinned: false, symbol_icon: "symbol:clover8:#2f6db5:groups", picture_icon: null });
  }
  const changed = () => ctx.emit("sharing-changed", null);
  const overview = (): SharingOverview => ({
    identity: identity ? { username: identity.username, npub: MY_NPUB, pubkey: hex("e") } : null,
    onboarding: !identity && !onboarded, connected: 5, relays: 5,
    friends: structuredClone(friends),
    incoming: structuredClone(incoming.filter((i) => i.status !== "declined")).map(({ gone: _gone, ...i }) => i),
    requests: structuredClone(requests),
  });
  const ownerInfo = (id: string): ShareOwner | null => {
    const o = outgoing[id];
    if (!o) return null;
    const { lastFolders: _l, ...rest } = o;
    return structuredClone({ ...rest, folders: o.lastFolders });
  };
  const info = (id: string): ShareInfo => {
    const rec = incoming.find((i) => i.instance === id);
    const { gone: _g, ...receiver } = rec ?? ({} as any);
    return { entries: entries(id), owner: ownerInfo(id), receiver: rec ? structuredClone(receiver) : null, pushing: false };
  };
  const needIdentity = () => { if (!identity) throw "Set up sharing first: choose a username in Settings → Sharing."; };

  return {
    sharing_overview: () => overview(),
    sharing_set_username: async ({ username }) => {
      if (!String(username).trim()) throw "Choose a username first.";
      await wait(700);
      identity = { username: String(username).trim().slice(0, 32) }; onboarded = true;
      changed();
    },
    sharing_skip_onboarding: () => { onboarded = true; },
    sharing_secret: () => { needIdentity(); return "nsec1mock0secret0key0never0share0this0qqqqqqqqqqqqqqqqqqqqqqqqqqqqqqq"; },
    sharing_import_secret: async ({ secret }) => {
      if (!/^nsec1/.test(String(secret).trim())) throw "That isn't a valid secret key. It starts with nsec1.";
      await wait(500);
      identity ??= { username: "Player" }; onboarded = true;
      for (const f of friends) f.mutual = false;
      changed();
    },
    sharing_add_friend: async ({ key }) => {
      const k = String(key).trim();
      // Someone who sent a friend request: mutual at once, with their name.
      const req = requests.findIndex((r) => r.pubkey === k || r.npub === k);
      if (req >= 0) {
        const [r] = requests.splice(req, 1);
        friends.push({ pubkey: r.pubkey, npub: r.npub, username: r.username || null, mutual: true, added: now(), mutual_at: now() });
        changed();
        return;
      }
      if (!/^npub1[a-z0-9]{20,}$/.test(k)) throw "That isn't a friend key. Ask them for theirs: it starts with npub1.";
      if (k === MY_NPUB) throw "That's your own key. Paste your friend's key instead.";
      if (friends.some((f) => f.npub === k)) throw "They're already in your friends.";
      const pubkey = Array.from(k.slice(5, 69).padEnd(64, "0"), (c) => "0123456789abcdef"[c.charCodeAt(0) % 16]).join("");
      friends.push({ pubkey, npub: k, username: null, mutual: false, added: now(), mutual_at: null });
      changed();
      // Mock: their hello arrives a little later.
      setTimeout(() => { const f = friends.find((x) => x.pubkey === pubkey); if (f) { f.mutual = true; f.username = "Dana"; f.mutual_at = now(); changed(); } }, 4000);
    },
    sharing_ignore_request: ({ pubkey }) => {
      const i = requests.findIndex((r) => r.pubkey === pubkey);
      if (i >= 0) requests.splice(i, 1);
      changed();
    },
    sharing_remove_friend: ({ pubkey }) => {
      const i = friends.findIndex((f) => f.pubkey === pubkey);
      if (i >= 0) friends.splice(i, 1);
      for (const o of Object.values(outgoing)) o.recipients = o.recipients.filter((r) => r.pubkey !== pubkey);
      changed();
    },
    share_info: async ({ id }) => { await wait(250); return info(id); },
    share_push: async ({ id, to, folders }) => {
      needIdentity();
      let o = outgoing[id];
      const fresh = !o || o.changed || JSON.stringify([...folders].sort()) !== JSON.stringify([...o.lastFolders].sort());
      for (const stage of fresh ? ["building", "sending"] : ["checking", "sending"]) {
        ctx.emit("share-progress", { instance: id, stage });
        await wait(1100);
      }
      if (!o) o = outgoing[id] = { share_id: `${id}-share`, version: 0, pushed_at: 0, folders: [], lastFolders: [], changed: false, changes: null, recipients: [] };
      if (fresh) { o.version += 1; o.pushed_at = now(); o.changed = false; o.changes = { added: [], removed: [], updated: [], folders, minecraft: null, loader: null }; o.lastFolders = [...folders]; }
      const targets = new Set<string>(to);
      if (fresh) for (const r of o.recipients) if (r.status !== "declined") targets.add(r.pubkey);
      const unsent: string[] = [];
      for (const pk of targets) {
        const f = friends.find((x) => x.pubkey === pk);
        if (!f?.mutual) { unsent.push(f?.username ?? ""); continue; }
        const r = o.recipients.find((x) => x.pubkey === pk);
        if (r) { r.offered = o.version; r.offered_at = now(); r.status = r.accepted === o.version ? "accepted" : r.accepted ? "update_sent" : "sent"; }
        else o.recipients.push({ pubkey: pk, name: name(pk), status: "sent", offered: o.version, accepted: null, offered_at: now() });
      }
      changed();
      // Mock: Ana accepts what she's sent a moment later.
      setTimeout(() => { const r = outgoing[id]?.recipients.find((x) => x.pubkey === hex("a") && x.status !== "accepted"); if (r) { r.accepted = r.offered; r.status = "accepted"; changed(); } }, 5000);
      return { info: info(id), version: o.version, unsent, skipped: [] };
    },
    share_stop: ({ id, pubkey }) => {
      const o = outgoing[id];
      if (o && pubkey) o.recipients = o.recipients.filter((r) => r.pubkey !== pubkey);
      else delete outgoing[id];
      changed();
      return info(id);
    },
    share_accept: async ({ shareId, from }) => {
      const i = incoming.find((x) => x.share_id === shareId && x.from === from);
      if (!i) throw "That pack isn't shared with you any more.";
      await wait(1500);
      if (i.gone) throw "SHARE_GONE";
      const inst = { ...structuredClone(ctx.instances[0]), id: `shared-${Date.now()}`, name: i.name, minecraft: i.minecraft,
        loader: { kind: i.loader.split(" ")[0], version: i.loader.split(" ")[1] ?? null }, last_played: null, created: new Date().toISOString(), source: null, playtime_secs: 0, pinned: false };
      ctx.instances.push(inst);
      ctx.content[inst.id] = [];
      Object.assign(i, { status: "accepted", instance: inst.id, installed: i.version, update: "none" });
      changed();
      return { instance: inst, manual: [], pending: [], missing_sources: [], notes: [] };
    },
    share_decline: ({ shareId, from }) => {
      const i = incoming.find((x) => x.share_id === shareId && x.from === from);
      if (i) i.status = "declined";
      changed();
    },
    share_update: async ({ id }) => {
      const i = incoming.find((x) => x.instance === id);
      if (!i || i.update === "none") throw "This pack is already up to date.";
      await wait(1800);
      const from = `version ${i.installed}`;
      Object.assign(i, { installed: i.version, update: "none" });
      changed();
      const inst = ctx.instances.find((x) => x.id === id);
      return { instance: structuredClone(inst), from, to: `version ${i.version}`, changed: 4, removed: ["old-minimap.jar"], kept_changes: ["config/jei/jei-client.ini"], locked: [], notes: [], manual: [] };
    },
    share_dismiss: ({ id }) => {
      const i = incoming.find((x) => x.instance === id);
      if (i) i.update = "quiet";
      changed();
    },
  };
}
