// Peer-to-peer pack transfer with Trystero (Nostr relays for signaling, WebRTC
// data channels for the bytes). The 10-digit code picks the room and is also
// the room password, so relays only ever see encrypted signaling and a hash.
import type { Room } from "trystero";

const APP_ID = "perfect-launcher";
/** How long the receiver waits for the sender to show up. */
const FIND_TIMEOUT_MS = 30_000;
/** Largest pack we accept (Trystero's default cap is 256 MB). */
const MAX_BYTES = 2 * 1024 ** 3;

export interface PackInfo { name: string; size: number }

/** A random 10-digit code. */
export function newCode(): string {
  const n = new Uint32Array(10);
  crypto.getRandomValues(n);
  return Array.from(n, (x) => String(x % 10)).join("");
}
export const formatCode = (c: string) => `${c.slice(0, 3)} ${c.slice(3, 6)} ${c.slice(6)}`;
export const cleanCode = (c: string) => c.replace(/\D/g, "");

async function roomId(code: string): Promise<string> {
  const h = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(`${APP_ID}:${code}`));
  return Array.from(new Uint8Array(h).slice(0, 16), (b) => b.toString(16).padStart(2, "0")).join("");
}

async function join(code: string, receive = false): Promise<Room> {
  // Loaded on first use so the P2P code stays out of the main bundle.
  const { joinRoom } = await import("trystero");
  return joinRoom({ appId: APP_ID, password: code, identity: "none", ...(receive ? { maxReceiveBytes: MAX_BYTES } : {}) }, await roomId(code));
}

function actions(room: Room) {
  return {
    info: room.makeAction<PackInfo>("info"),
    pack: room.makeAction<Uint8Array>("pack"),
    ack: room.makeAction<boolean>("ack"),
  };
}

export type PeerStatus = "connecting" | "sending" | "done" | "failed" | "left";
export interface PeerState { id: string; status: PeerStatus; progress: number }

/** Offer `bytes` to everyone who joins with `code`, until `stop()` is called. */
export async function share(code: string, bytes: Uint8Array, info: PackInfo, onPeer: (p: PeerState) => void, onError: (msg: string) => void) {
  const room = await join(code);
  const { info: infoAct, pack, ack } = actions(room);
  const peers = new Map<string, PeerState>();
  const update = (id: string, patch: Partial<PeerState>) => {
    const p = { ...(peers.get(id) ?? { id, status: "connecting" as PeerStatus, progress: 0 }), ...patch };
    peers.set(id, p);
    onPeer(p);
  };
  room.onPeerJoin(async ({ peerId }) => {
    update(peerId, { status: "sending", progress: 0 });
    try {
      await infoAct.send(info, { target: peerId });
      await pack.send(bytes, { target: peerId, onProgress: (progress) => update(peerId, { progress }) });
      update(peerId, { progress: 1 });
    } catch {
      if (peers.get(peerId)?.status !== "done") update(peerId, { status: "failed" });
    }
  });
  ack.onMessage((_, { peerId }) => update(peerId, { status: "done", progress: 1 }));
  room.onPeerLeave(({ peerId }) => {
    const p = peers.get(peerId);
    if (p && p.status !== "done") update(peerId, { status: "left" });
  });
  room.onError((e) => { if (e.code === "relay-failed") onError("Couldn't reach the connection servers. Check your internet connection."); });
  return { stop: () => room.leave() };
}

export type ReceiveStatus =
  | { phase: "looking" }
  | { phase: "receiving"; name: string; size: number; progress: number };

/** Join `code` and wait for the pack. Rejects with a user-facing message. */
export async function receive(code: string, onStatus: (s: ReceiveStatus) => void, signal: AbortSignal): Promise<{ info: PackInfo; bytes: Uint8Array }> {
  const room = await join(code, true);
  const { info: infoAct, pack, ack } = actions(room);
  return new Promise((resolve, reject) => {
    let sender: string | null = null;
    let info: PackInfo = { name: "Modpack", size: 0 };
    let finished = false;
    const finish = (err: string | null, value?: { info: PackInfo; bytes: Uint8Array }) => {
      if (finished) return;
      finished = true;
      clearTimeout(timer);
      // Give the acknowledgement a moment to reach the sender before leaving.
      setTimeout(() => room.leave(), err ? 0 : 1500);
      if (err) reject(err); else resolve(value!);
    };
    const timer = setTimeout(() => finish("No one is sharing with that code right now. Check the code, and make sure the other person still has the share window open."), FIND_TIMEOUT_MS);
    signal.addEventListener("abort", () => finish("Cancelled"));
    onStatus({ phase: "looking" });

    infoAct.onMessage((data, { peerId }) => {
      if (sender && sender !== peerId) return;
      sender = peerId;
      clearTimeout(timer);
      info = { name: String(data.name || "Modpack"), size: Number(data.size) || 0 };
      onStatus({ phase: "receiving", name: info.name, size: info.size, progress: 0 });
    });
    pack.onReceiveProgress((progress, { peerId }) => {
      if (sender && peerId !== sender) return;
      onStatus({ phase: "receiving", name: info.name, size: info.size, progress });
    });
    pack.onMessage((data, { peerId }) => {
      if (sender && peerId !== sender) return;
      const d = data as unknown;
      const bytes = d instanceof Uint8Array ? d : d instanceof ArrayBuffer ? new Uint8Array(d) : ArrayBuffer.isView(d) ? new Uint8Array(d.buffer, d.byteOffset, d.byteLength) : null;
      if (!bytes || bytes.length === 0) return finish("The pack arrived empty. Ask the other person to share it again.");
      ack.send(true, { target: peerId }).catch(() => {});
      finish(null, { info, bytes });
    });
    room.onPeerLeave(({ peerId }) => {
      if (peerId === sender) finish("The connection to the other computer was lost before the pack finished. Try again.");
    });
    room.onError((e) => {
      if (e.code === "relay-failed") finish("Couldn't reach the connection servers. Check your internet connection.");
      else if (e.code === "decrypt-failed") finish("That code doesn't match. Check it and try again.");
      else if (e.code === "peer-connect-failed" && (!sender || e.peerId === sender)) finish("Found the other computer but couldn't connect to it directly. A firewall or VPN may be blocking peer-to-peer connections.");
    });
  });
}
