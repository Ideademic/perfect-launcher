// Thin typed wrapper around Tauri commands. In a plain browser (vite dev
// without Tauri) a mock backend is used so the UI can be developed alone.
import { invoke as tauriInvoke, convertFileSrc, type InvokeArgs } from "@tauri-apps/api/core";
import { listen as tauriListen } from "@tauri-apps/api/event";
import { t } from "./i18n/index.svelte";
// The mock is only loaded in a plain browser, so the app never ships it in its startup code.
const mock = () => import("./mock").then((m) => m.mock);

/** "horizon" is Horizon (playhorizon.dev), a separate game run like a loader; its version is a Horizon build id. */
export type LoaderKind = "vanilla" | "fabric" | "quilt" | "forge" | "neoforge" | "horizon";
/** Which game content is for. Java and Horizon content never mix, except that Java resource packs also work in Horizon. */
export type Platform = "java" | "horizon";
export const platformOf = (l: LoaderKind): Platform => (l === "horizon" ? "horizon" : "java");
export interface Loader { kind: LoaderKind; version: string | null }
export interface Instance {
  id: string; name: string; minecraft: string; loader: Loader;
  memory_mb: number | null; java_path: string | null; jvm_args: string[];
  icon: string | null; created: string | null; last_played: string | null; source: string | null;
  /** Game window size for this instance; null uses the global setting. */
  resolution: [number, number] | null;
  /** Total time played and the last session's length, in seconds. */
  playtime_secs: number; last_session_secs: number | null;
  /** Pinned to the top of the Library. */
  pinned: boolean;
  /** The last symbol icon and the last picture icon, kept while another icon is shown. */
  symbol_icon: string | null; picture_icon: string | null;
}
/** World backups an instance has (asked about when it's deleted). */
export interface BackupInfo { count: number; size: number }
export interface Settings {
  accent: string; scheme: "light" | "dark" | "auto";
  /** Animations and contrast; "system" follows the OS (prefers-reduced-motion, prefers-contrast). */
  motion: "system" | "reduced" | "full"; contrast: "system" | "standard" | "high";
  memory_mb: number; concurrency: number;
  show_snapshots: boolean; close_on_launch: boolean; java_path: string | null; auto_download_java: boolean; jvm_args: string[];
  resolution: [number, number] | null; client_id: string | null;
  /** Look for a new Perfect Launcher version on startup. */
  auto_check_updates: boolean;
  /** UI language ("es-419"); null follows the system. */
  language: string | null;
  /** Sharing: Nostr relays and Blossom servers (Settings → Sharing → Advanced). */
  share_relays: string[]; share_servers: string[];
  /** Check mods for problems the loader would refuse before each launch (Settings → Game). */
  check_mods_before_launch: boolean;
  /** Inbox categories that don't show in the inbox (Settings → General → Inbox). */
  inbox_muted: InboxCategory[];
}
export interface SystemJava { path: string; home: string; major: number; version: string; vendor: string | null; arch: string; source: string }
/** Launch failed because no installed Java fits; offer to download Mojang's. */
export interface NeedsJava { instance: string; major: number; component: string; intel: boolean; minecraft: string }
export interface AccountSummary { uuid: string; name: string; skin_url: string | null }
export interface AccountList { active: string | null; accounts: AccountSummary[] }
export interface DeviceCode { device_code: string; user_code: string; verification_uri: string; expires_in: number; interval: number; message: string | null }
export interface VersionItem { id: string; kind: string; release_time: string }
export interface LoaderVersionItem { version: string; pre: boolean }
/** The order loaders are offered in everywhere. */
export const LOADER_ORDER: LoaderKind[] = ["vanilla", "fabric", "neoforge", "quilt", "forge", "horizon"];
/** The Java loaders (what Java content filters by). */
export const JAVA_LOADERS: LoaderKind[] = LOADER_ORDER.filter((l) => l !== "horizon");
/** "snapshot" covers snapshots, pre-releases, release candidates and April Fools versions. */
export function versionNote(v: VersionItem): string {
  if (v.kind === "release") return "";
  if (v.kind === "old_beta") return t("versionNote.beta");
  if (v.kind === "old_alpha") return t("versionNote.alpha");
  if (v.release_time.slice(5, 10) === "04-01" || /^\d\dw\d\d[a-z]{2,}/.test(v.id) || /shareware|^1\.rv/i.test(v.id)) return t("versionNote.aprilFools");
  if (/-pre|pre-release/i.test(v.id)) return t("versionNote.preRelease");
  if (/-rc/i.test(v.id)) return t("versionNote.releaseCandidate");
  return t("versionNote.snapshot");
}
export interface LaunchProgress { instance: string; stage: string; done: number; total: number }
export interface GameLog { instance: string; line: string }
export interface GameExit { instance: string; code: number | null; crashed: boolean; crash: CrashInfo | null }
/** A mod that likely caused a crash. `path` is "" when it isn't an enabled mod of the instance. */
export interface Suspect { path: string; title: string; reason: string; confidence: "high" | "medium" | "low" }
/** What the crash helper found. `file` is relative to the game folder. */
export interface CrashInfo { file: string | null; kind: "game" | "native" | "launch" | "unknown"; summary: string; suspects: Suspect[]; details: string[] }
export interface CrashFile { path: string; text: string }

/** "modrinth", "curseforge", or "custom:<id>" for a custom source (Settings → Sources). */
/** "horizon" is Horizon's mod registry ("Horizon Mods"). */
export type Source = "modrinth" | "curseforge" | "horizon" | `custom:${string}`;
export type HostKind = "github" | "gitlab" | "gitea" | "plain";
export interface SourceProblem { level: "error" | "warning"; file: string; message: string }
/** What's cached about a custom source. Times are RFC 3339. */
export interface SourceStatus { description: string; refreshed: string | null; checked: string | null; error: string | null; projects: number; problems: SourceProblem[] }
/** An entry of Settings → Sources (in priority order). `key` is the Source value; the API key itself never leaves Rust. */
export interface SourceInfo {
  id: string; name: string; color: string; enabled: boolean; url?: string | null; git_ref?: string | null; host?: HostKind | null;
  /** Renamed / recolored in Settings: no longer follows source.json. */
  renamed?: boolean; recolored?: boolean;
  key: Source; builtin: boolean; has_key: boolean; host_label: string | null; page: string | null; status: SourceStatus | null;
  /** Which games its content is for (a custom source can have both). */
  platforms?: Platform[];
}
/** A custom source named by a pack (perfectlauncher.json): enough to add it. Never a key. */
export interface PackSource { id: string; name: string; url: string; git_ref?: string | null; host?: HostKind | null; files: string[] }
/** A pack file an import couldn't download; waits to be tried again or removed. */
export interface Pending { path: string; urls: string[]; sha1: string | null; sha512: string | null; size: number | null; source: PackSource | null; error: string }
export type Kind = "mod" | "modpack" | "resourcepack" | "shader" | "datapack";
/** Material Symbol for a kind of content, when it has no icon of its own. */
export const kindIcon = (k: string) => (k === "mod" ? "extension" : k === "shader" ? "wb_sunny" : k === "datapack" ? "dataset" : k === "modpack" ? "deployed_code" : "palette");
/** The game-dir folder a kind of content goes in (Horizon's mods: horizon-mods). */
export const kindFolder = (k: string, platform: Platform = "java") =>
  (k === "resourcepack" ? "resourcepacks" : k === "shader" ? "shaderpacks" : k === "datapack" ? "datapacks" : platform === "horizon" ? "horizon-mods" : "mods");
export type SearchSort = "relevance" | "downloads" | "updated";
/** `sources`: only these sources' results (null: all enabled). `categories`: tags per Source key; a source's
 *  results must have all of its tags, and once any tag is picked only sources with tags are searched. */
