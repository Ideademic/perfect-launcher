import { describe, expect, it } from "vitest";
import { resolveContrast, resolveMotion, rovingIndex } from "../a11y";

describe("resolveMotion", () => {
  it("follows the OS on system (and when unset)", () => {
    expect(resolveMotion("system", true)).toBe("reduced");
    expect(resolveMotion("system", false)).toBe("full");
    expect(resolveMotion(undefined, true)).toBe("reduced");
  });
  it("lets the setting win over the OS", () => {
    expect(resolveMotion("reduced", false)).toBe("reduced");
    expect(resolveMotion("full", true)).toBe("full");
  });
});

describe("resolveContrast", () => {
  it("follows the OS on system (and when unset)", () => {
    expect(resolveContrast("system", true)).toBe("high");
    expect(resolveContrast("system", false)).toBe("standard");
    expect(resolveContrast(undefined, false)).toBe("standard");
  });
  it("lets the setting win over the OS", () => {
    expect(resolveContrast("high", false)).toBe("high");
    expect(resolveContrast("standard", true)).toBe("standard");
  });
});

describe("rovingIndex", () => {
  it("moves and wraps like native radio buttons", () => {
    expect(rovingIndex("ArrowRight", 0, 3)).toBe(1);
    expect(rovingIndex("ArrowDown", 2, 3)).toBe(0);
    expect(rovingIndex("ArrowLeft", 0, 3)).toBe(2);
    expect(rovingIndex("ArrowUp", 1, 3)).toBe(0);
    expect(rovingIndex("Home", 2, 3)).toBe(0);
    expect(rovingIndex("End", 0, 3)).toBe(2);
  });
  it("ignores other keys and empty groups", () => {
    expect(rovingIndex("Enter", 0, 3)).toBeNull();
    expect(rovingIndex("ArrowRight", 0, 0)).toBeNull();
  });
});
