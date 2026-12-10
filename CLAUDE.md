# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

Perfect Launcher is a Minecraft: Java Edition launcher: a Tauri 2 desktop app with a Rust engine and a Svelte 5 UI built on Material 3 Expressive web components (`@m3e/web`). macOS and Windows 10/11 x64 (NSIS installer).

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
pnpm --dir ui build
cargo test --workspace
```

Run one test: `cargo test -p launcher-core <test_name>` (unit tests live in `#[cfg(test)]` modules inside `launcher-core`, e.g. `rules.rs`, `java.rs`, `launch.rs`, `maven.rs`, `instance.rs`, `content/modpack.rs`).

Engine smoke tests that hit the real network and write into `./smoke-data` (gitignored):

```sh
cargo run -p launcher-core --example smoke -- 1.21.4 fabric [loader-version]   # install a version + loader, no launch
cargo run -p launcher-core --example content [-- <curseforge-key>]            # search both sites, install mods + a modpack
```

Releases: `.github/workflows/release.yml` runs on a pushed `v*` tag, or by hand (workflow_dispatch with a `version` input, which creates the tag). It creates a draft GitHub Release, builds a universal macOS `.dmg` and a Windows x64 NSIS `-setup.exe` with `tauri-action` into it, then publishes it. Tags containing `-` become pre-releases. `bundle.createUpdaterArtifacts` is on, so builds need the updater signing key: the `TAURI_SIGNING_PRIVATE_KEY` repo secret (no password) is passed only in the tauri-action step's `env`, which also uploads the `.sig` files and `latest.json` (GitHub's `/latest/` skips pre-releases). Local builds: `TAURI_SIGNING_PRIVATE_KEY="$(cat ~/.tauri/perfect-launcher.key)" TAURI_SIGNING_PRIVATE_KEY_PASSWORD="" pnpm tauri build --bundles app`. Apple signing/notarization secrets are optional; without them the app is ad-hoc signed. CI also runs `cargo test` on `windows-latest`, the only place Windows compilation is checked. Child processes on Windows get `platform::CREATE_NO_WINDOW` so no console windows flash.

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
- `runner.rs`: the game runs as "Minecraft (PL)" (`com.ideademic.perfect-launcher-runner`), not "java", so Screen Time and the Dock see it. On macOS that's `<data>/runner/<hash>/Minecraft (PL).app` with its executable symlinked to the chosen `java` (macOS takes the bundle from the executable's path; it stays a plain child process). On Windows it's a copy of `javaw.exe` named `Minecraft (PL).exe` in the same `bin` folder, only when that folder is writable. Any failure falls back to plain `java`.
- `content/icons.rs`: list icons are project icons from Modrinth/CurseForge (cached in the manifest's `icon`) or the icon packed in the file (`fabric.mod.json`, `quilt.mod.json`, `mods.toml` `logoFile`, `pack.png`) as data: URLs. Disabling content renames it to `*.disabled`, like Modrinth's app.
- `auth.rs`: Microsoft OAuth **device code** flow on the consumers endpoint, then Xbox Live → XSTS → Minecraft services. Device code is deliberate: no URL scheme handler or local server is registered.
- `content/`: Modrinth and CurseForge behind one set of types (`Source`, `Kind`, `Hit`, `SearchResults`) so the UI shows one merged list. Installs resolve required dependencies and record them in a per-instance manifest. CurseForge files whose authors block third-party downloads come back as `ManualDownload` links instead of being fetched. `modpack.rs` imports `.mrpack` and CurseForge `.zip` packs into a new instance.

### Shell (src-tauri)

- `AppState` holds `Paths`, a shared `Http` client, `Settings`, and a map of running instance id → PID.
- `launch_instance` is the main orchestration: refresh the account token first (so sign-in problems surface before downloads), resolve the version, choose Java (instance override → settings override → `pick_java` → installed Mojang runtime → download only if `auto_download_java`), ensure the loader profile, install, spawn, then stream stdout/stderr as events with the access token scrubbed.
- Events to the UI: `launch-progress` (`{instance, stage, done, total}`), `game-log`, `game-exit`.
- Commands return `Result<T, String>`; the string is shown to the user, so write it as a user-facing sentence. One structured error exists: `NEEDS_JAVA:{major}:{component}:{intel}:{minecraft}`, which the UI parses (`parseNeedsJava` in `ui/src/lib/api.ts`) to open the Java download prompt, which then calls `install_java`.
- `store.rs`: `settings.json` and `accounts.json` (summaries only) in the data dir; tokens live in the OS keychain via `keyring`. The Azure client ID resolves as settings override → `PERFECT_LAUNCHER_CLIENT_ID` at build time → `DEFAULT_CLIENT_ID`.

### UI

- `ui/src/lib/api.ts` is the typed wrapper over every Tauri command and event, and mirrors the Rust serde types by hand. When you add or change a command or a serialized struct, update `lib.rs`'s `generate_handler!`, `api.ts`, **and** `ui/src/lib/mock.ts`.
- `mock.ts` is a browser-only fake backend used whenever `__TAURI_INTERNALS__` is absent, so the UI can be developed and screenshotted with plain `pnpm --dir ui dev`.
- `ui/src/lib/state.svelte.ts` holds the global `$state` store (current view, settings, instances, accounts, progress, logs, toast) and the actions that call the API.
- Views in `ui/src/views/`, shared pieces in `ui/src/components/`. The whole app sits inside `<m3e-theme>` (seed color and scheme from settings, expressive motion). `@m3e/web` components are imported individually in `main.ts`, so add an import there before using a new `m3e-*` element. Icons are Material Symbols Rounded.
- `Instance.icon` is a string: `null` (loader badge), `symbol:<shape>:<#rrggbb>:<symbol>`, or `image:<file>` (a PNG in the instance folder). See `ui/src/lib/icons.ts`.
- `src-tauri/capabilities/default.json`: `opener:allow-open-path` is scoped to `$DATA/Perfect Launcher/**` (the data dir); opening a path outside it from JS fails with "not allowed by ACL".
- The CSP in `src-tauri/tauri.conf.json` allows images from any `https:` origin. `connect-src` allows only IPC plus `wss:`, which Trystero (P2P instance sharing, `ui/src/lib/p2p.ts`) needs for its Nostr signaling relays; all other network access goes through Rust commands.
- Shortcuts (`src-tauri/src/shortcuts.rs`, `ui/src/lib/shortcuts.ts`): the app accepts `--launch <instance id>`. `tauri-plugin-single-instance` (registered first; a Unix socket in /tmp on macOS, no network) forwards a second copy's args to the running app and exits it; requests queue in `LaunchRequests` and the UI drains them with `take_launch_requests` on start and on the `launch-request` event, then runs the normal `launch()`. Shortcuts are a tiny `.app` on macOS (shell script running `open -n -b <identifier> --args --launch <id>`; icon rendered by `ui/src/lib/iconRender.ts`, converted with `sips`/`iconutil`) and a `.lnk` made via PowerShell `WScript.Shell` on Windows. Created paths are kept in `instances/<id>/.perfectlauncher/shortcuts.json` and removed with the instance.
- Self-update: `tauri-plugin-updater` + `tauri-plugin-process`, checking `releases/latest/download/latest.json` (`plugins.updater` in `tauri.conf.json`); UI logic in `ui/src/lib/updates.svelte.ts` (downloads, then waits for running games to close before installing and relaunching). The browser mock always offers a fake update (`mockUpdate` in `mock.ts`).
- Instance export (`content/export.rs`) remembers selections in `instances/<id>/.perfectlauncher/export.json`, outside the game dir so it's never exported.

## Conventions

- Sign-in opens the plain `verification_uri` and copies the code to the clipboard. Do not prefill the code with a `?otc=` link: Microsoft rejects it for this app with a "first party application" consent error.
- Product principles from the README that shape decisions: Modrinth and CurseForge are equal citizens; no offline mode; never register URL handlers or hijack the browser; respect CurseForge authors' opt-outs; prefer the user's installed Java and ask before downloading one; nothing should require Terminal or `xattr` on macOS.