export interface SearchQuery {
  text: string; kind: Kind; minecraft: string | null; loader: LoaderKind | null; offset: number; limit: number; sort?: SearchSort;
  sources?: Source[] | null; categories?: Partial<Record<Source, string[]>>;
  /** Java or Horizon content (Browse's pill). */
  platform?: Platform;
}
/** A tag to filter by. `id` is what search takes; `group` heads tags of one kind ("features", a parent category). */
export interface Category { id: string; name: string; group: string | null }
export interface SourceCategories { source: Source; categories: Category[] }
export interface CategoryList { sources: SourceCategories[]; notices: string[] }
/** Markdown (Modrinth, custom sources) or HTML (CurseForge), not yet sanitized. */
export interface RichText { text: string; format: "markdown" | "html" }
export interface GalleryImage { url: string; thumbnail: string; title: string; description: string }
export interface ProjectLink { kind: "website" | "source" | "issues" | "wiki" | "discord" | "donation"; url: string }
/** A project page from one source: Modrinth when the project is there, else CurseForge, else a custom source. */
export interface ProjectPage {
  source: Source; id: string; slug: string; title: string; summary: string; author: string; icon: string | null;
  body: string; body_format: "markdown" | "html"; gallery: GalleryImage[]; links: ProjectLink[]; categories: string[];
  downloads: number; followers: number | null; published: string; updated: string;
  license: { id: string; name: string; url: string | null } | null; client_side: string | null; server_side: string | null; notices: string[];
}
/** For one instance: the version it would get (null: none fits) and what it has installed. */
export interface InstanceFit { instance: string; file: FileRef | null; installed: { source: Source; version_id: string; version_name: string } | null }
export interface Compatibility { instances: InstanceFit[]; versions: FileRef[]; notices: string[] }
/** Untracked files that were identified on Modrinth or CurseForge (now tracked). */
export interface Identified { items: InstalledItem[]; notices: string[] }
/** A dropped file: `kind` is what's inside, or null with `could_be` when that's unclear. */
export interface Dropped { path: string; name: string; kind: Kind | null; could_be: Kind[] }
export interface AddResult { added: string[]; problems: string[] }
/** The same project on another platform. */
export interface HitRef { source: Source; id: string; slug: string; url: string; downloads: number }
/** `others` is non-empty when the project is on both platforms; `downloads` is then the sum. */
export interface Hit { source: Source; id: string; slug: string; title: string; summary: string; author: string; icon: string | null; downloads: number; url: string; others: HitRef[];
  /** Java or Horizon content. */
  platform?: Platform;
  /** A Horizon native mod: the game is built with it before it runs (one time, takes a while). */
  native?: boolean }
export interface ProjectRef { source: Source; id: string }
export interface FileRef {
  source: Source; project_id: string; version_id: string; version_name: string; filename: string;
  url: string | null; sha1: string | null; size: number | null; required_deps: string[]; page: string;
  published: string; game_versions: string[]; loaders: string[]; sha512?: string | null; external_deps?: ProjectRef[];
  sha256?: string | null; native?: boolean;
}
export interface VersionList { versions: FileRef[]; notices: string[] }
/** Which page of a project's versions to show (`sources` empty: every one in `refs`). */
export interface VersionQuery { refs: ProjectRef[]; kind: Kind; minecraft: string | null; loader: LoaderKind | null; sources: Source[]; page: number; per_page: number }
/** One page of versions, newest first. `total` is an estimate until `total_exact` (CurseForge arrives 50 at a time);
 *  `game_versions`/`loaders` are every one the project names, complete only when `options_complete`. */
export interface VersionPage {
  versions: FileRef[]; page: number; per_page: number; total: number; total_exact: boolean; has_more: boolean; notices: string[];
  game_versions: string[]; loaders: string[]; options_complete: boolean;
}
/** `has_more`: a source has results after this page. */
export interface SearchResults { hits: Hit[]; total: number; has_more: boolean; notices: string[] }
/** `requires`: project ids (on `source`) the installed version needs. */
export interface InstalledItem { source: Source; project_id: string; version_id: string; version_name: string; title: string; kind: Kind; path: string; dependency: boolean; locked: boolean; icon?: string | null; requires: string[];
  /** The person's own version of a project the instance's modpack also has: the pack's file stays beside it, disabled. */
  over_pack?: boolean }
export interface LocalFile { name: string; kind: Kind; path: string }
export interface ContentList { items: InstalledItem[]; local: LocalFile[]; pending: Pending[] }
export interface Update { source: Source; project_id: string; title: string; current: string; latest: string; kind?: Kind }
/** `required_by`: content path → titles of enabled items needing it. `orphans`: dependencies nothing needs any more. */
export interface DepInfo { required_by: Record<string, string[]>; orphans: InstalledItem[] }
/** The pack a modpack instance came from. `latest` is set when a newer version fits the instance's loader. */
export interface PackStatus {
  source: Source; project: string; title: string; icon: string | null; url: string;
  current_id: string | null; current: string; latest: FileRef | null; recorded: boolean;
}
/** What a modpack instance's pack installed (current content paths, ".disabled" included): it updates with the pack only and
 *  can be disabled but not removed. `recorded` is false for instances imported before the launcher kept a list of the pack's files. */
export interface PackContent { paths: string[]; recorded: boolean }
/** What a pack update did. `kept_changes`: config files the person edited, left alone. */
export interface PackUpdateResult {
  instance: Instance; from: string; to: string; changed: number; removed: string[]; kept_changes: string[];
  locked: string[]; notes: string[]; manual: ManualDownload[];
}
export interface UpdateCheck { updates: Update[]; notices: string[] }
export interface ManualDownload { name: string; url: string }
export interface UpdateResult { updated: Update[]; notices: string[]; manual: ManualDownload[] }
/** `pending`: files that couldn't be downloaded (the instance was made anyway); `missing_sources`: custom sources the pack uses that aren't added. */
/** `notes`: what changed on the way in, as sentences (e.g. a Horizon build this computer can't get, so another one). */
export interface ImportResult { instance: Instance; manual: ManualDownload[]; pending: Pending[]; missing_sources: PackSource[]; notes: string[] }
/** What a Horizon modpack (.hpack) export asks for. */
export interface HpackOptions { name: string; version: string; description: string }
/** A config or other file in the game folder that can go into an exported pack. */
export interface ExportFile { path: string; size: number; selected: boolean }
/** What happens to a content item in an exported pack: a download link, the file itself in overrides/, or left out. */
export type ExportChoice = "reference" | "file" | "skip";
/** A section of the export dialog: a source (`key` is its Source) or "local" (the person's own files). */
export interface ExportSection { key: string; name: string; choice: ExportChoice; choices: ExportChoice[] }
/** A content file; `section` is its section's key. */
export interface ExportItem { path: string; title: string; kind: Kind; section: string; choice: ExportChoice }
export interface ExportOptions { name: string; version: string; files: ExportFile[]; sections: ExportSection[]; items: ExportItem[] }
export interface ExportSelection { name: string; version: string; files: string[]; sections: Record<string, ExportChoice>; items: Record<string, ExportChoice> }
/** Left out of an exported pack (e.g. the CurseForge author blocks other apps). */
export interface Skipped { title: string; reason: string; url: string | null }
export interface Exported { path: string; size: number; skipped: Skipped[] }
/** Changing an instance's version: update to `to_version`, keep, disable (nothing fits), or unknown (left as is). */
export type RetargetAction = "update" | "keep" | "disable" | "unknown";
export interface RetargetTarget { minecraft: string; loader: Loader }
export interface RetargetItem {
  title: string; source: Source | null; project_id: string; kind: Kind; path: string; current: string; action: RetargetAction;
  to_version_id: string | null; to_version: string | null; locked: boolean; dependency: boolean; disabled: boolean; note: string | null;
}
export interface RetargetPlan { target: RetargetTarget; items: RetargetItem[]; warnings: string[] }
/** `copy`: change a copy and leave the original; `remove_incompatible`: delete instead of disable. */
export interface RetargetOptions { copy: boolean; remove_incompatible: boolean }
export interface RetargetResult {
  instance: Instance; updated: { title: string; from: string; to: string }[]; kept: number; disabled: string[]; removed: string[];
  unknown: number; failed: { title: string; error: string }[]; manual: ManualDownload[]; notices: string[];
}
/** Stages: "copy", "check", "update", "disable", "save". */
export interface RetargetProgress { instance: string; stage: string; done: number; total: number }
/** Classic = Steve (4px arms), Slim = Alex (3px arms). */
export type SkinVariant = "classic" | "slim";
/** A skin in the local library; `data` is the PNG as a data: URL. */
export interface LibrarySkin { id: string; name: string; variant: SkinVariant; added: string; data: string }
/** `alias` is set for one of Minecraft's default skins. */
export interface CurrentSkin { data: string | null; variant: SkinVariant; alias: string | null; sha1: string | null }
/** One of Minecraft's default skins (Steve, Alex, Ari, Efe, Kai, Makena, Noor, Sunny, Zuri), read from a client jar. */
export interface DefaultSkin { name: string; variant: SkinVariant; sha1: string; data: string }
export interface CapeItem { id: string; alias: string | null; active: boolean; data: string | null }
/** The live Minecraft profile of an account, plus the library. `current` is the library id of the current skin. */
export interface SkinView { uuid: string; name: string; skin: CurrentSkin | null; capes: CapeItem[]; current: string | null; library: LibrarySkin[] }
export interface SkinFile { name: string; data: string }

