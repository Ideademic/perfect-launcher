import { api, listen, type AccountList, type Instance, type LaunchProgress, type Settings } from "./api";

export const app = $state({
  view: "library" as "library" | "browse" | "accounts" | "settings",
  selected: null as string | null,
  settings: null as Settings | null,
  instances: [] as Instance[],
  accounts: { active: null, accounts: [] } as AccountList,
  progress: {} as Record<string, LaunchProgress | undefined>,
  running: [] as string[],
  logs: {} as Record<string, string[]>,
  toast: null as { text: string; error?: boolean } | null,
});

export function toast(text: string, error = false) {
  app.toast = { text, error };
  setTimeout(() => { if (app.toast?.text === text) app.toast = null; }, error ? 8000 : 4000);
}

export async function refreshInstances() { app.instances = await api.listInstances(); }
export async function refreshAccounts() { app.accounts = await api.listAccounts(); }

export async function saveSettings(patch: Partial<Settings>) {
  if (!app.settings) return;
  app.settings = { ...app.settings, ...patch };
  try { await api.setSettings($state.snapshot(app.settings) as Settings); } catch (e) { toast(String(e), true); }
}

export async function launch(id: string) {
  app.progress[id] = { instance: id, stage: "metadata", done: 0, total: 0 };
  app.logs[id] = [];
  try {
    await api.launch(id);
  } catch (e) {
    app.progress[id] = undefined;
    toast(String(e), true);
  }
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
  listen<{ instance: string; code: number | null; crashed: boolean }>("game-exit", ({ instance, crashed, code }) => {
    app.running = app.running.filter((i) => i !== instance);
    if (crashed) {
      const name = app.instances.find((i) => i.id === instance)?.name ?? instance;
      toast(`${name} crashed (exit code ${code}). Open it to see the log.`, true);
    }
  });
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
