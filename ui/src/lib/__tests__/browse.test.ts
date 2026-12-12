import { describe, expect, it } from "vitest";
import { fitsInstance, newestTarget, refsOf, sourceTabs } from "../browse";
import type { FileRef } from "../api";

const f = (id: string, mc: string[], loaders: string[]): FileRef => ({
  source: "modrinth", project_id: "p", version_id: id, version_name: id, filename: `${id}.jar`, url: "u", sha1: null, size: null,
  required_deps: [], page: "", published: "", game_versions: mc, loaders,
});
const releases = ["1.21.4", "1.21.1", "1.20.1"];

describe("newestTarget", () => {
  it("picks the newest release and the first loader in LOADER_ORDER", () => {
    const vs = [f("a", ["1.21.1"], ["forge", "fabric"]), f("b", ["1.21.4"], ["forge"]), f("c", ["1.21.4"], ["neoforge", "quilt"])];
    const t = newestTarget(vs, "mod", releases);
    expect(t && [t.minecraft, t.loader, t.file.version_id]).toEqual(["1.21.4", "neoforge", "c"]);
  });
  it("skips snapshots and unknown versions", () => {
    const t = newestTarget([f("s", ["25w02a"], ["fabric"]), f("r", ["1.20.1"], ["fabric"])], "mod", releases);
    expect(t?.minecraft).toBe("1.20.1");
    expect(newestTarget([f("s", ["25w02a"], ["fabric"])], "mod", releases)).toBeNull();
  });
  it("uses vanilla for packs, and makes nothing for shaders or modpacks", () => {
    expect(newestTarget([f("p", ["1.21.1"], [])], "resourcepack", releases)?.loader).toBe("vanilla");
    expect(newestTarget([f("p", ["1.21.1"], [])], "datapack", releases)?.minecraft).toBe("1.21.1");
    expect(newestTarget([f("p", ["1.21.1"], [])], "shader", releases)).toBeNull();
    expect(newestTarget([f("p", ["1.21.1"], ["fabric"])], "modpack", releases)).toBeNull();
  });
});

describe("fitsInstance", () => {
  it("matches Minecraft version and loader like the engine", () => {
    const m = f("m", ["1.21.4"], ["fabric"]);
    expect(fitsInstance(m, "1.21.4", "fabric", "mod")).toBe(true);
    expect(fitsInstance(m, "1.21.4", "quilt", "mod")).toBe(true);
    expect(fitsInstance(m, "1.21.4", "forge", "mod")).toBe(false);
    expect(fitsInstance(m, "1.21.4", "vanilla", "mod")).toBe(false);
    expect(fitsInstance(m, "1.20.1", "fabric", "mod")).toBe(false);
    expect(fitsInstance(f("r", ["1.21.4"], []), "1.21.4", "vanilla", "resourcepack")).toBe(true);
  });
});

describe("sourceTabs", () => {
  const hit = { source: "curseforge" as const, id: "238222", others: [
    { source: "custom:friends" as const, id: "jei", slug: "jei", url: "", downloads: 1 },
    { source: "modrinth" as const, id: "u6dRKJwZ", slug: "jei", url: "", downloads: 2 },
  ] };
  const order = (keys: string[]) => (s: string) => { const i = keys.indexOf(s); return i < 0 ? 1e6 : i; };
  it("puts the highest-priority source first", () => {
    expect(sourceTabs(hit, order(["modrinth", "curseforge", "custom:friends"])).map((r) => r.id)).toEqual(["u6dRKJwZ", "238222", "jei"]);
    // Modrinth and CurseForge are equal: whichever is first in Settings → Sources wins.
    expect(sourceTabs(hit, order(["curseforge", "custom:friends", "modrinth"])).map((r) => r.source)).toEqual(["curseforge", "custom:friends", "modrinth"]);
  });
  it("keeps the hit's own order for sources without a rank, and one tab per source", () => {
    expect(sourceTabs(hit, () => 0).map((r) => r.source)).toEqual(["curseforge", "custom:friends", "modrinth"]);
    const twice = { ...hit, others: [...hit.others, { source: "modrinth" as const, id: "other", slug: "", url: "", downloads: 0 }] };
    expect(sourceTabs(twice, order(["modrinth"])).map((r) => r.id)).toEqual(["u6dRKJwZ", "238222", "jei"]);
  });
  it("is one tab for a one-source project", () => {
    expect(sourceTabs({ source: "modrinth", id: "x", others: [] }, () => 0)).toEqual(refsOf({ source: "modrinth", id: "x", others: [] }));
  });
});