/** Launch straight into a world (its folder name) or a server ("host[:port]"). */
export interface QuickPlay { kind: "singleplayer" | "multiplayer"; target: string }
/** A world in `saves/`. Times are Unix milliseconds; `icon` is an absolute path (see `assetUrl`). */
export interface World {
  folder: string; name: string; game_mode: "survival" | "creative" | "adventure" | "spectator" | "hardcore";
  last_played: number | null; size: number; icon: string | null; version: string | null; cheats: boolean;
}
export interface WorldBackup { file: string; created: number; size: number }
/** A data pack in the instance's `datapacks/` folder and/or the world's. */
export interface DataPack { name: string; in_instance: boolean; in_world: boolean }
/** An entry of servers.dat. `icon` is base64 PNG. */
export interface Server { name: string; ip: string; icon: string | null; accept_textures: boolean | null }
/** Edits name the server by index and its current address, so a stale list is caught. */
export type ServerEdit =
  | { op: "add"; name: string; ip: string }
  | { op: "edit"; index: number; ip: string; new_name: string; new_ip: string }
  | { op: "remove"; index: number; ip: string }
  | { op: "move"; index: number; ip: string; by: number };
export interface Screenshot { name: string; path: string; modified: number; size: number }

/** Where shortcuts can go on this system; `icon_size` is the PNG size to render the icon at. */
export interface ShortcutOptions { destinations: { id: string; label: string }[]; icon_size: number }

// ---------- Perfect Source Tool (src-tauri/src/source_tool.rs; engine in content/custom/publish.rs) ----------
/** The account of the tool's GitHub token. `scopes` is null for fine-grained tokens. */
export interface ToolAccount { login: string; name: string | null; avatar_url: string | null; html_url: string | null; scopes: string[] | null }
export interface GhRepo {
  full_name: string; name: string; private: boolean; description: string | null; default_branch: string; html_url: string;
  permissions: { admin: boolean; push: boolean; pull: boolean }; pushed_at: string | null;
}
export interface ToolRecent { repo: string; files_repo: string; branch: string }
/** source.json (unknown fields are kept). */
export interface SourceMetaDoc { format: number; name: string; description: string; color?: string | null; homepage?: string | null; [k: string]: unknown }
export interface LicenseDoc { id: string; name: string; url: string | null }
/** projects/<id>.json (unknown fields are kept). */
export interface ProjectDoc {
  id: string; slug: string; title: string; description: string; body: string; project_type: string; categories: string[];
  loaders: string[]; game_versions: string[]; icon_url: string | null; downloads: number; author: string;
  source_url: string | null; wiki_url: string | null; issues_url: string | null; discord_url?: string | null;
  client_side?: string | null; server_side?: string | null; license?: LicenseDoc | null; published: string; updated: string;
  /** "horizon" for Horizon projects; missing or "java": Java Edition. */
  platform?: string | null;
  [k: string]: unknown;
}
export interface VersionFileDoc { url: string; filename: string; primary: boolean; size: number; hashes: { sha1: string | null; sha512: string | null; sha256?: string | null } }
/** `source`: "modrinth", "curseforge" or null for this source. */
export interface DependencyDoc { project_id: string | null; version_id: string | null; file_name: string | null; dependency_type: string; source: string | null }
export interface VersionDoc {
  id: string; project_id: string; name: string; version_number: string; changelog: string; game_versions: string[]; loaders: string[];
  version_type: string; date_published: string; dependencies: DependencyDoc[]; files: VersionFileDoc[]; [k: string]: unknown;
}
/** `icon` is a URL to show (repository icons come as data: URLs); `broken` says why the files couldn't be read. */
export interface DraftProject { project: ProjectDoc; versions: VersionDoc[]; date_modified: string; icon: string | null; broken: string | null }
/** Why an unsaved change can't be replayed on GitHub's source. `can_keep`: GitHub changed the same thing, and
 *  "Keep mine" puts this change on top; false: only discarding it helps. */
export interface ToolConflict { reason: string; can_keep: boolean }
/** An unsaved change (content/custom/drafts.rs). `state` is for the project list's dots. */
export interface PendingChange {
  id: string; at: string; message: string; kind: ToolEdit["kind"]; project: string | null; version: string | null;
  state: "new" | "modified" | "deleted"; assets: string[]; assets_to_delete: string[]; conflict: ToolConflict | null;
}
/** An open source. `head` is the commit it's as of ("" for an empty repository); `draft` has the unsaved `changes` in it. */
export interface ToolSource {
  repo: string; branch: string; head: string; private: boolean; page: string; files_repo: string;
  draft: { meta: SourceMetaDoc; projects: DraftProject[]; initialized: boolean }; problems: SourceProblem[];
  changes: PendingChange[]; conflicts: number;
}
/** A repository's branch with unsaved changes on this computer. */
export interface ToolDraftSummary { repo: string; branch: string; changes: number }
/** `staged` false: the edit would add `problems` (errors), nothing was staged. `deleted`: release files deleted now (only the draft used them). */
export interface ToolStaged { staged: boolean; problems: SourceProblem[]; message: string; project: string | null; source: ToolSource; deleted: number }
/** `done` false: `dependents` can't apply without the change, nothing was discarded (ask, then discard with `cascade`). */
export interface ToolDiscarded { done: boolean; dependents: PendingChange[]; source: ToolSource; deleted: number }
/** `saved` false: the changes together would add `problems`, nothing was committed. */
export interface ToolCommitted { saved: boolean; problems: SourceProblem[]; message: string; source: ToolSource; deleted: number; delete_error: string | null }
export type ToolEdit =
  | { kind: "init" | "source"; meta: SourceMetaDoc }
  | { kind: "project"; project: ProjectDoc; is_new: boolean }
  | { kind: "delete_project"; id: string }
  | { kind: "version"; project_id: string; version: VersionDoc; original_id: string | null }
  | { kind: "delete_version"; project_id: string; version_id: string };
/** `saved` false: the edit would add `problems` (errors), nothing was written. */
export interface ToolSaved { saved: boolean; problems: SourceProblem[]; message: string; project: string | null; source: ToolSource }
export interface GhAsset { id: number; name: string; size: number; browser_download_url: string }
export interface GhRelease { id: number; tag_name: string; name: string | null; draft: boolean; prerelease: boolean; html_url: string; upload_url: string; created_at: string | null; assets: GhAsset[] }
export interface GhCommit { sha: string; message: string; author: string; date: string; html_url: string }
export interface SuggestedDep { source: string | null; project_id: string; title: string; dependency_type: string }
/** What Perfect Source Tool read from a file. `game_versions` are oldest first. */
export interface FileInfo {
  path: string; filename: string; size: number; sha1: string; sha512: string; project_type: string | null; mod_id: string | null;
  name: string | null; version_number: string | null; description: string | null; loaders: string[]; game_versions: string[];
  requirement: string | null; depends: string[]; suggested: SuggestedDep[]; pack_files: number | null; icon: string | null; notes: string[];
  /** Horizon content: `platform` "horizon", `native` for native mods, checked by `sha256`. */
  sha256?: string; platform?: string | null; native?: boolean;
}
export interface FileCheck { project: string; filename: string; ok: boolean; error: string | null }
/** The source as Perfect Launcher reads it ("Preview as a friend"). */
export interface SourcePreview { name: string; description: string; projects: number; versions: number; problems: SourceProblem[]; error: string | null; files: FileCheck[] }
export interface UploadProgress { name: string; done: number; total: number }
/** The error a save gives when the source changed on GitHub since it was loaded. */
export const SOURCE_CHANGED = "SOURCE_CHANGED";

