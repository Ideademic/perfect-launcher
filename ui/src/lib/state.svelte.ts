import { fallbackIcon } from "./icons";
import { formatDuration, setLanguage, t } from "./i18n/index.svelte";
import { notify, startTask } from "./inbox.svelte";
import { api, listen, parseModProblems, parseNeedsJava, parseNeedsNativeBuild, type ModReport, type NeedsJava, type QuickPlay, type AccountList, type CrashInfo, type GameExit, type Instance, type LaunchProgress, type Settings } from "./api";

export const app = $state({
  view: "library" as "library" | "browse" | "skins" | "settings",
  selected: null as string | null,
  settings: null as Settings | null,
  instances: [] as Instance[],
  accounts: { active: null, accounts: [] } as AccountList,
  progress: {} as Record<string, LaunchProgress | undefined>,
  running: [] as string[],
  logs: {} as Record<string, string[]>,
  toast: null as { text: string; error?: boolean; action?: ToastAction; action2?: ToastAction } | null,
  needsJava: null as NeedsJava | null,
  /** Last crash per instance, and whether its panel is showing. */
  crashes: {} as Record<string, CrashInfo | undefined>,
  crashOpen: {} as Record<string, boolean>,
  /** The tab each instance's detail showed last, for this session. */
  instanceTabs: {} as Record<string, string>,
  /** Stop was pressed; pressing again force-quits. */
  stopping: {} as Record<string, boolean>,
  /** When each running game started (ms), for "Running · 42 min". */
  runningSince: {} as Record<string, number>,
  /** Bumped when dropped files were added to an instance, so its content tab reloads. */
  contentAdded: {} as Record<string, number>,
  /** A dialog the detail view should open (asked for by the Library's right-click menu). */
  instanceAction: null as { id: string; action: import("./instanceActions").InstanceAction } | null,
  /** Browse's search and filters, kept while switching views. Empty `sources` and null `loader`/`minecraft`
   *  mean everything. `instance`: filtering for (and installing into) that instance. `project`: the open project page. */
  browse: {
    text: "", kind: "mod" as import("./api").Kind, page: 0, sort: "relevance" as import("./api").SearchSort,
    sources: [] as import("./api").Source[], loader: null as import("./api").LoaderKind | null, minecraft: null as string | null,
    tags: {} as Record<string, string[]>, instance: null as string | null,
    project: null as import("./api").Hit | null,
    /** "Java Content" or "Horizon Content" (the pill beside Browse's title). */
    platform: "java" as import("./api").Platform,
  },
  /** The native mod build dialog, for an instance (opened when Play needs a build first). */
  nativeBuild: null as string | null,
  /** The native build dialog builds again although a build is ready (instance settings' Rebuild). */
  nativeRebuild: false,
  /** The Library row files are being dragged over. */
  dropTarget: null as string | null,
  /** Updates available per instance, for the Library's badges. */
  updateCounts: {} as Record<string, number>,
  /** The Microsoft sign-in dialog is open. */
  signingIn: false,
  /** The account details dialog is open. */
  accountsOpen: false,
  /** A clock that ticks every 20 s, for live durations. */
  now: Date.now(),
  /** Sharing with friends: identity, friends and the packs they shared (null until loaded). */
  sharing: null as import("./api").SharingOverview | null,
  /** A shared pack's update popup; `play`: it came from Play, which continues after. */
  shareUpdate: null as { id: string; play: boolean; quickPlay: QuickPlay | null } | null,
  /** The "share with friends" setup dialog is open (first launch, or asked for). */
  sharingSetup: false,
  /** Mods the loader would refuse, found when Play was pressed (the problems dialog). */
  modProblems: null as { id: string; quickPlay: QuickPlay | null; report: ModReport } | null,
  /** Settings' open tab. */
  settingsTab: "general" as "general" | "appearance" | "game" | "sources" | "sharing" | "advanced",
});

/** Reload the sharing overview (on start and whenever the backend says it changed). */
export async function refreshSharing() {
  try { app.sharing = await api.sharingOverview(); } catch { /* sharing is optional; the rest works without it */ }
}

/** The pack a friend shared that instance `id` was made from, if any. */
export const receivedShare = (id: string) => app.sharing?.incoming.find((i) => i.instance === id) ?? null;
setInterval(() => (app.now = Date.now()), 20000);

