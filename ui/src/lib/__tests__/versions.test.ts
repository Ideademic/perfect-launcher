import { describe, expect, it } from "vitest";
import { LOADER_ORDER, versionNote, type VersionItem } from "../api";

const v = (id: string, kind: string, date = "2025-06-17T10:00:00+00:00"): VersionItem => ({ id, kind, release_time: date });

describe("versionNote", () => {
  it("leaves releases alone", () => expect(versionNote(v("1.21.4", "release"))).toBe(""));
  it("labels snapshots, pre-releases and release candidates", () => {
    expect(versionNote(v("25w14a", "snapshot"))).toBe(" (snapshot)");
    expect(versionNote(v("1.21.5-pre1", "snapshot"))).toBe(" (pre-release)");
    expect(versionNote(v("1.21.5-rc1", "snapshot"))).toBe(" (release candidate)");
  });
  it("labels April Fools versions", () => {
    expect(versionNote(v("24w14potato", "snapshot", "2024-04-01T12:00:00+00:00"))).toBe(" (April Fools)");
    expect(versionNote(v("22w13oneblockatatime", "snapshot", "2022-03-31T12:00:00+00:00"))).toBe(" (April Fools)");
    expect(versionNote(v("3D Shareware v1.34", "snapshot", "2019-03-31T12:00:00+00:00"))).toBe(" (April Fools)");
  });
  it("labels old betas and alphas", () => {
    expect(versionNote(v("b1.7.3", "old_beta"))).toBe(" (beta)");
    expect(versionNote(v("a1.2.6", "old_alpha"))).toBe(" (alpha)");
  });
});

describe("LOADER_ORDER", () => {
  it("is Vanilla, Fabric, NeoForge, Quilt, Forge", () => {
    expect(LOADER_ORDER).toEqual(["vanilla", "fabric", "neoforge", "quilt", "forge", "horizon"]);
  });
});
