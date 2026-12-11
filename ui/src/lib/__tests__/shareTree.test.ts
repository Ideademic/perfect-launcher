import { describe, expect, it } from "vitest";
import type { ShareEntry } from "../api";
import { tick, toggle } from "../shareTree";

const f = (name: string): ShareEntry => ({ name, folder: false, files: 1, size: 1, default_on: false });
const d = (name: string, children: ShareEntry[]): ShareEntry => ({ name, folder: true, files: children.length, size: 1, default_on: false, children });
const tree = [
  d("config", [d("config/sodium", [f("config/sodium/a.json"), f("config/sodium/b.json")]), f("config/x.toml")]),
  f("options.txt"),
  d("saves", [d("saves/World", []), d("saves/Other", [])]),
];
const sorted = (s: Set<string>) => [...s].sort();

describe("share tree", () => {
  it("ticks a folder as a whole and shows parents as partly picked", () => {
    const s = toggle(tree, [], "config/sodium");
    expect(sorted(s)).toEqual(["config/sodium"]);
    expect(tick(tree[0], s)).toBe("some");
    expect(tick(tree[0].children![0].children![0], s)).toBe("on");
  });
  it("unticking inside a picked folder keeps the rest of it", () => {
    const s = toggle(tree, ["config"], "config/sodium/a.json");
    expect(sorted(s)).toEqual(["config/sodium/b.json", "config/x.toml"]);
  });
  it("picking every entry of a folder becomes the folder", () => {
    let s = toggle(tree, [], "saves/World");
    s = toggle(tree, s, "saves/Other");
    expect(sorted(s)).toEqual(["saves"]);
  });
  it("ticking a folder replaces picks inside it", () => {
    expect(sorted(toggle(tree, ["config/sodium/a.json", "options.txt"], "config"))).toEqual(["config", "options.txt"]);
  });
  it("unticking a picked folder clears it", () => {
    expect(sorted(toggle(tree, ["config", "options.txt"], "config"))).toEqual(["options.txt"]);
  });
});
