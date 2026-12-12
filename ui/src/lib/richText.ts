// Project descriptions and changelogs: Markdown (Modrinth, custom sources; raw HTML allowed inside, as on
// Modrinth) or HTML (CurseForge), turned into safe HTML for {@html}. Everything goes through `sanitize`, an
// allowlist rebuilt from an inert DOMParser document: no scripts, styles, frames, forms, event handlers or
// non-https resources survive. Links become data-href (opened in the browser by the page, never navigating the
// window). Loaded on demand with the project page and changelogs.

// ---------- Markdown (CommonMark-ish subset + GFM tables, strikethrough, autolinks) ----------

const escHtml = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
const escAttr = (s: string) => escHtml(s).replace(/"/g, "&quot;");

type Refs = Map<string, { url: string; title: string }>;

/** Inline Markdown in one block of text. Raw HTML tags pass through (sanitized later). */
function inline(src: string, refs: Refs, held: string[] = []): string {
  const top = held.length === 0;
  const hold = (html: string) => `\u0000${held.push(html) - 1}\u0000`;
  let s = src
    // Code spans first: nothing inside is Markdown.
    .replace(/(`+)([\s\S]*?[^`])\1(?!`)/g, (_, _t, c) => hold(`<code>${escHtml(c.trim())}</code>`))
    // Backslash escapes.
    .replace(/\\([\\`*_{}[\]()#+\-.!|~<>])/g, (_, c) => hold(escHtml(c)))
    // Autolinks: <https://…>
    .replace(/<(https?:\/\/[^\s<>]+)>/g, (_, u) => hold(`<a href="${escAttr(u)}">${escHtml(u)}</a>`))
    // Raw HTML tags and comments stay as they are.
    .replace(/<!--[\s\S]*?-->|<\/?[a-zA-Z][^<>]*>/g, (m) => hold(m));
  const ref = (label: string) => refs.get(label.trim().toLowerCase());
  const img = (alt: string, url: string, title = "") => hold(`<img src="${escAttr(url)}" alt="${escAttr(alt)}"${title ? ` title="${escAttr(title)}"` : ""}>`);
  // Images, then links (so [![badge](img)](link) works).
  s = s.replace(/!\[([^\]]*)\]\(\s*<?([^\s)>]+)>?(?:\s+"([^"]*)")?\s*\)/g, (_, alt, u, title) => img(alt, u, title))
    .replace(/!\[([^\]]*)\]\[([^\]]*)\]/g, (m, alt, label) => { const r = ref(label || alt); return r ? img(alt, r.url, r.title) : m; });
  const link = (text: string, url: string, title = "") => hold(`<a href="${escAttr(url)}"${title ? ` title="${escAttr(title)}"` : ""}>${inline(text, refs, held)}</a>`);
  for (let i = 0; i < 3; i++) {
    s = s.replace(/\[((?:[^[\]]|\u0000\d+\u0000)*)\]\(\s*<?([^\s)>]*)>?(?:\s+"([^"]*)")?\s*\)/g, (_, text, u, title) => link(text, u, title))
      .replace(/\[((?:[^[\]]|\u0000\d+\u0000)+)\]\[([^\]]*)\]/g, (m, text, label) => { const r = ref(label || text); return r ? link(text, r.url, r.title) : m; });
  }
  // Bare URLs (GFM).
  s = s.replace(/(^|[\s(])(https?:\/\/[^\s<>()\u0000]+[^\s<>()\u0000.,;:!?'"])/g, (_, pre, u) => pre + hold(`<a href="${escAttr(u)}">${escHtml(u)}</a>`));
  s = s
    .replace(/\*\*\*([^*]+)\*\*\*/g, "<strong><em>$1</em></strong>")
    .replace(/\*\*([^*]+?)\*\*|__([^_]+?)__/g, (_, a, b) => `<strong>${a ?? b}</strong>`)
    .replace(/(^|[^*\w])\*([^*\s](?:[^*]*[^*\s])?)\*(?!\w)/g, "$1<em>$2</em>")
    .replace(/(^|[^_\w])_([^_\s](?:[^_]*[^_\s])?)_(?!\w)/g, "$1<em>$2</em>")
    .replace(/~~([^~]+)~~/g, "<del>$1</del>")
    // Hard line breaks: two spaces or a backslash before a newline.
    .replace(/( {2,}|\\)\n/g, "<br>\n");
  if (!top) return s;
  for (let i = 0; i < 6 && s.includes("\u0000"); i++) s = s.replace(/\u0000(\d+)\u0000/g, (_, n) => held[+n]);
  return s;
}

const HTML_BLOCK = /^\s{0,3}<(?:!--|\/?(?:address|article|aside|blockquote|center|details|summary|dialog|dd|div|dl|dt|figcaption|figure|footer|h[1-6]|header|hr|li|main|nav|ol|p|pre|section|table|tbody|td|tfoot|th|thead|tr|ul|img|a|br|picture|video|iframe|font|span|b|strong|i|em|sub|sup|small|big)\b)/i;
const LIST_ITEM = /^(\s*)([-*+]|\d{1,9}[.)])\s+(.*)$/;
const TABLE_SEP = /^\s*\|?\s*:?-+:?\s*(\|\s*:?-+:?\s*)*\|?\s*$/;

function splitRow(line: string): string[] {
  let l = line.trim();
  if (l.startsWith("|")) l = l.slice(1);
  if (l.endsWith("|") && !l.endsWith("\\|")) l = l.slice(0, -1);
  return l.split(/(?<!\\)\|/).map((c) => c.trim());
}

/** Block-level Markdown for `lines`. */
function blocks(lines: string[], refs: Refs): string {
  const out: string[] = [];
  let para: string[] = [];
  const flush = () => { if (para.length) { out.push(`<p>${inline(para.join("\n"), refs)}</p>`); para = []; } };
  for (let i = 0; i < lines.length; i++) {
    const l = lines[i];
    const fence = /^\s{0,3}(```+|~~~+)\s*([\w+-]*)/.exec(l);
    if (fence) {
      flush();
      const code: string[] = [];
      for (i++; i < lines.length && !lines[i].trim().startsWith(fence[1]); i++) code.push(lines[i]);
      out.push(`<pre><code>${escHtml(code.join("\n"))}</code></pre>`);
      continue;
    }
    if (!l.trim()) { flush(); continue; }
    if (HTML_BLOCK.test(l) && !para.length) {
      // Raw HTML up to the next blank line (Markdown inside it is still read, like Modrinth does for <center>).
      const html: string[] = [];
      for (; i < lines.length && lines[i].trim(); i++) html.push(lines[i]);
      i--;
      out.push(html.map((h) => (/^\s*</.test(h) ? h : inline(h, refs))).join("\n"));
      continue;
    }
    const h = /^\s{0,3}(#{1,6})\s+(.*?)\s*#*\s*$/.exec(l);
    if (h) { flush(); out.push(`<h${h[1].length}>${inline(h[2], refs)}</h${h[1].length}>`); continue; }
    if (para.length && /^\s{0,3}(=+|-+)\s*$/.test(l)) {
      const tag = l.trim().startsWith("=") ? "h1" : "h2";
      out.push(`<${tag}>${inline(para.join("\n"), refs)}</${tag}>`); para = [];
      continue;
    }
    if (/^\s{0,3}([-*_])(\s*\1){2,}\s*$/.test(l)) { flush(); out.push("<hr>"); continue; }
    if (/^\s{0,3}>/.test(l)) {
      flush();
      const q: string[] = [];
      for (; i < lines.length && lines[i].trim() && (/^\s{0,3}>/.test(lines[i]) || q.length); i++) q.push(lines[i].replace(/^\s{0,3}>\s?/, ""));
      i--;
      out.push(`<blockquote>${blocks(q, refs)}</blockquote>`);
      continue;
    }
    if (l.includes("|") && i + 1 < lines.length && TABLE_SEP.test(lines[i + 1]) && lines[i + 1].includes("-")) {
      flush();
      const head = splitRow(l);
      const aligns = splitRow(lines[i + 1]).map((c) => (c.startsWith(":") && c.endsWith(":") ? "center" : c.endsWith(":") ? "right" : c.startsWith(":") ? "left" : ""));
      const cell = (tag: string, c: string, n: number) => `<${tag}${aligns[n] ? ` align="${aligns[n]}"` : ""}>${inline(c, refs)}</${tag}>`;
      const rows: string[] = [];
      for (i += 2; i < lines.length && lines[i].trim() && lines[i].includes("|"); i++) rows.push(`<tr>${splitRow(lines[i]).map((c, n) => cell("td", c, n)).join("")}</tr>`);
      i--;
      out.push(`<table><thead><tr>${head.map((c, n) => cell("th", c, n)).join("")}</tr></thead><tbody>${rows.join("")}</tbody></table>`);
      continue;
    }
    const li = LIST_ITEM.exec(l);
    if (li && (!para.length || li[1].length === 0)) {
      flush();
      const indent = li[1].length;
      const ordered = /\d/.test(li[2]);
      const start = ordered ? parseInt(li[2]) : 1;
      const items: string[][] = [];
      for (; i < lines.length; i++) {
        const m = LIST_ITEM.exec(lines[i]);
        if (m && m[1].length <= indent + 1 && /\d/.test(m[2]) === ordered) { items.push([m[3]]); continue; }
        if (!lines[i].trim()) {
          // A blank line ends the list unless the next line continues the item (indented) or starts another.
          const next = lines[i + 1] ?? "";
          const nm = LIST_ITEM.exec(next);
          if ((nm && nm[1].length <= indent + 1 && /\d/.test(nm[2]) === ordered) || /^\s{2,}\S/.test(next)) { items[items.length - 1].push(""); continue; }
          break;
        }
        if (m && m[1].length <= indent + 1) break;
        // Continuation: indented lines (nested lists, more paragraphs) or lazy text.
        if (/^\s/.test(lines[i]) || !LIST_ITEM.test(lines[i])) items[items.length - 1].push(lines[i].replace(new RegExp(`^\\s{0,${indent + 4}}`), ""));
        else break;
      }
      i--;
      const body = (it: string[]) => {
        const loose = it.some((x, n) => !x.trim() && n < it.length - 1);
        const html = blocks(it, refs);
        return loose ? html : html.replace(/^<p>([\s\S]*?)<\/p>/, "$1");
      };
      const tag = ordered ? "ol" : "ul";
      out.push(`<${tag}${ordered && start !== 1 ? ` start="${start}"` : ""}>${items.map((it) => `<li>${body(it)}</li>`).join("")}</${tag}>`);
      continue;
    }
    para.push(l.trim() ? l.replace(/^\s+/, "") : l);
  }
  flush();
  return out.join("\n");
}

/** Markdown to (unsanitized) HTML. */
export function markdownToHtml(src: string): string {
  const refs: Refs = new Map();
  const lines = src.replace(/\r\n?/g, "\n").replace(/\t/g, "    ").split("\n").filter((l) => {
    const m = /^\s{0,3}\[([^\]]+)\]:\s*<?(\S+?)>?(?:\s+["'(](.*)["')])?\s*$/.exec(l);
    if (m && !/^\^/.test(m[1])) { refs.set(m[1].trim().toLowerCase(), { url: m[2], title: m[3] ?? "" }); return false; }
    return true;
  });
  return blocks(lines, refs);
}

// ---------- the sanitizer ----------

/** Tags dropped with everything inside them. */
const DROP = new Set(["script", "style", "template", "noscript", "object", "embed", "applet", "form", "input", "button", "select", "option",
  "textarea", "svg", "math", "link", "meta", "base", "title", "head", "audio", "video", "canvas", "frame", "frameset", "portal"]);
/** Tags kept (with their allowed attributes); any other tag is replaced by its contents. */
const KEEP = new Set(["a", "abbr", "b", "big", "blockquote", "br", "caption", "center", "code", "dd", "del", "details", "div", "dl", "dt", "em",
  "figcaption", "figure", "h1", "h2", "h3", "h4", "h5", "h6", "hr", "i", "img", "ins", "kbd", "li", "mark", "ol", "p", "pre", "q", "s", "samp",
  "small", "span", "strike", "strong", "sub", "summary", "sup", "table", "tbody", "td", "tfoot", "th", "thead", "tr", "tt", "u", "ul", "var"]);

/** What happens to an element: kept, unwrapped (children kept), dropped, or (iframes) turned into a link. */
export function tagAction(tag: string): "keep" | "unwrap" | "drop" | "link" {
  const t = tag.toLowerCase();
  if (t === "iframe") return "link";
  if (DROP.has(t)) return "drop";
  return KEEP.has(t) ? "keep" : "unwrap";
}

/** A link target that may be opened in the browser: http(s) only. Relative links resolve against `base`, and
 *  CurseForge's /linkout?remoteUrl= redirects are unwrapped. Null for anything else (javascript:, data:, #…). */
export function cleanHref(href: string, base: string | null): string | null {
  let u: URL;
  try { u = new URL(href.trim(), base ?? undefined); } catch { return null; }
  if (u.protocol !== "https:" && u.protocol !== "http:") return null;
  if (u.pathname === "/linkout" && u.searchParams.has("remoteUrl")) {
    let inner = u.searchParams.get("remoteUrl") ?? "";
    for (let i = 0; i < 2 && /%[0-9a-f]{2}/i.test(inner); i++) { try { inner = decodeURIComponent(inner); } catch { break; } }
    return cleanHref(inner, null);
  }
  return u.href;
}

/** An image source that may load: https (http is upgraded; the app's CSP allows only https images) or a raster data: URL. */
export function cleanSrc(src: string, base: string | null): string | null {
  const s = src.trim();
  if (/^data:image\/(png|gif|jpe?g|webp);base64,[a-z0-9+/=\s]+$/i.test(s)) return s;
  let u: URL;
  try { u = new URL(s, base ?? undefined); } catch { return null; }
  if (u.protocol === "http:") u.protocol = "https:";
  return u.protocol === "https:" ? u.href : null;
}

/** The value an attribute keeps on a kept tag, or null to drop it. Links come out as data-href. */
export function cleanAttr(tag: string, name: string, value: string, base: string | null): [string, string] | null {
  const n = name.toLowerCase();
  const align = (v: string) => (/^(left|center|right|justify)$/i.test(v.trim()) ? v.trim().toLowerCase() : null);
  if (n === "title" || (n === "alt" && tag === "img")) return [n, value.slice(0, 500)];
  if (n === "align") { const a = align(value); return a ? [n, a] : null; }
  if (n === "style") {
    // Only text alignment: anything else could cover the app or fake its UI.
    const m = /(?:^|;)\s*text-align\s*:\s*(left|center|right|justify)\s*(?:;|$)/i.exec(value);
    return m ? ["style", `text-align:${m[1].toLowerCase()}`] : null;
  }
  if (tag === "a" && n === "href") { const h = cleanHref(value, base); return h ? ["data-href", h] : null; }
  if (tag === "img" && n === "src") { const s = cleanSrc(value, base); return s ? ["src", s] : null; }
  if (tag === "img" && (n === "width" || n === "height")) return /^\d{1,4}(%|px)?$/.test(value.trim()) ? [n, value.trim().replace(/px$/, "")] : null;
  if ((tag === "td" || tag === "th") && (n === "colspan" || n === "rowspan")) return /^\d{1,3}$/.test(value.trim()) ? [n, value.trim()] : null;
  if (tag === "ol" && n === "start") return /^\d{1,9}$/.test(value.trim()) ? [n, value.trim()] : null;
  if (tag === "details" && n === "open") return ["open", ""];
  return null;
}

/** Sanitize HTML for {@html}. `base` resolves relative links (e.g. "https://www.curseforge.com"). */
export function sanitize(html: string, base: string | null = null): string {
  // DOMParser documents are inert: nothing runs and nothing loads while we look.
  const doc = new DOMParser().parseFromString(`<!doctype html><body>${html}`, "text/html");
  const out = doc.createElement("div");
  const copy = (from: Node, to: Element) => {
    for (const n of Array.from(from.childNodes)) {
      if (n.nodeType === 3) { to.appendChild(doc.createTextNode(n.textContent ?? "")); continue; }
      if (n.nodeType !== 1) continue;
      const el = n as Element;
      const tag = el.tagName.toLowerCase();
      const action = tagAction(tag);
      if (action === "drop") continue;
      if (action === "unwrap") { copy(el, to); continue; }
      if (action === "link") {
        const src = cleanHref(el.getAttribute("src") ?? "", base);
        if (src) {
          const a = doc.createElement("a");
          a.setAttribute("data-href", src);
          a.setAttribute("href", "#"); // focusable, and Enter clicks it (linkClicks)
          a.className = "embed";
          a.textContent = src;
          const p = doc.createElement("p");
          p.appendChild(a);
          to.appendChild(p);
        }
        continue;
      }
      const clean = doc.createElement(tag);
      for (const attr of Array.from(el.attributes)) {
        const kept = cleanAttr(tag, attr.name, attr.value, base);
        if (kept) clean.setAttribute(kept[0], kept[1]);
      }
      if (tag === "img") {
        if (!clean.hasAttribute("src")) continue;
        clean.setAttribute("loading", "lazy");
        clean.setAttribute("referrerpolicy", "no-referrer");
      }
      if (tag === "a") clean.setAttribute("href", "#");
      copy(el, clean);
      to.appendChild(clean);
    }
  };
  copy(doc.body, out);
  return out.innerHTML;
}

/** Text from a source as safe HTML. */
export function renderRich(text: string, format: "markdown" | "html", base: string | null = null): string {
  return sanitize(format === "html" ? text : markdownToHtml(text), base);
}

/** For a container showing rendered rich text: open links in the browser instead of navigating. */
export function linkClicks(open: (url: string) => void) {
  return (e: MouseEvent) => {
    const a = (e.target as Element | null)?.closest?.("a");
    if (!a) return;
    e.preventDefault();
    const href = a.getAttribute("data-href");
    if (href) open(href);
  };
}
