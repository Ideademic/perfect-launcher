import { describe, expect, it } from "vitest";
import { renderMarkdown } from "../../sourceTool/markdown";
import { assetName, defaultTag, releaseLink, uniqueName } from "../../sourceTool/store.svelte";

describe("markdown preview", () => {
  it("renders the common parts", () => {
    expect(renderMarkdown("# Glow\n\nOres **glow** in *caves*.\n\n- one\n- two")).toBe("<h1>Glow</h1>\n<p>Ores <strong>glow</strong> in <em>caves</em>.</p>\n<ul><li>one</li><li>two</li></ul>");
    expect(renderMarkdown("```\n<b>x</b>\n```")).toBe("<pre><code>&lt;b&gt;x&lt;/b&gt;</code></pre>");
  });
  it("escapes HTML and keeps links out of the window", () => {
    expect(renderMarkdown("<script>alert(1)</script>")).toBe("<p>&lt;script&gt;alert(1)&lt;/script&gt;</p>");
    expect(renderMarkdown("[site](https://example.com) [bad](javascript:alert)")).toBe('<p><a href="#" data-href="https://example.com">site</a> bad</p>');
  });
});

describe("release names", () => {
  it("suggests today's tag", () => expect(defaultTag(new Date(2026, 11, 10))).toBe("12-10-2026-update"));
  it("avoids names in use", () => {
    expect(uniqueName("12-10-2026-update", ["12-10-2026-update"], false)).toBe("12-10-2026-update-2");
    expect(uniqueName("glow.jar", ["GLOW.jar", "glow-2.jar"])).toBe("glow-3.jar");
    expect(assetName("My Mod (1).jar")).toBe("My.Mod..1..jar");
  });
  it("reads release links", () => {
    expect(releaseLink("https://github.com/me/files/releases/download/t%201/a%2B.jar")).toEqual({ repo: "me/files", tag: "t 1", name: "a+.jar" });
    expect(releaseLink("https://cdn.example/a.jar")).toBeNull();
  });
});
