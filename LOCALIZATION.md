# Localization

Perfect Launcher's UI speaks four languages:

| Locale   | Shown in Settings as        | Notes                                   |
|----------|-----------------------------|-----------------------------------------|
| `en-US`  | English (US)                | Source language and fallback            |
| `es-419` | Español (Latinoamérica)     | Neutral Latin American Spanish          |
| `es-ES`  | Español (España)            | Castilian Spanish                       |
| `pt-BR`  | Português (Brasil)          | Brazilian Portuguese                    |

The English text in `ui/src/lib/i18n/en-US.ts` is the source of truth. Rust still answers in English
(see [Strings from Rust](#strings-from-rust)).

## How it works

`ui/src/lib/i18n/`:

| File                  | What it is |
|-----------------------|------------|
| `en-US.ts`            | Source catalog: nested groups of messages, `as const`. Bundled into the startup code. |
| `es-419.ts`, `es-ES.ts`, `pt-BR.ts` | Translations, typed `Catalog`, so a missing or extra key is a type error. Loaded on demand with a dynamic `import()`, so they stay out of the startup bundle. |
| `translate.ts`        | Types (`Catalog`, `Key`, `Params`) and the pure lookup / plural / interpolation code. |
| `locales.ts`          | The locale list, their names, and the OS-language matcher. |
| `index.svelte.ts`     | The runtime: `t()`, `setLanguage()`, `locale()`, and Intl formatters. |

- `t("library.newInstance")` returns the message in the active language. The active catalog lives in
  `$state`, so every template that calls `t()` re-renders when the language changes, with no reload.
- `t()` is typed: the key must exist in en-US, and a message with `{placeholders}` must get exactly
  those params (`t("app.crashed", { name })`). Plural messages always take `count`.
- A key missing from a translation at runtime falls back to en-US (with a `console.warn` in dev), then
  to the key itself. CI catches missing keys before that (type check + the parity test).
- **Strings computed once in a component's `<script>` don't update** when the language changes. Call
  `t()` in the template, in a `$derived`, or in a function called from the template. Module-level
  label tables are functions or getters for the same reason (`showInFiles()`, `stageLabel(stage)`,
  `loaderLabel.vanilla`).

### Placeholders

`"{name} crashed."` → `t("app.crashed", { name })`. Numbers passed as params are formatted for the
locale (`12,345` / `12.345`); pass a **string** for numbers that must stay raw: ports, exit codes,
years, Java major versions, Minecraft versions. Never build sentences by concatenating translated
pieces; give the whole sentence one key with placeholders, so word order can change.

### Markup inside a message

When part of a sentence is a button, `<code>` or `<strong>`, keep the sentence one message and split
it at a placeholder instead of using `{@html}`:

```svelte
{#each t("settings.updatedByFlatpak", { command: "\u0000" }).split("\u0000") as part, i}{#if i}<code>flatpak update</code>{/if}{part}{/each}
```

### Plurals

A plural message is an object with CLDR forms, chosen by `Intl.PluralRules` from `count`:

```ts
addedFiles: { one: "Added {count} file to {instance}", other: "Added {count} files to {instance}" },
```

- `other` is required; any form a message lacks falls back to `other`.
- English, Spanish and Portuguese use `one` and `other`. Spanish and Portuguese also have `many` (for
  round millions: "1 millón de archivos"); it's optional, and `other` is fine for our counts.
- **Brazilian Portuguese counts 0 as `one`** (CLDR `pt`: `i = 0..1`), so `pt-BR` "one" must read well
  with 0: "0 arquivo" is grammatical in pt-BR, but prefer a separate "No files" message where 0 is
  likely. Spanish (both) treats 0 as `other`, like English.
- A form may drop `{count}` ("Un archivo"), but `other` must keep it.

### Dates, numbers, sizes, durations

Use the helpers in `index.svelte.ts`, which use the active locale: `formatNumber`, `formatCompact`
(12K / 12 mil), `formatBytes` (1.4 MB / 1,4 MB), `formatGb`, `formatDate`, `formatDateTime`,
`formatDuration` ("3 h 20 min"), `formatAgo` (Intl.RelativeTimeFormat), `formatList` ("A, B y C").
Don't call `toLocaleString(undefined, …)`: that's the OS locale, not the app's language.

## Adding a string

1. Add it to `en-US.ts` in the group of the view or component it belongs to (`content.*` for the
   Content tab, `common.*` only for words used all over: Cancel, Delete, Play…).
2. Use it: `import { t } from "../lib/i18n/index.svelte"`, then `{t("content.empty")}`.
3. Add the same key to `es-419.ts`, `es-ES.ts` and `pt-BR.ts`. `svelte-check` fails until you do. If you
   can't translate it yet, copy the English text and mark it `// TODO(i18n)` so a translator finds it;
   the app still works.
4. `pnpm --dir ui test` checks that every catalog has the same keys, the same placeholders, and plural
   messages in the same places.

Keep in English: product and brand names (Perfect Launcher, Minecraft, Modrinth, CurseForge, Fabric,
Forge, NeoForge, Quilt, Java, Microsoft, Xbox, Flatpak, Finder), file names and extensions (`.mrpack`,
`level.dat`, `mods/`), keyboard keys (Shift, ⌘, Ctrl), command lines, and Minecraft version ids.

## Adding a language

1. Add the tag to `LOCALES` and its names to `LANGUAGE_NAMES` in `locales.ts`; extend `matchOne` if
   the new language needs a regional rule.
2. Copy `es-ES.ts` (or the closest language) to `<tag>.ts` and translate it. Keep `const messages: Catalog`.
3. Add a loader line to `loaders` in `index.svelte.ts`.
4. Add it to `catalogs` in `ui/src/lib/__tests__/i18n.test.ts` and add matcher cases.
5. Add the language to `CFBundleLocalizations` in `src-tauri/Info.plist` (macOS then shows its own
   menus and file dialogs in that language too).
6. Add a glossary column below, matching Minecraft's own translation of the game's terms.

## Choosing the language

Settings → General → Language: "System (…)" (the default, `settings.language = null`) or one of the four.
The choice is saved in `settings.json` (`Settings.language`, `Option<String>` in `src-tauri/src/store.rs`).

"System" walks the OS's preferred languages **in order** and takes the first one we speak:

1. An exact tag wins (`es-419`, `pt-BR`, case and `_` don't matter).
2. Otherwise by language and region:
   - Spanish from Spain (`es-ES`) → `es-ES`.
   - Every other Spanish (`es` with no region, `es-MX`, `es-AR`, `es-US`, `es-GQ`, `es-PH`, …) → `es-419`.
   - Any Portuguese (`pt`, `pt-PT`, `pt-AO`) → `pt-BR`.
   - Any English → `en-US`.
3. Nothing matched → `en-US`.

So `["fr-FR", "es-MX"]` gives `es-419`, and `["en-GB", "es-ES"]` gives `en-US`. Encodings and modifiers
from Linux (`es_MX.UTF-8@euro`) and script subtags (`es-Latn-MX`) are ignored.

Where the list comes from: in the app, the `system_locales` command (Rust, `sys-locale`), because
WKWebView's `navigator.languages` only lists languages the app bundle declares. In the browser mock,
`navigator.languages`.

## Testing

- `pnpm --dir ui test`: matcher cases, catalog key and placeholder parity, plural rules (pt-BR 0 is
  singular), `t()` fallback.
- `pnpm --dir ui exec svelte-check --tsconfig ./tsconfig.app.json`: missing keys in a translation and
  wrong params at call sites are type errors.
- By eye: `pnpm --dir ui dev`, open Settings → General → Language, and pick each language; it switches at once.
  The mock keeps the choice until reload. To test "System", change the browser's language list.
  Spanish and Portuguese run 20–30% longer than English: check the nav rail, toolbars, chips, menus
  and dialogs, at the default window size (1100×720) and the minimum (820×560). Fix overflow with
  wrapping, or ellipsis plus a `title`, never by dropping a feature. Button groups (`Choice.svelte`)
  wrap to a second row, toolbars and bars wrap, chips don't break inside.
- In the console of the mock, `document.documentElement.lang` shows the active locale.

## Strings from Rust

Commands return `Result<T, String>` and the string is shown as is, in English. The plan:

1. **Now:** `Settings.language` is in the Rust settings, so the shell can read the UI language. The one
   structured error, `NEEDS_JAVA:{major}:{component}:{intel}:{minecraft}`, is already turned into a
   translated prompt by the UI. Crash summaries, site notices and other engine text stay English.
2. **Next:** for the most common errors, return a stable code instead of a sentence, in the same
   `CODE:arg:arg` shape as `NEEDS_JAVA` (e.g. `ACCOUNT_SIGN_IN_AGAIN`, `INSTANCE_RUNNING:{name}`,
   `OFFLINE`), parse it in `api.ts` next to `parseNeedsJava`, and map it to an `errors.*` key in the
   catalogs. Anything not coded still shows the English sentence, so this can go one error at a time.
3. **Maybe:** if many engine messages need translating, add a small Rust catalog keyed the same way,
   chosen by `Settings.language` (falling back to the system locale with the same matcher rules).

## Glossary

Minecraft's own translations (`es_mx`, `es_es`, `pt_br` in the game) decide the game's terms.

| English            | es-419                       | es-ES                        | pt-BR                       |
|--------------------|------------------------------|------------------------------|-----------------------------|
| Instance           | Instancia                    | Instancia                    | Instância                   |
| Library (nav)      | Biblioteca                   | Biblioteca                   | Biblioteca                  |
| Browse (nav)       | Explorar                     | Explorar                     | Explorar                    |
| Settings           | Configuración                | Ajustes                      | Configurações               |
| Skin               | Aspecto                      | Aspecto                      | Skin                        |
| Cape               | Capa                         | Capa                         | Capa                        |
| World              | Mundo                        | Mundo                        | Mundo                       |
| Server             | Servidor                     | Servidor                     | Servidor                    |
| Mod / Mods         | Mod / Mods                   | Mod / Mods                   | Mod / Mods                  |
| Modpack            | Modpack                      | Modpack                      | Modpack                     |
| Mod loader         | Cargador de mods             | Cargador de mods             | Carregador de mods          |
| Resource pack      | Paquete de recursos          | Paquete de recursos          | Pacote de recursos          |
| Data pack          | Paquete de datos             | Paquete de datos             | Pacote de dados             |
| Shaders / shader pack | Shaders / paquete de shaders | Shaders / paquete de shaders | Shaders / pacote de shaders |
| Snapshot           | Snapshot                     | Snapshot                     | Snapshot                    |
| April Fools (version) | broma del 1 de abril      | broma del 1 de abril         | Primeiro de Abril           |
| Survival / Creative / Adventure / Spectator / Hardcore | Supervivencia / Creativo / Aventura / Espectador / Extremo | Supervivencia / Creativo / Aventura / Espectador / Extremo | Sobrevivência / Criativo / Aventura / Espectador / Hardcore |
| Cheats             | Trucos                       | Trucos                       | Comandos                    |
| Screenshot         | Captura de pantalla          | Captura de pantalla          | Captura de tela             |
| Backup             | Copia de seguridad           | Copia de seguridad           | Backup                      |
| Play               | Jugar                        | Jugar                        | Jogar                       |
| Crash (n.) / crashed | Cierre inesperado / se cerró inesperadamente | Cierre inesperado / se ha cerrado inesperadamente | Travamento / travou |
| Download (v.)      | Descargar                    | Descargar                    | Baixar                      |
| Update (n.)        | Actualización                | Actualización                | Atualização                 |
| File / Folder      | Archivo / Carpeta            | Archivo / Carpeta            | Arquivo / Pasta             |
| Computer           | computadora (equipo)         | ordenador                    | computador                  |
| this Mac / this PC | esta Mac / esta PC           | este Mac / este PC           | este Mac / este PC          |
| Trash / Recycle Bin | Papelera / Papelera de reciclaje | Papelera / Papelera de reciclaje | Lixeira / Lixeira   |
| Show in Finder / Explorer | Mostrar en Finder / en el Explorador de archivos | Mostrar en el Finder / en el Explorador de archivos | Mostrar no Finder / no Explorador de Arquivos |
| Desktop / Applications / Start menu | Escritorio / Aplicaciones / menú Inicio | Escritorio / Aplicaciones / menú Inicio | Área de Trabalho / Aplicativos / menu Iniciar |
| Shortcut           | Acceso directo               | Acceso directo               | Atalho                      |
| Sign in / out      | Iniciar / Cerrar sesión      | Iniciar / Cerrar sesión      | Entrar / Sair               |
| Account            | Cuenta                       | Cuenta                       | Conta                       |
| Pin / Unpin        | Fijar / Dejar de fijar       | Fijar / Dejar de fijar       | Fixar / Desafixar           |
| Lock (a version)   | Bloquear                     | Bloquear                     | Bloquear                    |
| Dependency / library (mod) | Dependencia / biblioteca | Dependencia / biblioteca | Dependência / biblioteca |
| Log                | Registro                     | Registro                     | Log                         |
| Memory             | Memoria                      | Memoria                      | Memória                     |
| Share (v.) / Sharing | Compartir                  | Compartir                    | Compartilhar                |
| Friend key (npub)  | Clave de amigo               | Clave de amigo               | Chave de amigo              |
| Push (an update)   | Enviar (una actualización)   | Enviar (una actualización)   | Enviar (uma atualização)    |
| Relay (Nostr)      | Relay                        | Relay                        | Relay                       |

## Style

All languages: short, plain sentences like the English; buttons say what they do; no exclamation
marks; keep "…" (one character) where English has it; keep typographic quotes of the language
(“…” in English and Portuguese, «…» or “…” in Spanish: we use “…” everywhere for consistency).

- **es-419**: neutral Latin American Spanish, *tú* for the person, *ustedes* for plural you, no
  *vosotros*. "computadora", "archivo", "descargar", "esta Mac". Avoid regionalisms (no "vos", no
  Mexican- or Argentine-only words). Buttons in the infinitive ("Guardar", "Cancelar").
- **es-ES**: Castilian, *tú*; *vosotros* only where a plural address is truly natural (rare in a
  launcher). "ordenador", "archivo" (not "fichero" in UI text), "Ajustes", "este Mac". Buttons in the
  infinitive.
- **pt-BR**: Brazilian Portuguese, *você*. "computador", "arquivo", "baixar", "pasta", "Configurações",
  "Lixeira". Buttons in the infinitive ("Salvar", "Cancelar"). Avoid European Portuguese forms
  ("ficheiro", "ecrã", "transferir").
