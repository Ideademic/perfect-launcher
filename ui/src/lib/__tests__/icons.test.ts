import { describe, expect, it } from "vitest";
import { fallbackIcon, inkFor, parseIcon, randomIcon, SHAPES, SWATCHES, symbolIcon } from "../icons";

describe("parseIcon", () => {
  it("reads symbol icons", () => {
    expect(parseIcon("symbol:clover4:#a3c95b:grass")).toEqual({ type: "symbol", shape: "clover4", color: "#a3c95b", symbol: "grass" });
  });
  it("reads pictures", () => {
    expect(parseIcon("image:icon-123.png")).toEqual({ type: "image", file: "icon-123.png" });
  });
  it("reads nothing or garbage as no icon", () => {
    for (const s of [null, undefined, "", "symbol:", "symbol:circle:red:x", "symbol:circle:#12345:x", "emoji:🙂"]) {
      expect(parseIcon(s)).toEqual({ type: "default" });
    }
  });
  it("replaces an unknown shape with a circle", () => {
    expect(parseIcon("symbol:blob:#000000:star")).toMatchObject({ shape: "circle" });
  });
  it("round-trips symbolIcon", () => {
    const i = symbolIcon("gem", "#546e7a", "handyman");
    const p = parseIcon(i);
    expect(p.type === "symbol" && symbolIcon(p.shape, p.color, p.symbol)).toBe(i);
  });
});

describe("fallbackIcon", () => {
  it("is a valid preset symbol icon, the same every time for one id", () => {
    for (const id of ["survival", "create-above-and-beyond", "a", "x-2", "imported-pack-1"]) {
      const p = parseIcon(fallbackIcon(id));
      expect(p.type).toBe("symbol");
      if (p.type === "symbol") { expect(SHAPES[p.shape]).toBeDefined(); expect(SWATCHES).toContain(p.color); }
      expect(fallbackIcon(id)).toBe(fallbackIcon(id));
    }
  });
  it("differs between instances", () => {
    const icons = new Set(["a", "b", "c", "d", "e", "f", "g", "h"].map(fallbackIcon));
    expect(icons.size).toBeGreaterThan(4);
  });
});

describe("inkFor", () => {
  it("picks dark ink on light colors and white on dark ones", () => {
    expect(inkFor("#ffffff")).toBe("#1b1b1f");
    expect(inkFor("#a3c95b")).toBe("#1b1b1f");
    expect(inkFor("#1b1b1f")).toBe("#ffffff");
    expect(inkFor("#546e7a")).toBe("#ffffff");
  });
});

describe("randomIcon", () => {
  it("always makes a valid symbol icon from the presets", () => {
    for (let n = 0; n < 50; n++) {
      const p = parseIcon(randomIcon());
      expect(p.type).toBe("symbol");
      if (p.type === "symbol") expect(SWATCHES).toContain(p.color);
    }
  });
});