/** Open Browse filtering for instance `id` (its Minecraft version and loader); installs go straight into it. */
export function browseFor(id: string, kind: import("./api").Kind | null = null) {
  const inst = app.instances.find((i) => i.id === id);
  if (!inst) return;
  const b = app.browse;
  b.instance = id;
  const k = kind && kind !== "modpack" ? kind : b.kind === "modpack" ? "mod" : b.kind;
  if (k !== b.kind) { b.kind = k; b.tags = {}; }
  b.minecraft = inst.minecraft;
  b.loader = inst.loader.kind === "vanilla" ? null : inst.loader.kind;
  const platform = inst.loader.kind === "horizon" ? "horizon" : "java";
  if (platform !== b.platform) { b.platform = platform; b.tags = {}; b.sources = []; }
  b.page = 0; b.project = null;
  app.view = "browse";
}

/** Stop filtering for an instance: the version and loader filters go back to everything. */
export function leaveInstanceMode() {
  const b = app.browse;
  if (!b.instance) return;
  b.instance = null; b.minecraft = null; b.loader = null; b.page = 0;
}

/** Stop a game; a second press (while it says "Stopping…") force-quits it. */
export async function stopGame(id: string) {
  const force = !!app.stopping[id];
  app.stopping[id] = true;
  try { await api.stop(id, force); }
  catch (e) { app.stopping[id] = false; toast(String(e), true); }
}

/** "3 h 20 min", "42 min", "under a minute". */
export const duration = formatDuration;
/** "12 h played", or null before the first session. */
export const playtime = (secs: number | undefined) => (secs ? t("time.played", { duration: duration(secs) }) : null);
/** How long a running game has run, from the live clock. */
export const runningFor = (id: string) => (app.runningSince[id] ? duration(Math.max(0, (app.now - app.runningSince[id]) / 1000)) : null);

/** A button on a toast, e.g. "Show" after creating a shortcut. */
export interface ToastAction { label: string; run: () => void }

export function toast(text: string, error = false, action?: ToastAction, action2?: ToastAction) {
  app.toast = { text, error, action, action2 };
  setTimeout(() => { if (app.toast?.text === text) app.toast = null; }, action ? 15000 : error ? 8000 : 4000);
}

export async function refreshInstances() {
  const list = await api.listInstances();
  // Every instance has a symbol or picture: one without (imported, received, or older) keeps the one it shows.
  const missing = list.filter((i) => !i.icon);
  for (const i of missing) i.icon = fallbackIcon(i.id);
  app.instances = list;
  for (const i of missing) api.updateInstance(i).catch(() => {});
}
export async function refreshAccounts() { app.accounts = await api.listAccounts(); }

export async function saveSettings(patch: Partial<Settings>) {
  if (!app.settings) return;
  app.settings = { ...app.settings, ...patch };
  try { await api.setSettings($state.snapshot(app.settings) as Settings); } catch (e) { toast(String(e), true); }
}

/** The Quick Play target of each instance's last launch, kept for the retry after a Java download. */
const lastQuickPlay: Record<string, QuickPlay | null> = {};

/** Start an instance; with `quickPlay`, straight into a world or server. `skipCheck` skips the mod check
 *  (Play anyway, or just checked by the problems dialog). */
export async function launch(id: string, quickPlay: QuickPlay | null = null, askShareUpdate = true, skipCheck = false) {
  // A friend pushed an update to this shared pack: ask first (the popup plays afterwards).
  if (askShareUpdate && receivedShare(id)?.update === "ask") { app.shareUpdate = { id, play: true, quickPlay }; return; }
  lastQuickPlay[id] = quickPlay;
  app.progress[id] = { instance: id, stage: "metadata", done: 0, total: 0 };
  app.logs[id] = [];
  try {
    await api.launch(id, quickPlay, skipCheck);
  } catch (e) {
    app.progress[id] = undefined;
    const need = parseNeedsJava(id, e);
    const problems = parseModProblems(e);
    if (need) app.needsJava = need;
    else if (problems) app.modProblems = { id, quickPlay, report: problems };
    else if (parseNeedsNativeBuild(e)) { app.nativeRebuild = false; app.nativeBuild = id; }
    else toast(String(e), true);
  }
}

/** The user agreed to download Mojang's Java: fetch it, then launch again. */
export async function downloadJavaAndLaunch(need: NeedsJava) {
  app.needsJava = null;
  app.progress[need.instance] = { instance: need.instance, stage: "java", done: 0, total: 0 };
  const task = startTask();
  try {
    await api.installJava(need.instance, need.component, need.intel);
  } catch (e) {
    app.progress[need.instance] = undefined;
    toast(t("app.javaDownloadFailed", { major: String(need.major), error: String(e) }), true);
    notify(task, "java-failed", "problems", { major: String(need.major), error: String(e), instance: need.instance }, { failed: true });
    return;
  }
  notify(task, "java-downloaded", "downloads", { major: String(need.major), instance: need.instance });
  await launch(need.instance, lastQuickPlay[need.instance] ?? null);
}

