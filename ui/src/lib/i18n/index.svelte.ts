// The UI's translations. `t("library.newInstance")` reads the active catalog, which lives in
// $state, so every template using it re-renders when the language changes. en-US is bundled;
// the other catalogs are loaded on demand. See LOCALIZATION.md.
import en from "./en-US";
import { DEFAULT_LOCALE, isLocale, LANGUAGE_NAMES, matchLocale, type Locale } from "./locales";
import { translate, type Args, type Catalog, type Key } from "./translate";

export { LOCALES, LANGUAGE_NAMES, matchLocale, type Locale } from "./locales";
export type { Key } from "./translate";

const loaders: Record<Exclude<Locale, "en-US">, () => Promise<{ default: Catalog }>> = {
  "es-419": () => import("./es-419"),
  "es-ES": () => import("./es-ES"),
  "pt-BR": () => import("./pt-BR"),
};

const current = $state({ locale: DEFAULT_LOCALE as Locale, system: DEFAULT_LOCALE as Locale });
// The catalog itself is big and never mutated: keep it out of the deep proxy.
let messages = $state.raw<Catalog>(en);

const warned = new Set<string>();
const onMissing = import.meta.env.DEV
  ? (key: string) => { if (!warned.has(key)) { warned.add(key); console.warn(`[i18n] ${current.locale} is missing "${key}"; using en-US`); } }
  : undefined;

/** Translate `key` into the active language. Plural messages take `count`. */
export function t<K extends Key>(key: K, ...args: Args<K>): string {
  return translate(messages, en, current.locale, key, args[0] as Record<string, string | number> | undefined, onMissing);
}

/** The active locale ("es-419"). Reactive. */
export const locale = () => current.locale;
/** The locale "System" resolves to on this computer. */
export const systemLocale = () => current.system;

/** The OS's preferred languages, most preferred first. The webview's navigator.languages
 *  doesn't follow the OS everywhere (WKWebView only reports languages the app bundle declares),
 *  so the app asks Rust (sys-locale); the browser mock uses navigator.languages. */
async function osLanguages(): Promise<string[]> {
  const nav = typeof navigator !== "undefined" ? [...(navigator.languages ?? []), navigator.language].filter(Boolean) : [];
  if (typeof window !== "undefined" && "__TAURI_INTERNALS__" in window) {
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      const os = await invoke<string[]>("system_locales");
      if (os.length) return os;
    } catch { /* older shell: fall through */ }
  }
  return nav;
}

let systemDetected: Promise<Locale> | null = null;

/** Switch to `choice` (a locale, or null/"system" to follow the OS). Loads its catalog first,
 *  so the switch happens in one render. Unknown choices follow the OS. */
export async function setLanguage(choice: string | null | undefined) {
  systemDetected ??= osLanguages().then(matchLocale).catch(() => DEFAULT_LOCALE);
  current.system = await systemDetected;
  const next: Locale = isLocale(choice) ? choice : current.system;
  const catalog = next === "en-US" ? en : (await loaders[next]().catch(() => ({ default: en }))).default;
  messages = catalog;
  current.locale = next;
  if (typeof document !== "undefined") document.documentElement.lang = next;
}

/** "Español (Latinoamérica)". */
export const nativeName = (l: Locale) => LANGUAGE_NAMES[l].native;

// ---------- Intl formatting in the active language ----------

/** 1,234 / 1.234 / 1 234. */
export const formatNumber = (n: number, opts?: Intl.NumberFormatOptions) => new Intl.NumberFormat(current.locale, opts).format(n);
/** 12K / 1.2M / 12 mil. */
export const formatCompact = (n: number) => formatNumber(n, { notation: "compact", maximumFractionDigits: 1 });

/** File sizes: "512 KB", "1.4 MB", "2.05 GB" with the locale's decimal separator. */
export function formatBytes(b: number, opts: { minKb?: boolean } = {}): string {
  const KB = 1024, MB = KB ** 2, GB = KB ** 3;
  if (b < KB && !opts.minKb) return `${formatNumber(b)} B`;
  if (b < MB) return `${formatNumber(Math.max(opts.minKb ? 1 : 0, b / KB), { maximumFractionDigits: opts.minKb ? 0 : 1 })} KB`;
  if (b < GB) return `${formatNumber(b / MB, { maximumFractionDigits: 1, minimumFractionDigits: 1 })} MB`;
  return `${formatNumber(b / GB, { maximumFractionDigits: 2, minimumFractionDigits: 1 })} GB`;
}
/** Memory amounts from MB: "4 GB", "4.5 GB". */
export const formatGb = (mb: number, digits = mb % 1024 ? 1 : 0) =>
  `${formatNumber(mb / 1024, { maximumFractionDigits: digits, minimumFractionDigits: digits })} GB`;

/** A date (and time) in the active language. `when` is ms, an ISO string or a Date. */
export function formatDate(when: number | string | Date, opts: Intl.DateTimeFormatOptions = { dateStyle: "medium" }): string {
  const d = when instanceof Date ? when : new Date(when);
  return isNaN(+d) ? "" : d.toLocaleString(current.locale, opts);
}
export const formatDateTime = (when: number | string | Date) => formatDate(when, { dateStyle: "medium", timeStyle: "short" });

/** "3 h 20 min", "42 min", "under a minute". */
export function formatDuration(secs: number): string {
  if (secs < 60) return t("time.underAMinute");
  const m = Math.floor(secs / 60);
  if (m < 60) return t("time.minutes", { m });
  const h = Math.floor(m / 60), rest = m % 60;
  return h >= 10 || rest === 0 ? t("time.hours", { h }) : t("time.hoursMinutes", { h, m: rest });
}

/** "5 min ago", "yesterday", "3 days ago" (Intl.RelativeTimeFormat). */
export function formatAgo(when: number | string | Date, now = Date.now()): string {
  const s = (now - (when instanceof Date ? +when : new Date(when).getTime())) / 1000;
  const rtf = new Intl.RelativeTimeFormat(current.locale, { numeric: "auto", style: "short" });
  if (s < 60) return rtf.format(0, "second");
  if (s < 3600) return rtf.format(-Math.floor(s / 60), "minute");
  if (s < 86400) return rtf.format(-Math.floor(s / 3600), "hour");
  const d = Math.floor(s / 86400);
  if (d < 30) return new Intl.RelativeTimeFormat(current.locale, { numeric: "auto" }).format(-d, "day");
  return formatDate(when);
}

/** "A, B and C" / "A, B y C" / "A, B e C". */
export const formatList = (items: string[], type: "conjunction" | "disjunction" = "conjunction") =>
  new Intl.ListFormat(current.locale, { type }).format(items);
