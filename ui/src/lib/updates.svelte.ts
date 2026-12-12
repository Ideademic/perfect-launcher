// Perfect Launcher's own updates (tauri-plugin-updater; latest.json on GitHub Releases).
// In the browser a mock update is offered so the UI can be seen.
import { api, inTauri, listen } from "./api";
const mockUpdate = () => import("./mock").then((m) => m.mockUpdate);
import { app, toast } from "./state.svelte";
import { t } from "./i18n/index.svelte";
import { notify } from "./inbox.svelte";
import type { Update } from "@tauri-apps/plugin-updater";

export const updater = $state({
  /** This app's version. */
  current: "",
  /** "auto" when the app updates itself; on Linux Flatpak and .deb installs are updated from outside. */
  mode: "auto" as "auto" | "flatpak" | "package",
  available: null as { version: string; notes: string | null; date: string | null } | null,
  checking: false,
  /** "downloading", then "waiting" (a game is running) or "installing" (then restart). */
  phase: "idle" as "idle" | "downloading" | "waiting" | "installing",
  done: 0,
  total: 0,
  /** "Later" was chosen: hide the banner until the next check by hand. */
  dismissed: false,
});

/** Whether the update banner is on screen (toasts move up above it). */
export const bannerShown = () => !!updater.available && (!updater.dismissed || updater.phase !== "idle");

let handle: Update | null = null;
let downloaded = false;

export async function loadVersion() {
  if (updater.current) return;
  updater.mode = await api.selfUpdateMode().catch(() => "auto" as const);
  if (inTauri) {
    const { getVersion } = await import("@tauri-apps/api/app");
    updater.current = await getVersion().catch(() => "");
  } else updater.current = "1.0.0";
}

/** The updater's error when the endpoint has no release JSON (e.g. a 404). */
const noRelease = (e: unknown) => /valid release JSON|\b404\b|not found/i.test(String(e));

/** Check for a new version. `quiet` (the startup check) shows nothing when there's none or it fails. */
export async function checkForUpdates(quiet = false) {
  if (updater.checking || updater.phase !== "idle" || updater.mode !== "auto") return;
  updater.checking = true;
  try {
    if (inTauri) {
      const { check } = await import("@tauri-apps/plugin-updater");
      handle = await check();
      updater.available = handle ? { version: handle.version, notes: handle.body ?? null, date: handle.date ?? null } : null;
    } else {
      await new Promise((r) => setTimeout(r, 400));
      const m = await mockUpdate();
      updater.available = { version: m.version, notes: m.body, date: m.date };
    }
    downloaded = false;
    if (!quiet) updater.dismissed = false;
    if (!quiet && !updater.available) toast(t("updates.upToDate"));
  } catch (e) {
    // No release with a latest.json yet (GitHub answers 404): nothing to update to, not an error.
    if (noRelease(e)) { updater.available = null; if (!quiet) toast(t("updates.noUpdatesYet")); }
    else if (!quiet) toast(t("updates.checkFailed", { error: String(e) }), true);
  } finally {
    updater.checking = false;
  }
}

/** Startup: check quietly if the setting allows. */
export async function startupCheck() {
  await loadVersion();
  if (app.settings?.auto_check_updates ?? true) checkForUpdates(true);
}

const gameBusy = () => app.running.length > 0 || Object.values(app.progress).some(Boolean);

/** Download now; install and restart now, or once no game is running. */
export async function updateAndRestart() {
  if (!updater.available || updater.phase !== "idle") return;
  updater.dismissed = false;
  if (!downloaded) {
    updater.phase = "downloading"; updater.done = 0; updater.total = 0;
    try {
      if (inTauri && handle) {
        await handle.download((ev) => {
          if (ev.event === "Started") updater.total = ev.data.contentLength ?? 0;
          else if (ev.event === "Progress") updater.done += ev.data.chunkLength;
        });
      } else {
        await (await mockUpdate()).download((d, total) => { updater.done = d; updater.total = total; });
      }
      downloaded = true;
    } catch (e) {
      updater.phase = "idle";
      toast(t("updates.downloadFailed", { error: String(e) }), true);
      notify(null, "app-update-failed", "updates", { error: String(e) }, { failed: true, background: true });
      return;
    }
  }
  if (gameBusy()) {
    updater.phase = "waiting";
    toast(t("updates.willInstall", { version: updater.available.version }));
    return;
  }
  await installAndRestart();
}

async function installAndRestart() {
  updater.phase = "installing";
  try {
    if (inTauri && handle) {
      await handle.install();
      const { relaunch } = await import("@tauri-apps/plugin-process");
      await relaunch();
    } else {
      await new Promise((r) => setTimeout(r, 800));
      updater.phase = "idle"; updater.available = null;
      toast(t("updates.mockRestart"));
    }
  } catch (e) {
    updater.phase = "idle";
    toast(t("updates.installFailed", { error: String(e) }), true);
    notify(null, "app-update-failed", "updates", { error: String(e) }, { failed: true, background: true });
  }
}

// A game closed: install the update that was waiting for it.
listen("game-exit", () => {
  setTimeout(() => { if (updater.phase === "waiting" && !gameBusy()) installAndRestart(); }, 500);
});
