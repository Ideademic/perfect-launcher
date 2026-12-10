import { describe, expect, it } from "vitest";
import { inkFor, loaderIcon, LOADER_ICONS, parseIcon, randomIcon, SHAPES, SWATCHES, symbolIcon } from "../icons";

describe("parseIcon", () => {
  it("reads symbol icons", () => {
    expect(parseIcon("symbol:clover4:#a3c95b:grass")).toEqual({ type: "symbol", shape: "clover4", color: "#a3c95b", symbol: "grass" });
  });
  it("reads pictures", () => {
    expect(parseIcon("image:icon-123.png")).toEqual({ type: "image", file: "icon-123.png" });
  });
  it("falls back to the loader icon for nothing or garbage", () => {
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

describe("loader icons", () => {
  it("are valid symbol icons on known shapes, one per loader", () => {
    for (const kind of ["vanilla", "fabric", "neoforge", "quilt", "forge"]) {
      const p = parseIcon(LOADER_ICONS[kind]);
      expect(p.type).toBe("symbol");
      if (p.type === "symbol") expect(SHAPES[p.shape]).toBeDefined();
    }
  });
  it("use the agreed shapes and symbols", () => {
    expect(loaderIcon("neoforge")).toBe("symbol:diamond:#e0802b:local_fire_department");
    expect(loaderIcon("quilt")).toBe("symbol:clover8:#8e4585:view_quilt");
  });
  it("fall back to vanilla for an unknown loader", () => {
    expect(loaderIcon("rift")).toBe(LOADER_ICONS.vanilla);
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
