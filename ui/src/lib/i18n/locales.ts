// The languages Perfect Launcher speaks, and how an OS language list picks one.
// Pure (no Svelte), so it's unit-tested in __tests__/i18n.test.ts.

export const LOCALES = ["en-US", "es-419", "es-ES", "pt-BR"] as const;
export type Locale = (typeof LOCALES)[number];
export const DEFAULT_LOCALE: Locale = "en-US";

/** Each language's name in itself (shown first in Settings) and in English. */
export const LANGUAGE_NAMES: Record<Locale, { native: string; english: string }> = {
  "en-US": { native: "English (US)", english: "English (US)" },
  "es-419": { native: "Español (Latinoamérica)", english: "Spanish (Latin America)" },
  "es-ES": { native: "Español (España)", english: "Spanish (Spain)" },
  "pt-BR": { native: "Português (Brasil)", english: "Portuguese (Brazil)" },
};

export const isLocale = (s: unknown): s is Locale => typeof s === "string" && (LOCALES as readonly string[]).includes(s);

/** Regions whose Spanish is Latin American Spanish (UN M.49 "419", the Americas, and the US). */
const SPANISH_AMERICAS = new Set([
  "419", "AR", "BO", "BR", "BZ", "CL", "CO", "CR", "CU", "DO", "EC", "GT", "HN", "MX", "NI", "PA", "PE", "PR", "PY", "SV", "US", "UY", "VE",
  // UN M.49 area codes for the Americas.
  "005", "013", "021", "029", "003", "019",
]);

/** "es_MX.UTF-8", "es-mx", "es-Latn-MX" → language "es", region "MX". Null for junk. */
export function parseTag(raw: string): { language: string; region: string | null } | null {
  const tag = raw.trim().replace(/[.@].*$/, "").replace(/_/g, "-");
  if (!tag || tag === "C" || tag === "POSIX") return null;
  const parts = tag.split("-");
  const language = parts[0].toLowerCase();
  if (!/^[a-z]{2,3}$/.test(language)) return null;
  // Skip a script subtag (4 letters); the region is 2 letters or 3 digits.
  const region = parts.slice(1).find((p) => /^[A-Za-z]{2}$|^\d{3}$/.test(p));
  return { language, region: region ? region.toUpperCase() : null };
}

/** The supported locale for one OS language tag, or null when its language isn't one we have.
 *  Exact tags win; otherwise Spanish from the Americas → es-419, any other Spanish (Spain,
 *  Equatorial Guinea, no region…) → es-ES, any Portuguese → pt-BR, any English → en-US. */
export function matchOne(raw: string): Locale | null {
  const exact = LOCALES.find((l) => l.toLowerCase() === raw.trim().replace(/_/g, "-").toLowerCase());
  if (exact) return exact;
  const p = parseTag(raw);
  if (!p) return null;
  switch (p.language) {
    case "en": return "en-US";
    case "pt": return "pt-BR";
    case "es": return p.region && SPANISH_AMERICAS.has(p.region) ? "es-419" : "es-ES";
    default: return null;
  }
}

/** Walk the person's preferred languages in order; the first one we speak wins, else en-US. */
export function matchLocale(preferred: readonly string[]): Locale {
  for (const tag of preferred) {
    const m = matchOne(tag);
    if (m) return m;
  }
  return DEFAULT_LOCALE;
}
