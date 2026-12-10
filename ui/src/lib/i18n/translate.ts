// Catalog types and the pure lookup/interpolation/plural logic behind `t()`.
// No Svelte here, so it's unit-tested directly.
import type en from "./en-US";

/** A message with plural forms, chosen by `count` through Intl.PluralRules. `other` is required;
 *  a missing form falls back to `other`. (pt-BR counts 0 as "one"; es and pt use "many" for
 *  round millions; English never uses "zero", so write "No files" as its own message.) */
export interface Plural { zero?: string; one?: string; two?: string; few?: string; many?: string; other: string }
type Source = typeof en;

/** The shape every translation must have: the same keys as en-US, strings for strings,
 *  any plural forms where en-US has plural forms. Missing or extra keys are type errors. */
export type Catalog<T = Source> = {
  [K in keyof T]: T[K] extends string ? string : T[K] extends { other: string } ? Plural : Catalog<T[K]>;
};

/** Dotted paths to every message: "library.newInstance". */
export type Key<T = Source, P extends string = ""> = {
  [K in keyof T & string]: T[K] extends string | { other: string } ? `${P}${K}` : Key<T[K], `${P}${K}.`>;
}[keyof T & string];

type At<T, K extends string> = K extends `${infer H}.${infer R}` ? (H extends keyof T ? At<T[H], R> : never) : K extends keyof T ? T[K] : never;
type Names<S> = S extends `${string}{${infer N}}${infer R}` ? N | Names<R> : never;
type Holes<V> = V extends string ? Names<V> : V extends { other: string } ? Names<V[keyof V] & string> | "count" : never;
/** The `{placeholders}` a message takes (plurals always take `count`). */
export type Params<K extends Key> = Holes<At<Source, K>>;
export type Value = string | number;
/** `t(key)` for messages without placeholders, `t(key, { name })` for ones with them. */
export type Args<K extends Key> = [Params<K>] extends [never] ? [params?: Record<string, Value>] : [params: Record<Params<K>, Value>];

export type Messages = Catalog | Record<string, unknown>;

/** The message at a dotted path, or undefined. */
export function lookup(messages: unknown, key: string): string | Plural | undefined {
  let node: unknown = messages;
  for (const part of key.split(".")) {
    if (node === null || typeof node !== "object") return undefined;
    node = (node as Record<string, unknown>)[part];
  }
  if (typeof node === "string") return node;
  if (node && typeof node === "object" && typeof (node as Plural).other === "string") return node as Plural;
  return undefined;
}

const pluralRules = new Map<string, Intl.PluralRules>();
const numberFormats = new Map<string, Intl.NumberFormat>();
export function pluralRule(locale: string) {
  let r = pluralRules.get(locale);
  if (!r) pluralRules.set(locale, (r = new Intl.PluralRules(locale)));
  return r;
}
function numberFormat(locale: string) {
  let f = numberFormats.get(locale);
  if (!f) numberFormats.set(locale, (f = new Intl.NumberFormat(locale)));
  return f;
}

/** Pick the plural form for `count` (falls back to `other`). */
export function choosePlural(p: Plural, count: number, locale: string): string {
  const form = pluralRule(locale).select(count) as keyof Plural;
  return p[form] ?? p.other;
}

/** Fill `{name}` holes. Numbers are formatted for the locale (1,234 / 1.234); pass a string
 *  for numbers that must stay raw (ports, years, exit codes). Unknown holes stay as they are. */
export function interpolate(text: string, params: Record<string, Value> | undefined, locale: string): string {
  if (!params) return text;
  return text.replace(/\{(\w+)\}/g, (all, name: string) => {
    const v = params[name];
    return v === undefined ? all : typeof v === "number" ? numberFormat(locale).format(v) : v;
  });
}

/** Look `key` up in `messages`, falling back to `fallback` (en-US) and finally the key itself. */
export function translate(
  messages: unknown, fallback: unknown, locale: string, key: string, params?: Record<string, Value>,
  onMissing?: (key: string) => void,
): string {
  let msg = lookup(messages, key);
  let loc = locale;
  if (msg === undefined) {
    onMissing?.(key);
    msg = lookup(fallback, key);
    loc = "en-US";
  }
  if (msg === undefined) return key;
  const text = typeof msg === "string" ? msg : choosePlural(msg, Number(params?.count ?? 0), loc);
  return interpolate(text, params, locale);
}

/** Every message path in a catalog (for the parity test). */
export function keysOf(messages: unknown, prefix = ""): string[] {
  const out: string[] = [];
  for (const [k, v] of Object.entries(messages as Record<string, unknown>)) {
    const path = prefix + k;
    if (typeof v === "string" || (v && typeof v === "object" && typeof (v as Plural).other === "string")) out.push(path);
    else if (v && typeof v === "object") out.push(...keysOf(v, path + "."));
  }
  return out;
}

/** The `{placeholders}` used anywhere in a message (all plural forms together). */
export function placeholders(msg: string | Plural): Set<string> {
  const texts = typeof msg === "string" ? [msg] : Object.values(msg).filter((x): x is string => typeof x === "string");
  const out = new Set<string>();
  for (const t of texts) for (const m of t.matchAll(/\{(\w+)\}/g)) out.add(m[1]);
  return out;
}
