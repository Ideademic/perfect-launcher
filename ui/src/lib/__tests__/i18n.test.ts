import { describe, expect, it, vi } from "vitest";
import en from "../i18n/en-US";
import es419 from "../i18n/es-419";
import esES from "../i18n/es-ES";
import ptBR from "../i18n/pt-BR";
import { LOCALES, matchLocale, matchOne, parseTag } from "../i18n/locales";
import { choosePlural, interpolate, keysOf, lookup, placeholders, translate } from "../i18n/translate";

const catalogs = { "es-419": es419, "es-ES": esES, "pt-BR": ptBR } as const;

describe("locale matching", () => {
  it("takes exact tags", () => {
    for (const l of LOCALES) expect(matchOne(l)).toBe(l);
    expect(matchOne("es_419")).toBe("es-419");
    expect(matchOne("pt-br")).toBe("pt-BR");
  });
  it("sends every Spanish except Spain's to es-419", () => {
    for (const tag of ["es", "ES", "es-MX", "es-AR", "es-CO", "es-US", "es-CL", "es-PE", "es-GQ", "es-PH", "es_MX.UTF-8", "es-Latn-MX", "es-005"]) expect(matchOne(tag)).toBe("es-419");
  });
  it("sends Spain's Spanish to es-ES", () => {
    for (const tag of ["es-ES", "es_ES.UTF-8@euro", "es-Latn-ES"]) expect(matchOne(tag)).toBe("es-ES");
  });
  it("sends any Portuguese to pt-BR and any English to en-US", () => {
    for (const tag of ["pt", "pt-PT", "pt-AO", "pt_BR.UTF-8"]) expect(matchOne(tag)).toBe("pt-BR");
    for (const tag of ["en", "en-GB", "en-AU", "en_US.UTF-8"]) expect(matchOne(tag)).toBe("en-US");
  });
  it("walks the whole list before falling back", () => {
    expect(matchLocale(["fr-FR", "de", "es-MX", "en-US"])).toBe("es-419");
    expect(matchLocale(["ja-JP", "pt-PT"])).toBe("pt-BR");
    expect(matchLocale(["en-GB", "es-ES"])).toBe("en-US");
    expect(matchLocale(["fr", "C", ""])).toBe("en-US");
    expect(matchLocale([])).toBe("en-US");
  });
  it("parses messy tags", () => {
    expect(parseTag("es_MX.UTF-8")).toEqual({ language: "es", region: "MX" });
    expect(parseTag("zh-Hant-TW")).toEqual({ language: "zh", region: "TW" });
    expect(parseTag("C")).toBeNull();
    expect(parseTag("POSIX")).toBeNull();
  });
});

describe("catalogs", () => {
  const enKeys = keysOf(en).sort();
  for (const [name, cat] of Object.entries(catalogs)) {
    it(`${name} has exactly en-US's keys`, () => expect(keysOf(cat).sort()).toEqual(enKeys));
    it(`${name} uses the same placeholders as en-US`, () => {
      const wrong: string[] = [];
      for (const k of enKeys) {
        const a = lookup(en, k)!, b = lookup(cat, k);
        if (b === undefined) continue;
        const pa = placeholders(a), pb = placeholders(b);
        // Plurals always get `count`; a form may leave it out ("un archivo").
        if (typeof a !== "string") { pa.add("count"); pb.add("count"); }
        if ([...pa].sort().join() !== [...pb].sort().join()) wrong.push(`${k}: {${[...pa]}} vs {${[...pb]}}`);
      }
      expect(wrong).toEqual([]);
    });
    it(`${name} plural messages are plurals in en-US too`, () => {
      for (const k of keysOf(cat)) expect(typeof lookup(cat, k)).toBe(typeof lookup(en, k));
    });
  }
  it("en-US has no empty messages", () => {
    for (const k of enKeys) {
      const m = lookup(en, k)!;
      for (const text of typeof m === "string" ? [m] : Object.values(m)) expect(text, k).not.toBe("");
    }
  });
});

describe("plurals", () => {
  const p = { one: "{count} file", other: "{count} files" };
  it("follows English", () => {
    expect(choosePlural(p, 1, "en-US")).toBe("{count} file");
    expect(choosePlural(p, 0, "en-US")).toBe("{count} files");
    expect(choosePlural(p, 2, "en-US")).toBe("{count} files");
  });
  it("counts 0 as singular in Brazilian Portuguese, not in Spanish", () => {
    expect(choosePlural(p, 0, "pt-BR")).toBe("{count} file");
    expect(choosePlural(p, 0, "es-ES")).toBe("{count} files");
    expect(choosePlural(p, 0, "es-419")).toBe("{count} files");
  });
  it("falls back to other for forms a message doesn't have", () => {
    // Spanish uses "many" for round millions.
    expect(choosePlural(p, 1_000_000, "es-ES")).toBe("{count} files");
    expect(choosePlural({ ...p, many: "{count} de archivos" }, 1_000_000, "es-ES")).toBe("{count} de archivos");
  });
});

describe("translate", () => {
  const messages = { a: { hi: "Hola {name}", files: { one: "{count} archivo", other: "{count} archivos" } } };
  const fallback = { a: { hi: "Hi {name}", files: { one: "{count} file", other: "{count} files" }, only: "Only English" } };
  it("interpolates and formats numbers for the locale", () => {
    expect(translate(messages, fallback, "es-ES", "a.hi", { name: "Ana" })).toBe("Hola Ana");
    expect(translate(messages, fallback, "es-ES", "a.files", { count: 1 })).toBe("1 archivo");
    expect(translate(messages, fallback, "es-ES", "a.files", { count: 12345 })).toBe("12.345 archivos");
    expect(translate(messages, fallback, "en-US", "a.files", { count: 12345 }, )).toBe("12,345 archivos");
  });
  it("falls back to en-US, then to the key, and reports the miss", () => {
    const miss = vi.fn();
    expect(translate(messages, fallback, "es-ES", "a.only", undefined, miss)).toBe("Only English");
    expect(miss).toHaveBeenCalledWith("a.only");
    expect(translate(messages, fallback, "es-ES", "a.nothing")).toBe("a.nothing");
  });
  it("leaves unknown holes and keeps strings raw", () => {
    expect(interpolate("{a} {b}", { a: "25565" }, "en-US")).toBe("25565 {b}");
  });
  it("t() works against the real catalog", async () => {
    const { t, setLanguage, locale } = await import("../i18n/index.svelte");
    expect(t("common.cancel")).toBe("Cancel");
    expect(t("time.playedDaysAgo", { count: 1 })).toBe("Played 1 day ago");
    await setLanguage("pt-BR");
    expect(locale()).toBe("pt-BR");
    expect(t("common.cancel")).toBe(ptBR.common.cancel);
    await setLanguage("en-US");
  });
});
