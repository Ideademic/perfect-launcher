import { describe, expect, it } from "vitest";
import { cleanAttr, cleanHref, cleanSrc, markdownToHtml, tagAction } from "../richText";

describe("markdownToHtml", () => {
  it("renders headings, paragraphs, emphasis and code", () => {
    expect(markdownToHtml("# Title\n\nSome **bold** and *it* and `a < b`.")).toBe("<h1>Title</h1>\n<p>Some <strong>bold</strong> and <em>it</em> and <code>a &lt; b</code>.</p>");
  });
  it("renders links, images inside links, reference links and bare URLs", () => {
    expect(markdownToHtml("[![badge](https://img/b.svg)](https://x.org)")).toBe('<p><a href="https://x.org"><img src="https://img/b.svg" alt="badge"></a></p>');
    expect(markdownToHtml("See [docs][d].\n\n[d]: https://docs.example")).toBe('<p>See <a href="https://docs.example">docs</a>.</p>');
    expect(markdownToHtml("Go to https://modrinth.com/mod/sodium.")).toBe('<p>Go to <a href="https://modrinth.com/mod/sodium">https://modrinth.com/mod/sodium</a>.</p>');
  });
  it("renders lists, nested lists and tables", () => {
    expect(markdownToHtml("- a\n- b\n  - c\n\n1. one\n2. two")).toBe("<ul><li>a</li><li>b\n<ul><li>c</li></ul></li></ul>\n<ol><li>one</li><li>two</li></ol>");
    expect(markdownToHtml("| A | B |\n|:--|--:|\n| 1 | 2 |")).toBe('<table><thead><tr><th align="left">A</th><th align="right">B</th></tr></thead><tbody><tr><td align="left">1</td><td align="right">2</td></tr></tbody></table>');
  });
  it("passes raw HTML blocks through (sanitized later) and keeps code fences literal", () => {
    expect(markdownToHtml('<center><img src="https://a/b.png"></center>')).toBe('<center><img src="https://a/b.png"></center>');
    expect(markdownToHtml("```\n<script>x</script>\n```")).toBe("<pre><code>&lt;script&gt;x&lt;/script&gt;</code></pre>");
  });
});

describe("sanitizer rules", () => {
  it("drops dangerous tags, unwraps unknown ones, links iframes", () => {
    expect(tagAction("script")).toBe("drop");
    expect(tagAction("STYLE")).toBe("drop");
    expect(tagAction("form")).toBe("drop");
    expect(tagAction("iframe")).toBe("link");
    expect(tagAction("font")).toBe("unwrap");
    expect(tagAction("p")).toBe("keep");
  });
  it("only keeps http(s) links, unwrapping CurseForge's linkout", () => {
    expect(cleanHref("javascript:alert(1)", null)).toBeNull();
    expect(cleanHref("data:text/html,x", null)).toBeNull();
    expect(cleanHref("/minecraft/mc-mods/jei", "https://www.curseforge.com")).toBe("https://www.curseforge.com/minecraft/mc-mods/jei");
    expect(cleanHref("/linkout?remoteUrl=https%253a%252f%252fgithub.com%252fmezz%252fJustEnoughItems", "https://www.curseforge.com")).toBe("https://github.com/mezz/JustEnoughItems");
  });
  it("only loads https or raster data images", () => {
    expect(cleanSrc("http://media.forgecdn.net/a.png", null)).toBe("https://media.forgecdn.net/a.png");
    expect(cleanSrc("data:image/svg+xml;base64,PHN2Zz4=", null)).toBeNull();
    expect(cleanSrc("data:image/png;base64,iVBORw0K", null)).toBe("data:image/png;base64,iVBORw0K");
    expect(cleanSrc("file:///etc/passwd", null)).toBeNull();
  });
  it("keeps only safe attributes", () => {
    expect(cleanAttr("div", "onclick", "x()", null)).toBeNull();
    expect(cleanAttr("p", "style", "position:fixed; text-align: center", null)).toEqual(["style", "text-align:center"]);
    expect(cleanAttr("p", "style", "position:fixed", null)).toBeNull();
    expect(cleanAttr("a", "href", "https://x.org", null)).toEqual(["data-href", "https://x.org/"]);
    expect(cleanAttr("img", "width", "120px", null)).toEqual(["width", "120"]);
    expect(cleanAttr("div", "class", "x", null)).toBeNull();
  });
});
