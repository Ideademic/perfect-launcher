# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

Perfect Launcher is a Minecraft: Java Edition launcher: a Tauri 2 desktop app with a Rust engine and a Svelte 5 UI built on Material 3 Expressive web components (`@m3e/web`). macOS, Windows 10/11 x64 (NSIS installer), and Linux x64 (AppImage, .deb, Flatpak).

## Commands

Requirements: Rust stable, Node 20+, pnpm. There are two pnpm projects: the root (only the Tauri CLI) and `ui/`.

```sh
pnpm install && pnpm --dir ui install    # first-time setup
pnpm tauri dev                           # run the app (starts the Vite dev server on :5173)
pnpm tauri build --bundles app           # build the .app
pnpm --dir ui dev                        # UI alone in a browser, against the mock backend
```

Checks, the same as CI (`.github/workflows/ci.yml`):

```sh
pnpm --dir ui exec svelte-check --tsconfig ./tsconfig.app.json
pnpm --dir ui test                       # Vitest: pure UI helpers (ui/src/lib/__tests__)
pnpm --dir ui build
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

Run one test: `cargo test -p launcher-core <test_name>` (unit tests live in `#[cfg(test)]` modules inside `launcher-core`, e.g. `rules.rs`, `java.rs`, `launch.rs`, `maven.rs`, `instance.rs`, `content/modpack.rs`).

Engine smoke tests that hit the real network and write into `./smoke-data` (gitignored):

```sh
cargo run -p launcher-core --example smoke -- 1.21.4 fabric [loader-version]   # install a version + loader, no launch
cargo run -p launcher-core --example content [-- <curseforge-key>]            # search both sites, install mods + a modpack
cargo run -p launcher-core --example crash -- <game dir> [crash files...]      # run the crash analyzer (read-only)
```

Releases: `.github/workflows/release.yml` runs on a pushed `v*` tag, or by hand (workflow_dispatch with a `version` input, which creates the tag). Before building it writes the tag's version (leading `v` stripped) into `src-tauri/tauri.conf.json`, both Cargo.toml files and `ui/package.json`, so the repo's own version only matters for local builds. It creates a draft GitHub Release, builds a universal macOS `.dmg` and a Windows x64 NSIS `-setup.exe` with `tauri-action` into it, then publishes it. Tags containing `-` become pre-releases. `bundle.createUpdaterArtifacts` is on, so builds need the updater signing key: the `TAURI_SIGNING_PRIVATE_KEY` repo secret (no password) is passed only in the tauri-action step's `env`, which also uploads the `.sig` files and `latest.json` (GitHub's `/latest/` skips pre-releases). Local builds: `TAURI_SIGNING_PRIVATE_KEY="$(cat ~/.tauri/perfect-launcher.key)" TAURI_SIGNING_PRIVATE_KEY_PASSWORD="" pnpm tauri build --bundles app`. Apple signing/notarization secrets are optional; without them the app is ad-hoc signed. CI also runs `cargo test` on `windows-latest`, the only place Windows compilation is checked (the `check` job is Linux).

Linux: the release builds an AppImage + .deb on ubuntu-22.04 with tauri-action (the AppImage is the Linux entry in `latest.json` and updates itself) and a Flatpak (`flatpak/com.ideademic.PerfectLauncher.yml`, built from source by flatpak-builder in the `flatpak` job, uploaded as `Perfect-Launcher.flatpak`). `self_update_mode` tells the UI whether the app updates itself (`auto`) or is updated by Flatpak/the package manager. `.github/workflows/linux-packages.yml` builds both without releasing (run it by hand after packaging changes). On Linux, sign-ins go to the Secret Service (keyring `linux-native-sync-persistent`), shortcuts are `.desktop` entries (`shortcuts::linux`), and the game runs through a `Minecraft (PL)` symlink to `java` with `SDL_APP_ID`/`RESOURCE_NAME` set to the runner id and a hidden `com.ideademic.perfect-launcher-runner.desktop` entry (name + icon for docks), see `runner.rs`. The Flatpak can't see system Javas, so it uses Mojang's runtime. Child processes on Windows get `platform::CREATE_NO_WINDOW` so no console windows flash. The updater reads `releases/latest/download/latest.json`, which skips pre-releases; a 404 there reads as "No updates yet".

## Architecture

Cargo workspace with two crates plus the UI:

