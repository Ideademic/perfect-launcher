import { api, listen, parseNeedsJava, type NeedsJava, type QuickPlay, type AccountList, type CrashInfo, type GameExit, type Instance, type LaunchProgress, type Settings } from "./api";

export const app = $state({
  view: "library" as "library" | "browse" | "skins" | "accounts" | "settings",
  selected: null as string | null,
  settings: null as Settings | null,
  instances: [] as Instance[],
  accounts: { active: null, accounts: [] } as AccountList,
  progress: {} as Record<string, LaunchProgress | undefined>,
  running: [] as string[],
  logs: {} as Record<string, string[]>,
  toast: null as { text: string; error?: boolean; action?: ToastAction } | null,
  needsJava: null as NeedsJava | null,
  /** Last crash per instance, and whether its panel is showing. */
  crashes: {} as Record<string, CrashInfo | undefined>,
  crashOpen: {} as Record<string, boolean>,
});

/** A button on a toast, e.g. "Show" after creating a shortcut. */
export interface ToastAction { label: string; run: () => void }

export function toast(text: string, error = false, action?: ToastAction) {
  app.toast = { text, error, action };
  setTimeout(() => { if (app.toast?.text === text) app.toast = null; }, action ? 15000 : error ? 8000 : 4000);
}

export async function refreshInstances() { app.instances = await api.listInstances(); }
export async function refreshAccounts() { app.accounts = await api.listAccounts(); }

export async function saveSettings(patch: Partial<Settings>) {
  if (!app.settings) return;
  app.settings = { ...app.settings, ...patch };
  try { await api.setSettings($state.snapshot(app.settings) as Settings); } catch (e) { toast(String(e), true); }
}

/** The Quick Play target of each instance's last launch, kept for the retry after a Java download. */
const lastQuickPlay: Record<string, QuickPlay | null> = {};

/** Start an instance; with `quickPlay`, straight into a world or server. */
export async function launch(id: string, quickPlay: QuickPlay | null = null) {
  lastQuickPlay[id] = quickPlay;
  app.progress[id] = { instance: id, stage: "metadata", done: 0, total: 0 };
  app.logs[id] = [];
  try {
    await api.launch(id, quickPlay);
  } catch (e) {
    app.progress[id] = undefined;
    const need = parseNeedsJava(id, e);
    if (need) app.needsJava = need;
    else toast(String(e), true);
  }
}

/** The user agreed to download Mojang's Java: fetch it, then launch again. */
export async function downloadJavaAndLaunch(need: NeedsJava) {
  app.needsJava = null;
  app.progress[need.instance] = { instance: need.instance, stage: "java", done: 0, total: 0 };
  try {
    await api.installJava(need.instance, need.component, need.intel);
  } catch (e) {
    app.progress[need.instance] = undefined;
    toast(`Couldn't download Java ${need.major}: ${e}`, true);
    return;
  }
  await launch(need.instance, lastQuickPlay[need.instance] ?? null);
}

export async function init() {
  const [settings] = await Promise.all([api.getSettings(), refreshInstances(), refreshAccounts()]);
  app.settings = settings;
  app.running = await api.runningInstances();
  listen<LaunchProgress>("launch-progress", (p) => {
    if (p.stage === "running") {
      app.progress[p.instance] = undefined;
      if (!app.running.includes(p.instance)) app.running = [...app.running, p.instance];
      refreshInstances();
    } else app.progress[p.instance] = p;
  });
  listen<{ instance: string; line: string }>("game-log", ({ instance, line }) => {
    const l = (app.logs[instance] ??= []);
    l.push(line);
    if (l.length > 5000) l.splice(0, l.length - 5000);
  });
  // Shortcuts start (or reach) the app with `--launch <id>`; play it as if Play was clicked.
  listen("launch-request", () => handleLaunchRequests());
  handleLaunchRequests();
  listen<GameExit>("game-exit", ({ instance, crashed, code, crash }) => {
    app.running = app.running.filter((i) => i !== instance);
    if (crashed) {
      const name = app.instances.find((i) => i.id === instance)?.name ?? instance;
      if (crash) { app.crashes[instance] = crash; app.crashOpen[instance] = true; }
      const open = () => { app.view = "library"; app.selected = instance; if (crash) app.crashOpen[instance] = true; };
      toast(crash?.suspects.length ? `${name} crashed. It looks like ${crash.suspects[0].title} caused it.`
        : `${name} crashed${code !== null ? ` (exit code ${code})` : ""}.`, true, { label: "View", run: open });
    }
  });
}

async function handleLaunchRequests() {
  const ids = await api.takeLaunchRequests().catch(() => [] as string[]);
  if (ids.length) await refreshInstances().catch(() => {});
  for (const id of ids) {
    const inst = app.instances.find((i) => i.id === id);
    if (!inst) { toast("That instance no longer exists. You can delete its shortcut.", true); continue; }
    app.view = "library"; app.selected = id;
    if (app.running.includes(id)) toast(`${inst.name} is already running.`);
    else if (app.progress[id]) toast(`${inst.name} is already starting.`);
    else launch(id);
  }
}

/** Show the last crash of an instance: the one seen this run, or a fresh look at its crash files. */
export async function showLastCrash(id: string) {
  try {
    const c = app.crashes[id] ?? (await api.lastCrash(id)) ?? (await api.analyzeLastCrash(id));
    if (!c) { toast("No crash found for this instance."); return; }
    app.crashes[id] = c;
    app.crashOpen[id] = true;
  } catch (e) { toast(String(e), true); }
}

export function timeAgo(iso: string | null): string {
  if (!iso) return "Never played";
  const s = (Date.now() - new Date(iso).getTime()) / 1000;
  if (s < 60) return "Played just now";
  if (s < 3600) return `Played ${Math.floor(s / 60)} min ago`;
  if (s < 86400) return `Played ${Math.floor(s / 3600)} h ago`;
  const d = Math.floor(s / 86400);
  return d === 1 ? "Played yesterday" : `Played ${d} days ago`;
}

export const stageLabel: Record<string, string> = {
  metadata: "Getting version info", java: "Downloading Java", loader: "Installing mod loader",
  libraries: "Downloading libraries", assets: "Downloading assets", natives: "Preparing", done: "Starting",
};
