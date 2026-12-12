// Browser mock of the inbox's file (src-tauri/src/inbox_cmds.rs): a couple of recorded events, read and
// dismissed marks, "inbox-changed" after every change. Kept in memory until reload.
/* eslint-disable @typescript-eslint/no-explicit-any */
import type { InboxEvent, InboxFile } from "./api";

const DAY = 86_400_000;
let next = 3;

export function inboxHandlers(emit: (ev: string, p: unknown) => void): Record<string, (a: any) => unknown> {
  const now = Date.now();
  const file: InboxFile = {
    since: now - 20 * DAY,
    events: [
      { id: "1", kind: "java-downloaded", category: "downloads", params: { major: "17" }, at: now - 2 * DAY },
      { id: "2", kind: "native-failed", category: "problems", params: { name: "Horizon 26.3", error: "Horizon's build tools stopped: linker `cc` not found.", instance: "horizon" }, at: now - 5 * 3600e3 },
    ],
    read: ["event:1"],
    dismissed: [],
  };
  const changed = () => emit("inbox-changed", null);
  const live = (k: string) => !k.startsWith("event:") || file.events.some((e) => `event:${e.id}` === k);
  const dismiss = (keys: string[]) => {
    for (const k of keys) {
      if (k.startsWith("event:")) file.events = file.events.filter((e) => `event:${e.id}` !== k);
      else if (!file.dismissed.includes(k)) file.dismissed.push(k);
    }
    file.read = file.read.filter(live);
  };
  return {
    inbox_get: () => structuredClone(file),
    inbox_add: ({ kind, category, params }) => {
      const e: InboxEvent = { id: String(next++), kind, category, params: params ?? {}, at: Date.now() };
      file.events.push(e);
      if (file.events.length > 100) file.events.splice(0, file.events.length - 100);
      changed();
      return structuredClone(e);
    },
    inbox_mark: ({ keys }) => { for (const k of keys as string[]) if (!file.read.includes(k)) file.read.push(k); changed(); },
    inbox_dismiss: ({ keys }) => { dismiss(keys); changed(); },
    inbox_clear: ({ keys }) => { dismiss([...file.events.map((e) => `event:${e.id}`), ...(keys as string[])]); changed(); },
    inbox_prune: ({ liveKeys }) => {
      const keep = (k: string) => (k.startsWith("event:") ? live(k) : (liveKeys as string[]).includes(k));
      const before = file.read.length + file.dismissed.length;
      file.read = file.read.filter(keep);
      file.dismissed = file.dismissed.filter(keep);
      if (before !== file.read.length + file.dismissed.length) changed();
    },
  };
}