// ---------- Horizon (src-tauri/src/horizon_cmds.rs; engine in launcher_core::horizon) ----------
/** A Horizon game build. `online`: Horizon still offers it for this computer; `downloaded`: kept on this computer. */
export interface HorizonBuild { id: string; title: string; date: string; downloaded: boolean; online: boolean }
export interface HorizonBuildList { minecraft: string; builds: HorizonBuild[]; platform_supported: boolean; notices: string[] }
export interface NativeMod { id: string; title: string; path: string; horizon: string; mixins: string; sha256: string }
export interface Prerequisites { ok: boolean; missing: string[]; advice: string; action: "xcode-select" | null; sandboxed: boolean }
/** An instance's enabled native mods: `built` when a build with exactly them on its Horizon build exists (`left_out`: mods
 *  that build left out, made for another Horizon); `consented` when the person agreed to build and run them as they are now. */
export interface NativeStatus {
  mods: NativeMod[]; built: boolean; left_out: string[]; prerequisites: Prerequisites; consented: boolean; disk: number;
  /** About how long a build takes here, and how long the ready one took (seconds). */
  estimate_secs: number; last_secs: number | null;
  /** Horizon's build tools / their Rust are downloaded already; a build of this instance is running. */
  tools: boolean; rust: boolean; building: boolean;
}
/** A finished native build. */
export interface NativeBuilt { key: string; base: string; tag: string; mods: string[]; left_out: string[]; secs: number; tool: string; built: string }
/** A native build's progress (`native-progress`): Horizon's own words for the step, and how far the whole build is (0–1). */
export interface NativeProgress { instance: string; step: "rust" | "tools" | "compile" | "install" | "done" | "other"; label: string; fraction: number | null }
export interface HorizonStatus { build: string; title: string; downloaded: boolean; newer: HorizonBuild | null; native: NativeStatus }
/** "nightly-2026-11-22-f1bb66f" → "Nightly 2026-11-22 · f1bb66f". */
export function buildLabel(id: string | null): string {
  const m = /^nightly-(\d{4}-\d{2}-\d{2})-([0-9a-f]+)$/.exec(id ?? "");
  return m ? `Nightly ${m[1]} · ${m[2]}` : id ?? "";
}
/** The launch error asking for a native mod build first ("NEEDS_NATIVE_BUILD:<instance>"). */
export const parseNeedsNativeBuild = (err: unknown): string | null => /^NEEDS_NATIVE_BUILD:(.+)$/.exec(String(err))?.[1] ?? null;
export const NEEDS_NATIVE_CONSENT = "NEEDS_NATIVE_CONSENT";
/** A Rust found on this computer (`origin`: "rustup", "homebrew", "system" or "other"; `path`: its sysroot). */
export interface RustFound { version: string; origin: string; path: string }
/** What a native build needs before Horizon's build tools may download Rust (`NEEDS_RUST:<json>`): the pinned version, its
 *  download size (`mingw`: with Windows' MinGW), the unpacked size where measured, and the Rusts found here that can't be used. */
export interface RustNeed { version: string; target: string; download_bytes: number; disk_bytes: number | null; mingw: boolean; found: RustFound[] }
export const parseNeedsRust = (err: unknown): RustNeed | null => {
  const s = String(err);
  if (!s.startsWith("NEEDS_RUST:")) return null;
  try { return JSON.parse(s.slice("NEEDS_RUST:".length)) as RustNeed; } catch { return null; }
};
/** Disk used by what Perfect Launcher made for native builds, in bytes. `rust` is 0 when it uses the person's own Rust
 *  (`rust_from`) without copying it. */
export interface HorizonStorage {
  tool: number; rust: number; rust_version: string | null; rust_from: RustFound | null; caches: number; builds: number; total: number;
}

export const inTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

function invoke<T>(cmd: string, args?: InvokeArgs): Promise<T> {
  return inTauri ? tauriInvoke<T>(cmd, args) : mock().then((m) => m.invoke<T>(cmd, args));
}

export function listen<T>(event: string, cb: (payload: T) => void): Promise<() => void> {
  return inTauri ? tauriListen<T>(event, (e) => cb(e.payload)) : mock().then((m) => m.listen(event, cb as (p: unknown) => void));
}

export async function openUrl(url: string) {
  if (inTauri) { const { openUrl } = await import("@tauri-apps/plugin-opener"); await openUrl(url); }
  else window.open(url, "_blank");
}
export async function openPath(path: string) {
  if (inTauri) { const { openPath } = await import("@tauri-apps/plugin-opener"); await openPath(path); }
}
/** Show a file selected in Finder / Explorer. */
export async function revealPath(path: string) {
  if (inTauri) { const { revealItemInDir } = await import("@tauri-apps/plugin-opener"); await revealItemInDir(path); }
}
/** URL for a local file under the data dir (asset protocol). The mock already hands out URLs. */
export function assetUrl(path: string): string {
  return inTauri && !/^(https?|data):/.test(path) ? convertFileSrc(path) : path;
}

/** Ask where to save a pack. Null if cancelled. */
export async function pickSavePath(defaultName: string, kind: "mrpack" | "hpack" = "mrpack"): Promise<string | null> {
  if (!inTauri) return `~/Downloads/${defaultName}`;
  const { save } = await import("@tauri-apps/plugin-dialog");
  const filter = kind === "hpack" ? { name: t("fileDialog.horizonPack"), extensions: ["hpack"] } : { name: t("fileDialog.modrinthPack"), extensions: ["mrpack"] };
  return save({ defaultPath: defaultName, filters: [filter] });
}
/** Ask for a skin PNG. Null if cancelled. */
export async function pickSkinFile(): Promise<string | null> {
  if (!inTauri) return "~/Downloads/My Skin.png";
  const { open } = await import("@tauri-apps/plugin-dialog");
  const r = await open({ multiple: false, directory: false, filters: [{ name: t("fileDialog.skinPng"), extensions: ["png"] }] });
  return typeof r === "string" ? r : null;
}
/** Ask for a Java program (or folder). Null if cancelled. */
export async function pickJavaPath(): Promise<string | null> {
  if (!inTauri) return "/Library/Java/JavaVirtualMachines/zulu-17.jdk/Contents/Home/bin/java";
  const { open } = await import("@tauri-apps/plugin-dialog");
  const r = await open({ multiple: false, directory: false, title: t("fileDialog.chooseJava") });
  return typeof r === "string" ? r : null;
}
/** Ask for files to add as a version (jar, zip, mrpack). In the browser mock, a file input. */
export async function pickVersionFiles(): Promise<string[]> {
  if (!inTauri) return (await import("./mockSourceTool")).pickMockFiles(".jar,.zip,.mrpack");
  const { open } = await import("@tauri-apps/plugin-dialog");
  const r = await open({ multiple: true, directory: false, filters: [{ name: t("fileDialog.versionFiles"), extensions: ["jar", "zip", "mrpack", "hmod", "hshader"] }] });
  return Array.isArray(r) ? r : typeof r === "string" ? [r] : [];
}
/** Ask for a modpack file to import. Null if cancelled. */
export async function pickPackFile(): Promise<string | null> {
  if (!inTauri) return "~/Downloads/Some Pack.mrpack";
  const { open } = await import("@tauri-apps/plugin-dialog");
  const r = await open({ multiple: false, directory: false, filters: [{ name: t("fileDialog.modpack"), extensions: ["mrpack", "zip", "hpack"] }] });
  return typeof r === "string" ? r : null;
}