- **`crates/launcher-core`**: the engine. No Tauri or UI dependency, so everything can be exercised headless (see the examples). Errors are a `thiserror` `Error` in `error.rs`.
- **`src-tauri`**: the desktop shell. `lib.rs` holds every `#[tauri::command]` and the `generate_handler!` list; `store.rs` holds settings and accounts.
- **`ui`**: Svelte 5 (runes) + Vite + TypeScript.

### Engine (launcher-core)

- `paths.rs` defines the on-disk layout under `~/Library/Application Support/Perfect Launcher` (`%APPDATA%` on Windows). Libraries, assets, versions, runtimes and natives are shared; each instance only gets its own game dir under `instances/<id>`. All file paths go through `Paths`.
- `meta.rs` (Mojang version manifest and version JSON types) → `install.rs` (`resolve_chain` follows `inheritsFrom`, `install_version` downloads libraries/assets/natives and reports `Stage`s) → `launch.rs` (`build_command` assembles JVM/game args, `redact` hides the token for logging, `spawn`). `rules.rs` evaluates Mojang's OS/feature rules; `platform.rs` detects OS/arch; `maven.rs` parses Maven coordinates; `download.rs` does concurrent, SHA-1-verified downloads with a progress callback.
- `loaders/`: Fabric and Quilt fetch ready-made profile JSONs (`fabric.rs`); Forge and NeoForge run their official installers with the chosen Java (`forge.rs`). `loaders::ensure_profile` returns the version id to launch.
- `java.rs`: detects installed system Javas and picks one by major version, arch and loader (`pick_java`); otherwise installs Mojang's runtime from its runtime index (`ensure_runtime`), using Rosetta x86_64 builds for old versions on Apple Silicon (`install::needs_rosetta`).
- `runner.rs`: the game runs as "Minecraft (PL)" (`com.ideademic.perfect-launcher-runner`), not "java", so Screen Time and the Dock see it. On macOS that's `<data>/runner/<hash>/Minecraft (PL).app` with its executable symlinked to the chosen `java` (macOS takes the bundle from the executable's path; it stays a plain child process). On Windows it's a copy of `javaw.exe` named `Minecraft (PL).exe` in the same `bin` folder, only when that folder is writable. On Linux it's a `Minecraft (PL)` symlink plus window app id env vars and a hidden desktop entry. The runner's icon is Minecraft's own (`runner::minecraft_icon`: `icons/minecraft.icns` / `icons/icon_256x256.png`, or the `icons/snapshot/` ones for snapshots, from the version's asset index), never Perfect Launcher's. Any failure falls back to plain `java`.
- `recycle.rs`: everything the person deletes (instances, worlds, screenshots, content files, backups) goes to the Trash / Recycle Bin via the `trash` crate (tests delete for real instead). Files the launcher replaces itself are removed directly.
- `content/mod.rs` `install_many` downloads into `instances/<id>/.perfectlauncher/staging/` and only swaps files (and manifest entries) in after every download worked; a version that needs a manual CurseForge download keeps the installed one. Dependencies resolve as mods (or their own kind) and are skipped when the same project is installed from the other site. Data pack updates also replace world copies.
- `content/identify.rs`: untracked files are identified on Modrinth (SHA-1) and CurseForge (murmur2 fingerprint, seed 1, whitespace bytes removed), cached in `.perfectlauncher/identify.json`. `content/dropped.rs` classifies dropped files by what's inside (fabric.mod.json, pack.mcmeta + assets/ or data/, shaders/, modrinth.index.json, …) and copies them into the right folder.
- Instance ids from the UI are checked with `instance::check_id` (in `Instance::load`). `Instance` also keeps play time, pinned, a per-instance window size, and `symbol_icon` / `picture_icon` (the last symbol and picture, kept while another icon shows).
- Exported packs carry `perfectlauncher.json` + `perfectlauncher-icon.png` at the zip root (outside `overrides/`) and a root `icon.png` for other launchers (the picture, or the symbol rendered by the UI). Importing a file/P2P pack restores the icon from `perfectlauncher.json` only; without it, the first of `icon.png`, `overrides/icon.png`, `client-overrides/icon.png` becomes the picture. Packs from the sites keep the loader badge.
- `skins.rs` `default_skins`: Minecraft's default skins (Steve, Alex, Ari, Efe, Kai, Makena, Noor, Sunny, Zuri; wide and slim) are extracted from a client jar the launcher has, or the newest release's (downloaded once), into `cache/default-skins/`. Mojang art is never bundled or faked.
- `content/icons.rs`: list icons are project icons from Modrinth/CurseForge (cached in the manifest's `icon`) or the icon packed in the file (`fabric.mod.json`, `quilt.mod.json`, `mods.toml` `logoFile`, `pack.png`) as data: URLs. Disabling content renames it to `*.disabled`, like Modrinth's app.
- `auth.rs`: Microsoft OAuth **device code** flow on the consumers endpoint, then Xbox Live → XSTS → Minecraft services. Device code is deliberate: no URL scheme handler or local server is registered.
- `skins.rs`: Minecraft services profile API (GET profile, multipart skin upload, reset, equip/hide cape; 401 stays `Error::Status` so the shell can refresh and retry, 429 becomes a rate-limit sentence), skin PNG validation from the IHDR header (64×64 or 64×32), textures from `textures.minecraft.net` cached in `cache/textures`, and the skin library in `<data>/skins/` (`<sha1>.png` + `index.json`; each entry remembers the Mojang texture keys it became, since Mojang re-encodes uploads).
- `content/`: Modrinth and CurseForge behind one set of types (`Source`, `Kind`, `Hit`, `SearchResults`) so the UI shows one merged list. Installs resolve required dependencies and record them in a per-instance manifest. CurseForge files whose authors block third-party downloads come back as `ManualDownload` links instead of being fetched. `modpack.rs` imports `.mrpack` and CurseForge `.zip` packs into a new instance.
  - Data packs (`Kind::DataPack`, folder `datapacks/`, instance-level; worlds get copies): Modrinth search facet `project_type:datapack` and versions filtered with `loaders=["datapack"]` (many data packs are also mod jars of the same project); CurseForge class 6945. A data pack and a mod of the same project are separate manifest entries (`Manifest::find_installed`).
  - Dependencies: `Installed::requires` (project ids, set at install, backfilled by `check_updates`). `Manifest::dependents` (enabled items needing a path) and `orphans` / `orphans_of` (`dependency: true` items nothing enabled needs) drive the UI's "needed by … remove anyway?" and "remove unused libraries" prompts.
  - Modpack updates: imports record the pack's files and every override's SHA-1 in `instances/<id>/.perfectlauncher/pack.json` (`PackRecord`). `update_pack` diffs old vs new (`plan_files`, `plan_overrides`): pack files not in the new version are removed, the person's own content stays, locked items keep their version, disabled items stay disabled, edited override files are kept and reported. Instances from before pack.json get their record rebuilt from the installed pack version, or best effort.
- `content/retarget.rs`: changing an instance's Minecraft version/loader. `plan` asks the sites for target-compatible versions and `classify` (pure, unit-tested) marks each item update / keep / disable / unknown (local or unidentified files, or a site error); packs and shaders are matched on Minecraft version only, mods also on loader (Quilt takes Fabric). `apply` (optionally on `Instance::duplicate` first) installs the chosen versions through `Content::install_many`, disables or removes the rest, clears `Instance.source` and saves; the loader itself installs on next launch. Tauri commands live in `src-tauri/src/retarget.rs` (progress event `retarget-progress`).
- `nbt.rs`: NBT reader/writer (all 13 tag types, ordered compounds, modified UTF-8, gzip auto-detected by `NbtFile`); round-trips files byte for byte, so unknown tags survive edits.
- `worlds.rs`: worlds in `saves/` (list, rename via level.dat `LevelName`, duplicate, delete), zip backups in `<data>/backups/<instance>/<world>/<timestamp>.zip` (restore backs up the current world first), per-world data packs copied from the instance's `datapacks/`, `servers.dat` edits (`ServerEdit`, which names a server by index *and* address to catch stale lists), and screenshots. Every name from the UI goes through `check_name` (one path component).
- Quick Play: `LaunchOptions.quick_play` (`QuickPlay`, JSON `{kind: "singleplayer"|"multiplayer", target}`) turns on the `is_quick_play_*` rule features and fills `${quickPlaySingleplayer}`/`${quickPlayMultiplayer}`; `${quickPlayPath}` is dropped. Versions without those args (`supports_quick_play`, pre-1.20) join servers with `--server`/`--port`; singleplayer just starts normally and `launch_instance` logs why.

### Shell (src-tauri)

- `AppState` holds `Paths`, a shared `Http` client, `Settings`, a map of running instance id → PID, and the set of instances that are starting. `busy`/`not_busy`/`content_unlocked` refuse content changes, deletes, pack and version changes while an instance runs or starts.
- `launch_instance` is the main orchestration: mark the instance as starting (cleared on any error), refresh the account token first (so sign-in problems surface before downloads), resolve the version, choose Java (instance override → settings override → `pick_java` → installed Mojang runtime → download only if `auto_download_java`), ensure the loader profile, install, spawn, then stream stdout/stderr as events with the access token scrubbed.
- Events to the UI: `launch-progress` (`{instance, stage, done, total}`), `game-log`, `game-exit` (`{instance, code, crashed, crash}`). Crash text (`crash_cmds`) passes through `crash::redact_secrets` (`--accessToken` values, JWTs, session tokens). Each session's length is added to the instance's play time.
- `window.rs`: "Hide while playing" hides the window; it comes back when the last game exits, on a Dock click (`RunEvent::Reopen`, macOS), or from a tray icon that exists only while hidden (Windows). `tauri-plugin-window-state` keeps size and position (never visibility).
- Shortcuts (`shortcuts.rs`) count as ours only for their own instance (Info.plist `PerfectLauncherInstance`, or the .lnk's target + `--launch <id>`); an existing file that isn't gets a " (2)" name instead of being overwritten. Duplicates don't copy `shortcuts.json`.
- Deleting an instance keeps its world backups aside as `backups/<id>-deleted-<time>` unless asked to trash them; new ids skip existing backup folders.
- Crash helper: `crash.rs` (engine) analyses the session's newest `crash-reports/crash-*.txt`, then `hs_err_pid*.log`, then `logs/latest.log` / the output tail, and ranks suspect mods by scored evidence (Suspected Mods lines, mixin failures, dependency errors, stack frames mapped to jars by class package / mixin handler names / Forge module, native libs in jars); fixtures in `crates/launcher-core/tests/fixtures`. `src-tauri/src/crash_cmds.rs` keeps the last 2000 output lines per instance (by listening to its own `game-log` events), remembers Stop presses, and decides "crashed" on exit: non-zero code, an unrequested signal (unix), or a new crash file. The UI shows `ui/src/views/instance/CrashPanel.svelte` at the top of the instance and a toast with "View"; Log → "Last crash" reopens it or calls `analyze_last_crash`.
- Commands return `Result<T, String>`; the string is shown to the user, so write it as a user-facing sentence. One structured error exists: `NEEDS_JAVA:{major}:{component}:{intel}:{minecraft}`, which the UI parses (`parseNeedsJava` in `ui/src/lib/api.ts`) to open the Java download prompt, which then calls `install_java`.
- `skins.rs` (shell): skin/cape commands for an account uuid. Each one refreshes the token when old, retries once on 401, and fetches the live profile before changing anything; results update the keychain account and `accounts.json` so `Head` follows. A current skin missing from the library is added as "Skin from <date>". Textures go to the UI as data: URLs.
- `worlds.rs` holds the Worlds/Screenshots tab commands. Ones that write files the game has open (level.dat, servers.dat, restore, data packs, duplicate, delete) refuse while the instance is in `running`.
- `store.rs`: `settings.json` and `accounts.json` (summaries only) in the data dir; tokens live in the OS keychain via `keyring`. The Azure client ID resolves as settings override → `PERFECT_LAUNCHER_CLIENT_ID` at build time → `DEFAULT_CLIENT_ID`.

### UI

- `ui/src/lib/api.ts` is the typed wrapper over every Tauri command and event, and mirrors the Rust serde types by hand. When you add or change a command or a serialized struct, update `lib.rs`'s `generate_handler!`, `api.ts`, **and** `ui/src/lib/mock.ts`.
- `mock.ts` is a browser-only fake backend, loaded on demand (dynamic import) only when `__TAURI_INTERNALS__` is absent, so it never ships in the app's startup code. The Skins view (three.js) is also loaded on demand by `App.svelte`. Keep `main.ts` importing only the `m3e-*` components actually used: they are most of the startup bundle. It is used so the UI can be developed and screenshotted with plain `pnpm --dir ui dev`.
- Dependency and modpack-update commands live in `src-tauri/src/content_cmds.rs`.
- `ui/src/lib/state.svelte.ts` holds the global `$state` store (current view, settings, instances, accounts, progress, logs, toast, Browse's search, each instance's last tab, update counts) and the actions that call the API.
- There's no Accounts view: the profile picture at the bottom of the rail (`AccountMenu.svelte`) switches accounts, adds one (`SignInDialog.svelte`, device code), signs out, and opens `AccountsDialog.svelte` for details.
- Drag and drop is handled in `App.svelte` (Tauri drag-drop events → `classify_dropped` → import modpacks / `add_content_files` / `DropDialog.svelte`). Library rows carry `data-instance` so drops land on them; the content tab reloads and identifies after a drop.
- Platform wording (Finder/Explorer, this Mac/this PC, Trash/Recycle Bin) comes from `ui/src/lib/platform.ts`. Dialogs submit on Enter and focus their first field via `ui/src/lib/dialogKeys.ts` (`Prompt`/`Modal` take `onsubmit`).
- Views in `ui/src/views/`, shared pieces in `ui/src/components/`. The whole app sits inside `<m3e-theme>` (seed color and scheme from settings, expressive motion). `@m3e/web` components are imported individually in `main.ts`, so add an import there before using a new `m3e-*` element. Icons are Material Symbols Rounded.
- The Skins view (`views/Skins.svelte`, its own nav destination) always works on the active account. It previews in 3D with `skinview3d` (`components/SkinViewer.svelte`); library tiles use a flat 2D render (`lib/skinRender.ts`) to avoid one WebGL context per tile. Mock data for it lives in `lib/mockSkinHandlers.ts` and `lib/mockSkins.ts`.
- `Instance.icon` is a string: `null` (loader badge), `symbol:<shape>:<#rrggbb>:<symbol>`, or `image:<file>` (a PNG in the instance folder). See `ui/src/lib/icons.ts`.
- macOS app icon: `src-tauri/icons/AppIcon.icon` (Icon Composer format: background fill + flat cube SVG, no glass) compiled by `src-tauri/icons/build-macos-icon.sh` (Xcode 26+) into the committed `icons/Assets.car`, copied into the bundle via `bundle.macOS.files`; `src-tauri/Info.plist` adds `CFBundleIconName`. Without it macOS 26+ shows the icon in a gray frame. `icon.icns` stays for older macOS and the runner app.
- `src-tauri/capabilities/default.json`: `opener:allow-open-path` and `opener:allow-reveal-item-in-dir` are scoped to `$DATA/Perfect Launcher/**` (the data dir); opening a path outside it from JS fails with "not allowed by ACL".
- Local images (world icons, screenshots) load through Tauri's asset protocol (`protocol-asset` feature, `assetProtocol` scoped to the data dir): use `assetUrl(path)` from `api.ts`, which wraps `convertFileSrc` and passes the mock's URLs through.
- The CSP in `src-tauri/tauri.conf.json` allows images from any `https:` origin and the asset protocol. `connect-src` allows only IPC plus `wss:`, which Trystero (P2P instance sharing, `ui/src/lib/p2p.ts`) needs for its Nostr signaling relays; all other network access goes through Rust commands.
- Shortcuts (`src-tauri/src/shortcuts.rs`, `ui/src/lib/shortcuts.ts`): the app accepts `--launch <instance id>`. `tauri-plugin-single-instance` (registered first; a Unix socket in /tmp on macOS, no network) forwards a second copy's args to the running app and exits it; requests queue in `LaunchRequests` and the UI drains them with `take_launch_requests` on start and on the `launch-request` event, then runs the normal `launch()`. Shortcuts are a tiny `.app` on macOS (shell script running `open -n -b <identifier> --args --launch <id>`; icon rendered by `ui/src/lib/iconRender.ts`, converted with `sips`/`iconutil`) and a `.lnk` made via PowerShell `WScript.Shell` on Windows. Created paths are kept in `instances/<id>/.perfectlauncher/shortcuts.json` and removed with the instance.
- Self-update: `tauri-plugin-updater` + `tauri-plugin-process`, checking `releases/latest/download/latest.json` (`plugins.updater` in `tauri.conf.json`); UI logic in `ui/src/lib/updates.svelte.ts` (downloads, then waits for running games to close before installing and relaunching). The browser mock always offers a fake update (`mockUpdate` in `mock.ts`).
- Instance export (`content/export.rs`) remembers selections in `instances/<id>/.perfectlauncher/export.json`, outside the game dir so it's never exported.

## Conventions

- Sign-in opens the plain `verification_uri` and copies the code to the clipboard. Do not prefill the code with a `?otc=` link: Microsoft rejects it for this app with a "first party application" consent error.
- Product principles from the README that shape decisions: Modrinth and CurseForge are equal citizens; no offline mode; never register URL handlers or hijack the browser; respect CurseForge authors' opt-outs; prefer the user's installed Java and ask before downloading one; nothing should require Terminal or `xattr` on macOS.
