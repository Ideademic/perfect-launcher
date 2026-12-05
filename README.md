# Perfect Launcher

A Minecraft: Java Edition launcher that just works.

- Microsoft sign-in via device code: no custom URI schemes are registered, so other apps' sign-in keeps working.
- Mojang's own Java runtimes are downloaded automatically. Nothing is quarantined, no `xattr` needed.
- Vanilla, Fabric, Quilt, Forge and NeoForge.
- Modrinth and CurseForge in one place.
- Material 3 Expressive UI with your own accent color.

## Layout

- `crates/launcher-core` — install/launch engine, auth, loaders. No UI dependency.
- `ui` — Svelte 5 front end.
- `src-tauri` — Tauri 2 shell: commands, Keychain account storage, game process supervision.

## Smoke test

```sh
cd crates/launcher-core
cargo run --example smoke -- 1.21.4              # vanilla
cargo run --example smoke -- 1.21.4 fabric 0.16.9
```
This installs into `crates/launcher-core/smoke-data` and launches with a dummy offline session (dev only; the app itself requires Microsoft sign-in).

## Run the app

```sh
pnpm --dir ui install
./ui/node_modules/.bin/tauri dev                  # development (run from the repo root)
./ui/node_modules/.bin/tauri build --bundles app  # builds target/release/bundle/macos/Perfect Launcher.app
```
Set `PERFECT_LAUNCHER_CLIENT_ID` at build time (or paste it in Settings → Advanced) once the Azure app is approved for Minecraft.