export const api = {
  getSettings: () => invoke<Settings>("get_settings"),
  setSettings: (settings: Settings) => invoke<void>("set_settings", { settings }),
  dataDir: () => invoke<string>("data_dir"),
  listVersions: () => invoke<VersionItem[]>("list_versions"),
  /** Newest first; `pre` marks betas/alphas/release candidates (and Forge builds before a recommended one). */
  /** "auto": updates itself; "flatpak" / "package": updated by Flatpak or the package manager (Linux). */
  selfUpdateMode: () => invoke<"auto" | "flatpak" | "package">("self_update_mode"),
  loaderVersions: (kind: LoaderKind, minecraft: string) => invoke<LoaderVersionItem[]>("loader_versions", { kind, minecraft }),
  listInstances: () => invoke<Instance[]>("list_instances"),
  createInstance: (name: string, minecraft: string, loader: Loader, icon: string | null = null) => invoke<Instance>("create_instance", { name, minecraft, loader, icon }),
  updateInstance: (instance: Instance) => invoke<void>("update_instance", { instance }),
  /** Moves it to the Trash. Backups are deleted too with `deleteBackups`, else kept aside as `<id>-deleted-<time>`. */
  deleteInstance: (id: string, deleteBackups = false) => invoke<void>("delete_instance", { id, deleteBackups }),
  instanceBackups: (id: string) => invoke<BackupInfo>("instance_backups", { id }),
  /** Installed memory in MB (0 when unknown). */
  systemMemory: () => invoke<number>("system_memory"),
  instanceFolder: (id: string) => invoke<string>("instance_folder", { id }),
  setInstanceImage: (id: string, pngBase64: string) => invoke<Instance>("set_instance_image", { id, pngBase64 }),
  /** The picture of `icon` ("image:<file>": the current or last picture), or of the current icon. */
  instanceImage: (id: string, icon: string | null = null) => invoke<string | null>("instance_image", { id, icon }),
  listAccounts: () => invoke<AccountList>("list_accounts"),
  beginSignIn: () => invoke<DeviceCode>("begin_sign_in"),
  finishSignIn: (code: DeviceCode) => invoke<AccountList>("finish_sign_in", { code }),
  setActiveAccount: (uuid: string) => invoke<AccountList>("set_active_account", { uuid }),
  removeAccount: (uuid: string) => invoke<AccountList>("remove_account", { uuid }),
  runningInstances: () => invoke<string[]>("running_instances"),
  /** Start an instance. Rejects with MOD_PROBLEMS:… (see parseModProblems) unless `skipCheck`, NEEDS_JAVA:…, NEEDS_NATIVE_BUILD:… or a sentence. */
  launch: (id: string, quickPlay: QuickPlay | null = null, skipCheck = false) => invoke<void>("launch_instance", { id, quickPlay, skipCheck }),
  /** Check an instance's enabled mods now. */
  modProblems: (id: string) => invoke<ModProblems>("mod_problems", { id }),
  /** "Don't ask again" for this set of problems (`key` is the report's set_key). */
  dismissModProblems: (id: string, key: string) => invoke<void>("dismiss_mod_problems", { id, key }),
  /** Projects for missing mod ids, from the enabled sources in priority order (ids not found are left out). */
  findMissingMods: (id: string, ids: string[]) => invoke<FoundMod[]>("find_missing_mods", { id, ids }),

  // ---------- inbox (src-tauri/src/inbox_cmds.rs; never system notifications) ----------
  inboxGet: () => invoke<InboxFile>("inbox_get"),
  /** Record an event; changes are announced as `inbox-changed`. */
  inboxAdd: (kind: string, category: InboxCategory, params: Record<string, string | number> = {}) => invoke<InboxEvent>("inbox_add", { kind, category, params }),
  inboxMark: (keys: string[]) => invoke<void>("inbox_mark", { keys }),
  inboxDismiss: (keys: string[]) => invoke<void>("inbox_dismiss", { keys }),
  /** Remove every event and the derived items now showing (`keys`). */
  inboxClear: (keys: string[]) => invoke<void>("inbox_clear", { keys }),
  /** Forget read/dismissed marks of derived items not in `liveKeys`. */
  inboxPrune: (liveKeys: string[]) => invoke<void>("inbox_prune", { liveKeys }),
  /** Ask the game to quit; `force` kills it (for a game that doesn't respond). */
  stop: (id: string, force = false) => invoke<void>("stop_instance", { id, force }),
  listSystemJavas: () => invoke<SystemJava[]>("list_system_javas"),
  /** Check a Java the person picked (program, home folder or .jdk); rejects with a sentence when it isn't one. */
  checkJava: (path: string) => invoke<SystemJava>("check_java", { path }),
  installJava: (instance: string, component: string, intel: boolean) => invoke<void>("install_java", { instance, component, intel }),
  search: (query: SearchQuery) => invoke<SearchResults>("search_content", { query }),
  listContent: (id: string) => invoke<ContentList>("list_content", { id }),
  checkUpdates: (id: string) => invoke<UpdateCheck>("check_updates", { id }),
  /** Update one project, or everything not locked when `source`/`project` are left out. */
  updateContent: (id: string, source: Source | null = null, project: string | null = null) => invoke<UpdateResult>("update_content", { id, source, project }),
  setContentLocked: (id: string, source: Source, project: string, locked: boolean) => invoke<void>("set_content_locked", { id, source, project, locked }),
  /** `version` picks a specific version (newest compatible when null); `others` are the same project on the other platform, replaced if installed. */
  installContent: (id: string, source: Source, project: string, title: string, kind: Kind, version: string | null = null, others: ProjectRef[] = []) =>
    invoke<ManualDownload[]>("install_content", { id, source, project, title, kind, version, others }),
  /** Versions from every platform in `refs`, newest first; only ones that fit instance `id` when given,
   *  else ones for `minecraft` and/or `loader` when given. */
  contentVersions: (id: string | null, kind: Kind, refs: ProjectRef[], minecraft: string | null = null, loader: LoaderKind | null = null) =>
    invoke<VersionList>("content_versions", { id, kind, refs, minecraft, loader }),
  /** Tags each enabled source has for `kind` (cached). */
  contentCategories: (kind: Kind) => invoke<CategoryList>("content_categories", { kind }),
  /** A project's page (Modrinth first, then CurseForge, then custom sources). */
  projectDetails: (kind: Kind, refs: ProjectRef[]) => invoke<ProjectPage>("project_details", { kind, refs }),
  /** A version's changelog, or null. */
  versionChangelog: (source: Source, project: string, version: string) => invoke<RichText | null>("version_changelog", { source, project, version }),
  /** Every instance with the version of the project it would get and what it has; only `version` when given. */
  compatibleInstances: (kind: Kind, refs: ProjectRef[], version: FileRef | null = null) => invoke<Compatibility>("compatible_instances", { kind, refs, version }),
  /** One page of a project's versions (Browse's Versions list); the engine keeps what it fetched for paging and filter changes. */
  contentVersionsPage: (query: VersionQuery) => invoke<VersionPage>("content_versions_page", { query }),
  removeContent: (id: string, source: Source, project: string) => invoke<void>("remove_content", { id, source, project }),
  /** Disable (adds ".disabled") or enable a content file, installed or local; returns its new path. */
  setContentEnabled: (id: string, path: string, enabled: boolean) => invoke<string>("set_content_enabled", { id, path, enabled }),
  /** Delete a content file, installed or local. */
  removeContentFile: (id: string, path: string) => invoke<void>("remove_content_file", { id, path }),
  /** Icon URL (https: or data:) per content path; files without an icon are left out. */
  contentIcons: (id: string) => invoke<Record<string, string>>("content_icons", { id }),
  installModpack: (source: Source, project: string, version: string | null = null) => invoke<ImportResult>("install_modpack", { source, project, version }),
  importModpackFile: (path: string) => invoke<ImportResult>("import_modpack_file", { path }),
  exportOptions: (id: string) => invoke<ExportOptions>("export_options", { id }),
  /** Build a .mrpack at `path`. `symbolPng`: the symbol icon rendered as base64 PNG, for the pack's icon.png.
   *  The pack also carries perfectlauncher.json (+ the picture) so importing restores the icon exactly. */
  exportMrpack: (id: string, selection: ExportSelection, path: string, symbolPng: string | null = null) =>
    invoke<Exported>("export_mrpack", { id, selection, path, symbolPng }),
  /** Build a Horizon modpack (.hpack) of Horizon instance `id` at `path`: registry mods by id, version and SHA-256, settings and
   *  resource packs as overrides; `skipped` says what Horizon's format can't hold. */
  exportHpack: (id: string, options: HpackOptions, path: string) => invoke<Exported>("export_hpack", { id, options, path }),
  /** What changing instance `id` to another Minecraft version/loader would do to its content. */
  retargetPlan: (id: string, minecraft: string, loader: Loader) => invoke<RetargetPlan>("retarget_plan", { id, minecraft, loader }),
  /** Do it; progress comes as "retarget-progress" events. */
  retargetApply: (id: string, minecraft: string, loader: Loader, options: RetargetOptions) => invoke<RetargetResult>("retarget_apply", { id, minecraft, loader, options }),
  /** Copy an instance with everything in it as "<name> (copy)". */
  duplicateInstance: (id: string) => invoke<Instance>("duplicate_instance", { id }),
  /** Live profile from Minecraft; a current skin missing from the library is added to it. */
  skinProfile: (uuid: string) => invoke<SkinView>("skin_profile", { uuid }),
  skinLibrary: () => invoke<LibrarySkin[]>("skin_library"),
  /** Read and validate a skin PNG for previewing. */
  readSkinFile: (path: string) => invoke<SkinFile>("read_skin_file", { path }),
  addLibrarySkin: (path: string, name: string, variant: SkinVariant) => invoke<LibrarySkin[]>("add_library_skin", { path, name, variant }),
  /** Add a skin file to the library and upload it as the account's skin. */
  applySkinFile: (uuid: string, path: string, name: string, variant: SkinVariant) => invoke<SkinView>("apply_skin_file", { uuid, path, name, variant }),
  applyLibrarySkin: (uuid: string, id: string, variant: SkinVariant) => invoke<SkinView>("apply_library_skin", { uuid, id, variant }),
  renameLibrarySkin: (id: string, name: string) => invoke<LibrarySkin[]>("rename_library_skin", { id, name }),
  deleteLibrarySkin: (id: string) => invoke<LibrarySkin[]>("delete_library_skin", { id }),
  resetSkin: (uuid: string) => invoke<SkinView>("reset_skin", { uuid }),
  /** Minecraft's default skins, Classic and Slim (may download a client jar the first time). */
  defaultSkins: () => invoke<DefaultSkin[]>("default_skins"),
  /** Wear a default skin (uploaded with that arm width). */
  applyDefaultSkin: (uuid: string, name: string, variant: SkinVariant) => invoke<SkinView>("apply_default_skin", { uuid, name, variant }),
  /** Show a cape, or hide it with null. */
  setCape: (uuid: string, cape: string | null) => invoke<SkinView>("set_cape", { uuid, cape }),

  // Worlds, servers and screenshots (src-tauri/src/worlds.rs). `world` is the folder name under saves/.
  listWorlds: (id: string) => invoke<World[]>("list_worlds", { id }),
  worldFolder: (id: string, world: string) => invoke<string>("world_folder", { id, world }),
  backupWorld: (id: string, world: string) => invoke<WorldBackup>("world_backup", { id, world }),
  /** Back up every world; returns how many. */
  backupAllWorlds: (id: string) => invoke<number>("world_backup_all", { id }),
  worldBackups: (id: string, world: string) => invoke<WorldBackup[]>("world_backups", { id, world }),
  /** Replace the world with a backup; the current world is backed up first and that backup returned. */
  restoreWorld: (id: string, world: string, file: string) => invoke<WorldBackup | null>("world_restore", { id, world, file }),
  deleteWorldBackup: (id: string, world: string, file: string) => invoke<void>("world_delete_backup", { id, world, file }),
  /** Returns the copy's folder name. */
  duplicateWorld: (id: string, world: string) => invoke<string>("world_duplicate", { id, world }),
  renameWorld: (id: string, world: string, name: string) => invoke<void>("world_rename", { id, world, name }),
  deleteWorld: (id: string, world: string) => invoke<void>("world_delete", { id, world }),
  worldDatapacks: (id: string, world: string) => invoke<DataPack[]>("world_datapacks", { id, world }),
  setWorldDatapack: (id: string, world: string, name: string, enabled: boolean) => invoke<void>("world_set_datapack", { id, world, name, enabled }),
  instanceDatapacksFolder: (id: string) => invoke<string>("instance_datapacks_folder", { id }),
  listServers: (id: string) => invoke<Server[]>("list_servers", { id }),
  editServers: (id: string, edit: ServerEdit) => invoke<Server[]>("edit_servers", { id, edit }),
  listScreenshots: (id: string) => invoke<Screenshot[]>("list_screenshots", { id }),
  deleteScreenshot: (id: string, name: string) => invoke<void>("delete_screenshot", { id, name }),
  screenshotBytes: (id: string, name: string) => invoke<ArrayBuffer>("screenshot_bytes", { id, name }),
  /** Instance ids asked for by shortcuts (`--launch <id>`) not yet handled. */
  takeLaunchRequests: () => invoke<string[]>("take_launch_requests"),
  shortcutOptions: () => invoke<ShortcutOptions>("shortcut_options"),
  /** Create a shortcut that plays instance `id` through Perfect Launcher; returns its path. */
  createShortcut: (id: string, destination: string, iconPng: string | null) => invoke<string>("create_shortcut", { id, destination, iconPng }),
  revealShortcut: (path: string) => invoke<void>("reveal_shortcut", { path }),
  /** The last crash seen this run (from game-exit). */
  lastCrash: (id: string) => invoke<CrashInfo | null>("last_crash", { id }),
  /** Analyse the instance's newest crash files again; null when there are none. */
  analyzeLastCrash: (id: string) => invoke<CrashInfo | null>("analyze_last_crash", { id }),
  /** A crash file's full path and text (`file` as in CrashInfo). */
  crashFile: (id: string, file: string) => invoke<CrashFile>("crash_file", { id, file }),
  /** What needs what, and unused dependencies. */
  contentDeps: (id: string) => invoke<DepInfo>("content_deps", { id }),
  /** Unused dependencies left behind by removing/disabling something that required `requires`. */
  contentOrphans: (id: string, source: Source, requires: string[]) => invoke<InstalledItem[]>("content_orphans", { id, source, requires }),
  removeContentFiles: (id: string, paths: string[]) => invoke<void>("remove_content_files", { id, paths }),
  /** Identify untracked files on both sites (cached; `force` looks again at ones not found before). */
  identifyContent: (id: string, force = false) => invoke<Identified>("identify_content", { id, force }),
  /** What dropped files and folders are, by what's inside. */
  classifyDropped: (paths: string[]) => invoke<Dropped[]>("classify_dropped", { paths }),
  /** Copy dropped files into the instance's folders for their kinds. */
  addContentFiles: (id: string, files: { path: string; kind: Kind }[]) => invoke<AddResult>("add_content_files", { id, files }),
  /** Updates available per instance id (checked at most once a day unless `force`). */
  updateCounts: (force = false) => invoke<Record<string, number>>("update_counts", { force }),
  /** The game's log from its last session (logs/latest.log), or null. */
  previousLog: (id: string) => invoke<string | null>("previous_log", { id }),
  logsFolder: (id: string) => invoke<string>("logs_folder", { id }),
  /** Null when the instance isn't from a modpack on Modrinth or CurseForge. */
  packStatus: (id: string) => invoke<PackStatus | null>("pack_status", { id }),
  /** Move to `version` of the pack (the newest fitting one when null); older versions downgrade. */
  updatePack: (id: string, version: string | null = null) => invoke<PackUpdateResult>("update_pack", { id, version }),
  /** The pack's own content in a modpack instance (no single updates, no removing; another version goes beside it). */
  packContent: (id: string) => invoke<PackContent>("pack_content", { id }),

  // Settings → Sources (src-tauri/src/sources_cmds.rs). The list order is the priority order.
  listSources: () => invoke<SourceInfo[]>("list_sources"),
  /** Read a repository and add it (last). Rejects with a sentence (not found, needs a key, invalid). */
  addSource: (url: string, gitRef: string | null, host: HostKind | null, name: string | null, color: string | null, apiKey: string | null) =>
    invoke<SourceInfo>("add_source", { url, gitRef, host, name, color, apiKey }),
  updateSource: (id: string, change: { name?: string; color?: string; enabled?: boolean }) =>
    invoke<SourceInfo[]>("update_source", { id, name: change.name ?? null, color: change.color ?? null, enabled: change.enabled ?? null }),
  reorderSources: (ids: string[]) => invoke<SourceInfo[]>("reorder_sources", { ids }),
  /** Save the API key in the keychain (null removes it). */
  setSourceKey: (id: string, apiKey: string | null) => invoke<SourceInfo[]>("set_source_key", { id, apiKey }),
  refreshSource: (id: string) => invoke<SourceInfo>("refresh_source", { id }),
  /** Content installed from it stays, as local files. */
  removeSource: (id: string) => invoke<SourceInfo[]>("remove_source", { id }),
  /** The Source key of a pack's custom source when it's added, else null. */
  hasPackSource: (source: PackSource) => invoke<string | null>("has_pack_source", { source }),
  /** Try an import's failed downloads again (all, or `paths`); returns what's still pending. */
  retryPending: (id: string, paths: string[] | null = null) => invoke<Pending[]>("retry_pending", { id, paths }),
  removePending: (id: string, path: string) => invoke<Pending[]>("remove_pending", { id, path }),

  // Perfect Source Tool (its own window; src-tauri/src/source_tool.rs).
  openSourceTool: () => invoke<void>("open_source_tool"),
  /** Null when no token is saved; rejects when GitHub refuses the saved one. */
  toolAccount: () => invoke<ToolAccount | null>("tool_account"),
  /** Checked with GitHub, then kept in the keychain. The token never comes back. */
  toolSetToken: (token: string) => invoke<ToolAccount>("tool_set_token", { token }),
  toolForgetToken: () => invoke<void>("tool_forget_token"),
  toolRepos: () => invoke<GhRepo[]>("tool_repos"),
  toolOrgs: () => invoke<string[]>("tool_orgs"),
  toolRecent: () => invoke<ToolRecent[]>("tool_recent"),
  toolOpen: (repo: string, branch: string | null = null, filesRepo: string | null = null) => invoke<ToolSource>("tool_open", { repo, branch, filesRepo }),
  toolReload: () => invoke<ToolSource>("tool_reload"),
  toolSetFilesRepo: (filesRepo: string | null) => invoke<ToolSource>("tool_set_files_repo", { filesRepo }),
  toolCreateRepo: (owner: string | null, name: string, priv: boolean, meta: SourceMetaDoc) => invoke<ToolSource>("tool_create_repo", { owner, name, private: priv, meta }),
  /** One commit. Rejects with SOURCE_CHANGED when GitHub has newer commits than `head`. `iconPng` is base64. */
  toolSave: (edit: ToolEdit, head: string, iconPng: string | null = null, removeIcon = false) => invoke<ToolSaved>("tool_save", { edit, head, iconPng, removeIcon }),
  toolCheck: () => invoke<SourceProblem[]>("tool_check"),
  toolHistory: () => invoke<GhCommit[]>("tool_history"),
  toolReleases: () => invoke<GhRelease[]>("tool_releases"),
  toolCreateRelease: (tag: string, name: string | null = null) => invoke<GhRelease>("tool_create_release", { tag, name }),
  /** Progress arrives as "source-tool-upload" (UploadProgress). */
  toolUpload: (releaseId: number, files: { path: string; name: string }[]) => invoke<GhAsset[]>("tool_upload", { releaseId, files }),
  /** Delete release files by download link; returns how many were deleted. */
  toolDeleteAssets: (urls: string[]) => invoke<number>("tool_delete_assets", { urls }),
  toolInspectFiles: (paths: string[]) => invoke<FileInfo[]>("tool_inspect_files", { paths }),
  toolPreview: (readKey: string | null) => invoke<SourcePreview>("tool_preview", { readKey }),
  /** Add an edit to the unsaved changes (nothing goes to GitHub). `assets`: release files uploaded for it;
   *  `deleteAssets`: release files it stops using (deleted after the commit, or now when only the draft used them). */
  toolStage: (edit: ToolEdit, iconPng: string | null = null, removeIcon = false, assets: string[] = [], deleteAssets: string[] = []) =>
    invoke<ToolStaged>("tool_stage", { edit, iconPng, removeIcon, assets, deleteAssets }),
  toolChanges: () => invoke<PendingChange[]>("tool_changes"),
  toolDiscard: (id: string, deleteAssets: boolean, cascade = false) => invoke<ToolDiscarded>("tool_discard", { id, deleteAssets, cascade }),
  /** A conflict: keep mine on top of GitHub's (`keep`), or take GitHub's (discards the change). */
  toolResolve: (id: string, keep: boolean) => invoke<ToolSource>("tool_resolve", { id, keep }),
  /** One commit with every unsaved change. Rejects with SOURCE_CHANGED when GitHub has newer commits than `head`. */
  toolCommit: (head: string, message: string | null = null) => invoke<ToolCommitted>("tool_commit", { head, message }),
  /** Read GitHub again and replay the unsaved changes on it. */
  toolRebase: () => invoke<ToolSource>("tool_rebase"),
  toolDrafts: () => invoke<ToolDraftSummary[]>("tool_drafts"),
  // "Preview in Browse": the open draft through the launcher's own Browse code (source "custom:preview").
  toolPreviewSearch: (query: SearchQuery) => invoke<SearchResults>("tool_preview_search", { query }),
  toolPreviewPage: (id: string) => invoke<ProjectPage>("tool_preview_page", { id }),
  toolPreviewVersions: (query: VersionQuery) => invoke<VersionPage>("tool_preview_versions", { query }),
  toolPreviewChangelog: (project: string, version: string) => invoke<RichText | null>("tool_preview_changelog", { project, version }),

  // ---------- sharing (Nostr + Blossom) ----------
  /** Identity, friends, connection and the packs friends shared. Refresh on `sharing-changed`. */
  sharingOverview: () => invoke<SharingOverview>("sharing_overview"),
  /** Set the username; the first time this creates the identity (its key goes to the keychain). */
  sharingSetUsername: (username: string) => invoke<void>("sharing_set_username", { username }),
  /** "Not now" on the first-launch question. */
  sharingSkipOnboarding: () => invoke<void>("sharing_skip_onboarding"),
  /** The secret key (nsec), shown only when asked for a backup. */
  sharingSecret: () => invoke<string>("sharing_secret"),
  /** Replace the identity with a backed-up secret key. */
  sharingImportSecret: (secret: string) => invoke<void>("sharing_import_secret", { secret }),
  /** Add a friend by their npub. */
  sharingAddFriend: (key: string) => invoke<void>("sharing_add_friend", { key }),
  sharingRemoveFriend: (pubkey: string) => invoke<void>("sharing_remove_friend", { pubkey }),
  /** Ignore a friend request (accepting one is sharingAddFriend with its key). */
  sharingIgnoreRequest: (pubkey: string) => invoke<void>("sharing_ignore_request", { pubkey }),
  /** An instance's Sharing tab. */
  shareInfo: (id: string) => invoke<ShareInfo>("share_info", { id }),
  /** Share instance `id` with friends `to` (hex keys), with these top-level folders; pushes a new version when anything changed.
   *  Progress: `share-progress`. */
  sharePush: (id: string, to: string[], folders: string[], symbolPng: string | null = null) =>
    invoke<SharePushed>("share_push", { id, to, folders, symbolPng }),
  /** Stop sharing with one friend, or with everyone (null). */
  shareStop: (id: string, pubkey: string | null) => invoke<ShareInfo>("share_stop", { id, pubkey }),
  /** Accept a shared pack: a new instance. Fails with SHARE_GONE when no server has it any more. */
  shareAccept: (shareId: string, from: string) => invoke<ImportResult>("share_accept", { shareId, from }),
  shareDecline: (shareId: string, from: string) => invoke<void>("share_decline", { shareId, from }),
  /** Update a received instance to its friend's newest version. */
  shareUpdate: (id: string) => invoke<PackUpdateResult>("share_update", { id }),
  /** "Don't update and don't ask again" until a newer version comes. */
  shareDismiss: (id: string) => invoke<void>("share_dismiss", { id }),

  // ---------- Horizon ----------
  /** Builds Horizon offers for this computer, plus every one already downloaded. */
  horizonBuilds: () => invoke<HorizonBuildList>("horizon_builds"),
  /** A Horizon instance's build, a newer one when there is, and its native mods. */
  horizonStatus: (id: string) => invoke<HorizonStatus>("horizon_status", { id }),
  horizonSetBuild: (id: string, build: string) => invoke<Instance>("horizon_set_build", { id, build }),
  /** The person agrees (or no longer agrees) to build and run the instance's native mods as they are now. */
  nativeConsent: (id: string, yes: boolean) => invoke<void>("native_consent", { id, yes }),
  /** macOS: start Apple's Command Line Tools installer. */
  installBuildTools: () => invoke<void>("install_build_tools"),
  /** Build an instance's native mods with Horizon's build tools (`force`: again, even when built); progress as launch-progress
   *  stage "native" (per mille) and `native-progress`. Rejects with NEEDS_NATIVE_CONSENT, NEEDS_RUST:…, NEEDS_JAVA:… or a sentence. */
  nativeBuild: (id: string, force = false) => invoke<NativeBuilt>("native_build", { id, force }),
  /** Stop an instance's native build. */
  nativeStop: (id: string) => invoke<void>("native_stop", { id }),
  /** The person agrees (or no longer agrees) to Horizon's build tools downloading Rust `version` (after NEEDS_RUST). */
  rustConsent: (version: string, yes: boolean) => invoke<void>("rust_consent", { version, yes }),
  /** Disk used by Horizon's build tools, their Rust, caches and native builds. */
  horizonStorage: () => invoke<HorizonStorage>("horizon_storage"),
  /** Remove all of it (never the person's own Rust); refused while a native build or a Horizon game runs. */
  horizonStorageRemove: () => invoke<HorizonStorage>("horizon_storage_remove"),
};

