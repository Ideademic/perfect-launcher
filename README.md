<div align="center">

<img src="src-tauri/icons/128x128@2x.png" width="128" alt="" />

# Perfect Launcher

**A Minecraft: Java Edition launcher that just works.**

Modrinth *and* CurseForge · Fabric, Quilt, Forge, NeoForge · Material 3 Expressive · macOS and Windows

[Download](https://github.com/LazerThings/perfect-launcher/releases/latest)

</div>

---

Every launcher has a catch. One only talks to Modrinth, another only to CurseForge. One looks like 2012, one takes over your browser's sign-in links, one needs a Terminal command before macOS will open it. Perfect Launcher is the one without a catch: it may not expose every knob, but it opens, signs in, installs and plays.

## What it does

- **Sign in with Microsoft**, the normal way, in your own browser. Your skin and multiplayer work. No offline mode.
- **Doesn't hijack anything.** Sign-in uses Microsoft's device code page, so the app registers no URL handlers and never breaks another app's login.
- **Uses the Java you have.** Picks a matching installed Java (Temurin, Zulu, Homebrew, ...) per Minecraft version. If none fits, it offers to download Mojang's own build, native on Apple Silicon, with Rosetta for older versions.
- **Vanilla, Fabric, Quilt, Forge and NeoForge**, picked from a list when you create an instance.
- **Horizon too.** [Horizon](https://playhorizon.dev) is a faster reimplementation of Minecraft 26.3 written in Rust. Pick it like a loader: the launcher downloads and verifies the signed Horizon build for your computer (older downloaded builds stay, so you can go back), prepares Horizon's resources from Minecraft once, and starts the game. Browse has a **Horizon Content** side with Horizon's own mod registry (mods, shaders, resource packs); Java and Horizon content never mix. Native mods are compiled on your computer by Horizon's own build tools, which Perfect Launcher downloads and runs in the background (its pinned Rust, no window): it asks first, shows progress and lets you stop, and reuses the build until the mods change. Horizon instances can be shared with friends like any other, and exported or imported as Horizon modpacks (`.hpack`).
- **Modrinth and CurseForge in one search.** Mods, modpacks, resource packs and shaders. Required dependencies come along automatically.
- **Your own sources too.** Add a git repository (GitHub, GitLab, Codeberg, self-hosted) or a web folder as a source, public or private with an API key, and its mods and modpacks sit beside the big two. See [SOURCES.md](SOURCES.md) to make one, or use **Perfect Source Tool** (Settings → Advanced) to make and update one on GitHub without writing JSON: forms for every field, files read and uploaded to Releases for you, one commit per change.
- **Modpack import.** Install from search, or drop a `.mrpack` or CurseForge `.zip` onto the window.
- **Share instances with friends**, with no account and no server of ours. Add friends by swapping friend keys; share an instance and they accept or decline it; push updates when you change mods (configs and other folders too, worlds only if you pick them). Their own worlds, mods and changed settings are never touched. Built on [Nostr](https://nostr.com) for messages and [Blossom](https://github.com/hzrd149/blossom) servers for the packs, which are encrypted before they leave your computer. Export to `.mrpack` is in the same tab.
- **Respects authors.** CurseForge files whose authors opt out of third-party downloads are linked, not scraped.
- **Material 3 Expressive** with your own accent color, light and dark.
- **Small and fast.** Built on [Tauri](https://tauri.app) and Rust, not a bundled browser.

## Install

Download the latest build from [Releases](https://github.com/LazerThings/perfect-launcher/releases/latest):

- **macOS 11+:** the `_aarch64.dmg` on Apple Silicon (M1 or newer), the `_x64.dmg` on an Intel Mac. Drag Perfect Launcher to Applications.
- **Windows 10 and 11 (64-bit):** the `-setup.exe`. It installs for your user only, no admin prompt. If SmartScreen warns about an unknown publisher, choose **More info → Run anyway**.
- **Linux (64-bit):** the `.AppImage` (make it executable and run it; it updates itself), the `.flatpak` (`flatpak install Perfect-Launcher.flatpak`; updates through Flatpak), or the `.deb` for Debian and Ubuntu. Signing in uses your desktop's keyring (GNOME Keyring or KWallet).

> **First launch on macOS:** until releases are notarized by Apple, macOS asks you to confirm once. Open the app, then go to **System Settings → Privacy & Security** and click **Open Anyway**. You never need Terminal or `xattr`.

## Build it yourself

Requirements: Rust (stable), Node 20+ and pnpm.

```sh
pnpm install && pnpm --dir ui install
pnpm tauri dev                    # run in development
pnpm tauri build --bundles app    # build the .app

# Releases: run the Release workflow from main (gh workflow run release.yml -f version=0.2.0).
# GitHub Actions builds both macOS .dmg files, the Windows installer and the Linux packages, and publishes one Release.
```

Perfect Launcher ships with its own Azure client ID. Forks should register their own and set `PERFECT_LAUNCHER_CLIENT_ID` at build time. A CurseForge API key goes in **Settings → Sources**.

### Layout

| Path | What |
|---|---|
| `crates/launcher-core` | The engine: version metadata, downloads, Java runtimes, loaders, Microsoft auth, Modrinth/CurseForge, modpacks. No UI code, testable on its own. |
| `src-tauri` | The desktop shell: commands, Keychain token storage, game process supervision. |
| `ui` | Svelte 5 front end using [@m3e/web](https://github.com/matraic/m3e) Material 3 components. |

`cargo run -p launcher-core --example smoke -- 1.21.4 fabric` installs a version + loader straight from the engine, handy for testing loaders.

## Privacy

Your Microsoft tokens are stored in the macOS Keychain or Windows Credential Manager. The app talks only to Microsoft, Xbox Live, Mojang, the mod loader sites, Modrinth, CurseForge and the custom sources you add, plus, once you set up sharing, public Nostr relays and Blossom servers (Settings → Sharing → Advanced). Messages to friends are end-to-end encrypted and wrapped so relays can't see who talks to whom; packs are encrypted with a new key each time, and only the friends you share with get that key. Your sharing key and API keys stay in the keychain. No analytics.

## License

[MIT](LICENSE). Not an official Minecraft product. Not approved by or associated with Mojang or Microsoft.