export async function init() {
  const [settings] = await Promise.all([api.getSettings(), refreshInstances(), refreshAccounts()]);
  await setLanguage(settings.language);
  app.settings = settings;
  app.running = await api.runningInstances();
  for (const id of app.running) app.runningSince[id] ??= Date.now();
  listen<LaunchProgress>("launch-progress", (p) => {
    if (p.stage === "running") {
      app.progress[p.instance] = undefined;
      app.runningSince[p.instance] = Date.now();
      app.now = Date.now();
      if (!app.running.includes(p.instance)) app.running = [...app.running, p.instance];
      refreshInstances();
    } else if (p.stage === "native-done") app.progress[p.instance] = undefined;
    else app.progress[p.instance] = p;
  });
  listen<{ instance: string; line: string }>("game-log", ({ instance, line }) => {
    const l = (app.logs[instance] ??= []);
    l.push(line);
    if (l.length > 5000) l.splice(0, l.length - 5000);
  });
  // Shortcuts start (or reach) the app with `--launch <id>`; play it as if Play was clicked.
  listen("launch-request", () => handleLaunchRequests());
  listen("sharing-changed", () => refreshSharing());
  refreshSharing().then(() => { if (app.sharing?.onboarding) app.sharingSetup = true; });
  handleLaunchRequests();
  listen<GameExit>("game-exit", ({ instance, crashed, code, crash }) => {
    app.running = app.running.filter((i) => i !== instance);
    app.stopping[instance] = false;
    delete app.runningSince[instance];
    refreshInstances().catch(() => {}); // play time
    if (crashed) {
      const name = app.instances.find((i) => i.id === instance)?.name ?? instance;
      if (crash) { app.crashes[instance] = crash; app.crashOpen[instance] = true; }
      const open = () => { app.view = "library"; app.selected = instance; if (crash) app.crashOpen[instance] = true; };
      toast(crash?.suspects.length ? t("app.crashedSuspect", { name, suspect: crash.suspects[0].title })
        : code !== null ? t("app.crashedCode", { name, code: String(code) }) : t("app.crashed", { name }), true, { label: t("common.view"), run: open });
    }
  });
}

async function handleLaunchRequests() {
  const ids = await api.takeLaunchRequests().catch(() => [] as string[]);
  if (ids.length) await refreshInstances().catch(() => {});
  for (const id of ids) {
    const inst = app.instances.find((i) => i.id === id);
    if (!inst) { toast(t("app.shortcutGone"), true); continue; }
    app.view = "library"; app.selected = id;
    if (app.running.includes(id)) toast(t("app.alreadyRunning", { name: inst.name }));
    else if (app.progress[id]) toast(t("app.alreadyStarting", { name: inst.name }));
    else launch(id);
  }
}

/** Show the last crash of an instance: the one seen this run, or a fresh look at its crash files. */
export async function showLastCrash(id: string) {
  try {
    const c = app.crashes[id] ?? (await api.lastCrash(id)) ?? (await api.analyzeLastCrash(id));
    if (!c) { toast(t("app.noCrash")); return; }
    app.crashes[id] = c;
    app.crashOpen[id] = true;
  } catch (e) { toast(String(e), true); }
}

export function timeAgo(iso: string | null): string {
  if (!iso) return t("time.neverPlayed");
  const s = (Date.now() - new Date(iso).getTime()) / 1000;
  if (s < 60) return t("time.playedJustNow");
  if (s < 3600) return t("time.playedMinutesAgo", { n: Math.floor(s / 60) });
  if (s < 86400) return t("time.playedHoursAgo", { n: Math.floor(s / 3600) });
  const d = Math.floor(s / 86400);
  return d === 1 ? t("time.playedYesterday") : t("time.playedDaysAgo", { count: d });
}

/** "Downloading libraries" for a launch stage (the stage id itself when unknown). */
export const stageLabel = (stage: string): string =>
  stage in STAGES ? t(`stage.${stage as keyof typeof STAGES}`) : stage;
const STAGES = { metadata: 1, java: 1, loader: 1, libraries: 1, assets: 1, natives: 1, done: 1, horizon: 1, prepare: 1, native: 1, mods: 1 } as const;