// ---------- sharing types (mirror src-tauri/src/sharing_cmds.rs and launcher_core::share) ----------
export interface ShareChanges { added: string[]; removed: string[]; updated: string[]; folders: string[]; minecraft: [string, string] | null; loader: [string, string] | null }
export interface ShareIdentity { username: string; npub: string; pubkey: string }
/** `mutual_at`: when they added us back (Unix seconds). */
export interface Friend { pubkey: string; npub: string; username: string | null; mutual: boolean; added: number; mutual_at: number | null }
/** Someone who added this person as a friend; Add (sharingAddFriend with `pubkey`) or Ignore. `at`: Unix seconds. */
export interface FriendRequest { pubkey: string; npub: string; username: string; at: number }
export type IncomingStatus = "pending" | "declined" | "accepted" | "revoked";
/** "ask": show the update popup; "quiet": the person chose "don't ask again" for this version. */
export type ShareUpdateState = "none" | "ask" | "quiet";
export interface IncomingShare {
  share_id: string; from: string; from_name: string; name: string; version: number; minecraft: string; loader: string; size: number;
  status: IncomingStatus; instance: string | null; installed: number | null; update: ShareUpdateState; changes: ShareChanges | null; received_at: number;
  /** When the friend stopped sharing it (Unix seconds). */
  revoked_at: number | null;
}
export interface SharingOverview { identity: ShareIdentity | null; onboarding: boolean; connected: number; relays: number; friends: Friend[]; incoming: IncomingShare[]; requests: FriendRequest[] }
/** A file or folder that can go with a shared pack; `name` is its path from the game folder, `children` what a folder holds. */
export interface ShareEntry { name: string; folder: boolean; files: number; size: number; default_on: boolean; children?: ShareEntry[] }
export type RecipientStatus = "sent" | "accepted" | "update_sent" | "declined";
export interface ShareRecipient { pubkey: string; name: string; status: RecipientStatus; offered: number; accepted: number | null; offered_at: number }
export interface ShareOwner { share_id: string; version: number; pushed_at: number; folders: string[]; changed: boolean; changes: ShareChanges | null; recipients: ShareRecipient[] }
export interface ShareInfo { entries: ShareEntry[]; owner: ShareOwner | null; receiver: IncomingShare | null; pushing: boolean }
export interface SharePushed { info: ShareInfo; version: number; unsent: string[]; skipped: Skipped[] }
export interface ShareProgress { instance: string; stage: "checking" | "building" | "sending" }
/** The error when no Blossom server has a shared pack any more. */
export const SHARE_GONE = "SHARE_GONE";

/** Parse the backend's "NEEDS_JAVA:{major}:{component}:{intel}:{minecraft}" launch error. */
export function parseNeedsJava(instance: string, err: unknown): NeedsJava | null {
  const m = /^NEEDS_JAVA:(\d+):([^:]+):(true|false):(.+)$/.exec(String(err));
  return m ? { instance, major: +m[1], component: m[2], intel: m[3] === "true", minecraft: m[4] } : null;
}

/** A project's page on its site. */
export const projectUrl = (source: Source, id: string) =>
  source === "modrinth" ? `https://modrinth.com/project/${id}` : source === "curseforge" ? `https://www.curseforge.com/projects/${id}`
  : source === "horizon" ? `https://playhorizon.dev/mods/${id}` : "";

export const loaderLabel: Record<LoaderKind, string> = {
  get vanilla() { return t("common.vanilla"); }, fabric: "Fabric", quilt: "Quilt", forge: "Forge", neoforge: "NeoForge", horizon: "Horizon",
};
/** "Resource pack" / "Resource packs" for a content kind, in the active language. */
export const kindLabel = (k: Kind, plural = false) => (plural ? t(`kinds.${k}`) : t(`kind.${k}`));

// ---------- the pre-launch mod check (mirror launcher_core::content::modcheck) ----------
export type ModProblemKind = "duplicate" | "missing" | "version" | "minecraft" | "loader" | "breaks" | "optional_version" | "cycle" | "conflicts" | "recommends" | "wrong_loader";
/** One problem. `file` is the mod's jar ("mods/x.jar"; for a duplicate, the copy to turn off); `other_*` the mod it's about;
 *  `want` the versions it needs as written ("any"), `have` what's there; `suggest` a project that fixes it. */
export interface ModProblem {
  severity: "error" | "warning"; kind: ModProblemKind; mod_id: string; mod_name: string; file: string;
  other_id: string | null; other_name: string | null; other_files: string[]; want: string | null; have: string | null;
  suggest: { source: Source; project_id: string; title: string } | null; key: string;
}
/** A check's result: errors first; `set_key` names this set of errors ("" when none). */
export interface ModReport { problems: ModProblem[]; set_key: string; checked: number }
export interface ModProblems extends ModReport { dismissed: boolean }
export interface FoundMod { id: string; source: Source; project_id: string; title: string; icon: string | null }
/** The launch error with mod problems ("MOD_PROBLEMS:<json>"). */
export const parseModProblems = (err: unknown): ModReport | null => {
  const s = String(err);
  if (!s.startsWith("MOD_PROBLEMS:")) return null;
  try { return JSON.parse(s.slice("MOD_PROBLEMS:".length)) as ModReport; } catch { return null; }
};

// ---------- inbox (mirror src-tauri/src/inbox_cmds.rs) ----------
export type InboxCategory = "friends" | "packs" | "downloads" | "updates" | "problems";
export const INBOX_CATEGORIES: InboxCategory[] = ["friends", "packs", "downloads", "updates", "problems"];
/** Something the UI recorded (`at`: Unix ms). The sentence comes from `kind` + `params` when shown. */
export interface InboxEvent { id: string; kind: string; category: InboxCategory; params: Record<string, string | number>; at: number }
export interface InboxFile { since: number; events: InboxEvent[]; read: string[]; dismissed: string[] }
