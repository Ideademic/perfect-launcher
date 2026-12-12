// Mock of Browse (see mock.ts): search with source / loader / version / tag filters, tags per source,
// versions across Minecraft versions and loaders, changelogs, project pages and which instances fit.
/* eslint-disable @typescript-eslint/no-explicit-any */
import { fitsInstance } from "./browse";
import type { FileRef, Kind, LoaderKind } from "./api";
import { mockHasKey } from "./mockSources";

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
const now = Date.now();
/** Mock source priority (Settings → Sources in mockSources.ts). */
const ORDER = ["modrinth", "curseforge", "horizon", "custom:friends-mods"];
const rank = (s: string) => { const i = ORDER.indexOf(s); return i < 0 ? 99 : i; };

type Ref = { source: string; id: string; downloads: number; tags?: string[] };
/** A project: its main entry, the same project elsewhere, Minecraft versions (newest first), loaders and tags. */
interface P { source: string; id: string; title: string; author: string; summary: string; downloads: number; others?: Ref[]; mc: string[]; loaders: string[]; tags: string[]; icon?: string;
  /** Builds per Minecraft version (3 when unset); JEI has thousands of versions, like the real one. */
  builds?: number;
  /** Horizon content (source "horizon", loader "horizon", Minecraft 26.3); `native`: a native mod. */
  horizon?: boolean; native?: boolean }
const HZ = ["26.3"];
/** Horizon Mods (the registry): a content mod, a native mod, a shader and Horizon resource packs. */
const horizonContent: Record<string, P[]> = {
  mod: [
    { source: "horizon", id: "day_counter", title: "Day Counter", author: "horizon", summary: "Shows the current in-game day in the corner of the screen.", downloads: 0, mc: HZ, loaders: ["horizon"], tags: ["hud"], horizon: true },
    { source: "horizon", id: "zoom", title: "Zoom", author: "horizon", summary: "Hold a key to zoom in, like a spyglass.", downloads: 0, mc: HZ, loaders: ["horizon"], tags: ["utility"], horizon: true },
    { source: "horizon", id: "minimap", title: "Minimap (native)", author: "horizon", summary: "A fast minimap compiled into the game. Needs a one-time build.", downloads: 0, mc: HZ, loaders: ["horizon"], tags: ["hud"], horizon: true, native: true },
  ],
  shader: [
    { source: "horizon", id: "alvorada", title: "Alvorada", author: "alvorada", summary: "Soft sunrise lighting for Horizon's renderer.", downloads: 0, mc: HZ, loaders: ["horizon"], tags: ["lighting"], horizon: true },
  ],
  resourcepack: [
    { source: "horizon", id: "gleaming_ores", title: "Gleaming Ores", author: "horizon", summary: "Ores that sparkle, made for Horizon.", downloads: 0, mc: HZ, loaders: ["horizon"], tags: ["blocks"], horizon: true },
  ],
};
const ALL_MC = ["1.21.4", "1.21.1", "1.20.1"];
const MANY_MC = ["1.21.4", "1.21.1", "1.20.4", "1.20.1", "1.19.4", "1.19.2", "1.18.2", "1.17.1", "1.16.5", "1.15.2", "1.14.4", "1.12.2"];
const mods: P[] = [
  { source: "modrinth", id: "AANobbMI", title: "Sodium", author: "jellysquid3", summary: "The fastest and most compatible rendering optimization mod for Minecraft.", downloads: 98e6,
    others: [{ source: "curseforge", id: "394468", downloads: 41e6, tags: ["423"] }, { source: "custom:friends-mods", id: "sodium", downloads: 12 }], mc: ALL_MC, loaders: ["fabric", "neoforge", "quilt"], tags: ["optimization"] },
  { source: "custom:friends-mods", id: "glow", title: "Glow Mod", author: "friend", summary: "Glowing blocks for our server. From Friends' Mods, a private GitHub source.", downloads: 41, mc: ["1.21.4"], loaders: ["fabric"], tags: ["decoration", "server"] },
  { source: "curseforge", id: "238222", title: "Just Enough Items (JEI)", author: "mezz", summary: "View Items and Recipes", downloads: 410e6, others: [{ source: "modrinth", id: "u6dRKJwZ", downloads: 12e6, tags: ["utility"] }], mc: MANY_MC, loaders: ["forge", "neoforge", "fabric"], tags: ["423", "421"], builds: 80 },
  { source: "modrinth", id: "YL57xq9U", title: "Iris Shaders", author: "coderbot", summary: "A modern shader pack loader for Minecraft intended to be compatible with existing OptiFine shader packs", downloads: 61e6, mc: ALL_MC, loaders: ["fabric", "quilt", "neoforge"], tags: ["optimization", "decoration"] },
  { source: "curseforge", id: "324717", title: "Jade 🔍", author: "Snownee", summary: "Shows information about what you are looking at. (Hwyla/Waila fork)", downloads: 220e6, mc: ["1.21.1", "1.20.1"], loaders: ["forge", "neoforge", "fabric"], tags: ["423"] },
  { source: "modrinth", id: "gvQqBUqZ", title: "Lithium", author: "jellysquid3", summary: "No-compromises game logic optimization mod.", downloads: 52e6, others: [{ source: "curseforge", id: "360438", downloads: 30e6, tags: ["425"] }], mc: ALL_MC, loaders: ["fabric", "neoforge"], tags: ["optimization"] },
  { source: "curseforge", id: "328085", title: "Create", author: "simibubi", summary: "Aesthetic Technology that empowers the Player", downloads: 140e6, mc: ["1.21.1", "1.20.1"], loaders: ["forge", "neoforge"], tags: ["412", "413"] },
  { source: "modrinth", id: "mOgUt4GM", title: "Mod Menu", author: "Prospector", summary: "Adds a mod menu to view the list of mods you have installed.", downloads: 70e6, mc: ALL_MC, loaders: ["fabric", "quilt"], tags: ["utility", "library"] },
  { source: "curseforge", id: "245755", title: "Waystones", author: "BlayTheNinth", summary: "Teleport back to activated waystones.", downloads: 180e6, mc: ["1.21.1", "1.20.1"], loaders: ["forge", "neoforge", "fabric"], tags: ["414"] },
  { source: "modrinth", id: "P7dR8mSH", title: "Fabric API", author: "modmuss50", summary: "Lightweight and modular API providing common hooks and intercompatibility measures utilized by mods using the Fabric toolchain.", downloads: 120e6, mc: ALL_MC, loaders: ["fabric"], tags: ["library"] },
];
const modpacks: P[] = [
  { source: "curseforge", id: "542763", title: "Create: Above and Beyond", author: "simibubi", summary: "Engineer your way through a world of automation.", downloads: 9e6, mc: ["1.20.1"], loaders: ["forge"], tags: ["4472"] },
  { source: "modrinth", id: "1KVo5zza", title: "Fabulously Optimized", author: "robotkoer", summary: "Improve your graphics and performance with this simple modpack.", downloads: 14e6, mc: ALL_MC, loaders: ["fabric"], tags: ["optimization", "lightweight"] },
  { source: "custom:friends-mods", id: "friends-pack", title: "Friends Pack", author: "friend", summary: "Our server's modpack, from Friends' Mods.", downloads: 7, mc: ["1.21.4"], loaders: ["fabric"], tags: ["server"] },
];
const datapacks: P[] = [
  { source: "modrinth", id: "8oi3bsk5", title: "Terralith", author: "Stardust Labs", summary: "Explore almost 100 new biomes consisting of both realism and light fantasy, using just Vanilla blocks.", downloads: 9e6, others: [{ source: "curseforge", id: "513688", downloads: 6e6, tags: ["6948"] }], mc: ALL_MC, loaders: [], tags: ["worldgen"] },
  { source: "modrinth", id: "tpehi7ww", title: "Dungeons and Taverns", author: "nova", summary: "Adds new structures to the game, while keeping the vanilla style.", downloads: 4e6, mc: ["1.21.4", "1.21.1"], loaders: [], tags: ["worldgen", "adventure"] },
  { source: "curseforge", id: "561539", title: "Incendium", author: "Stardust Labs", summary: "A Nether overhaul that adds new biomes, structures, mobs and items.", downloads: 3e6, mc: ["1.21.1", "1.20.1"], loaders: [], tags: ["6948"] },
];
const resourcepacks: P[] = [
  { source: "modrinth", id: "faithful", title: "Faithful 32x", author: "Faithful Resource Pack", summary: "Faithful to the original, but in higher resolution.", downloads: 20e6, others: [{ source: "curseforge", id: "236821", downloads: 45e6, tags: ["393"] }], mc: ["26.3", ...ALL_MC], loaders: [], tags: ["32x", "vanilla-like"] },
  { source: "curseforge", id: "fresh", title: "Fresh Animations", author: "FreshLX", summary: "A complete overhaul of the entity animations.", downloads: 30e6, mc: ["1.21.4", "1.21.1"], loaders: [], tags: ["399"] },
];
const shaders: P[] = [
  { source: "modrinth", id: "complementary", title: "Complementary Shaders - Reimagined", author: "EminGT", summary: "Complementary Shaders, but with a vanilla look.", downloads: 25e6, others: [{ source: "curseforge", id: "627557", downloads: 30e6, tags: [] }], mc: ALL_MC, loaders: [], tags: ["medium", "shadows"] },
  { source: "modrinth", id: "bsl", title: "BSL Shaders", author: "CaptTatsu", summary: "A bright, colorful shader pack.", downloads: 18e6, mc: ALL_MC, loaders: [], tags: ["high", "shadows"] },
];
const byKind = (k: Kind): P[] => (k === "modpack" ? modpacks : k === "datapack" ? datapacks : k === "resourcepack" ? resourcepacks : k === "shader" ? shaders : mods);
const findP = (refs: { source: string; id: string }[]): P | undefined =>
  [...mods, ...modpacks, ...datapacks, ...resourcepacks, ...shaders, ...Object.values(horizonContent).flat()].find((p) => refs.some((r) => (r.source === p.source && r.id === p.id) || p.others?.some((o) => o.source === r.source && o.id === r.id)));

const cat = (id: string, name: string, group: string | null = null) => ({ id, name, group });
const CATEGORIES: Record<Kind, { source: string; categories: ReturnType<typeof cat>[] }[]> = {
  mod: [
    { source: "modrinth", categories: [cat("adventure", "Adventure"), cat("decoration", "Decoration"), cat("library", "Library"), cat("magic", "Magic"), cat("optimization", "Optimization"), cat("technology", "Technology"), cat("utility", "Utility"), cat("worldgen", "Worldgen")] },
    { source: "curseforge", categories: [cat("421", "API and Library"), cat("424", "Cosmetic"), cat("423", "Map and Information"), cat("425", "Miscellaneous"), cat("412", "Technology"), cat("413", "Processing", "Technology"), cat("414", "Player Transport", "Technology")] },
    { source: "custom:friends-mods", categories: [cat("decoration", "Decoration"), cat("server", "Server")] },
    { source: "horizon", categories: [cat("hud", "HUD"), cat("utility", "Utility")] },
  ],
  modpack: [
    { source: "modrinth", categories: [cat("adventure", "Adventure"), cat("lightweight", "Lightweight"), cat("optimization", "Optimization"), cat("technology", "Technology")] },
    { source: "curseforge", categories: [cat("4472", "Tech"), cat("4475", "Adventure and RPG"), cat("4481", "Small / Light")] },
    { source: "custom:friends-mods", categories: [cat("server", "Server")] },
  ],
  resourcepack: [
    { source: "modrinth", categories: [cat("vanilla-like", "Vanilla like"), cat("realistic", "Realistic"), cat("gui", "Gui", "features"), cat("audio", "Audio", "features"), cat("16x", "16x", "resolutions"), cat("32x", "32x", "resolutions"), cat("8x-", "≤8x", "resolutions")] },
    { source: "curseforge", categories: [cat("393", "16x"), cat("399", "Animated"), cat("400", "Modern")] },
  ],
  shader: [
    { source: "modrinth", categories: [cat("cartoon", "Cartoon"), cat("realistic", "Realistic"), cat("shadows", "Shadows", "features"), cat("potato", "Potato", "performance impact"), cat("low", "Low", "performance impact"), cat("medium", "Medium", "performance impact"), cat("high", "High", "performance impact")] },
  ],
  datapack: [
    { source: "modrinth", categories: [cat("adventure", "Adventure"), cat("worldgen", "Worldgen"), cat("utility", "Utility")] },
    { source: "curseforge", categories: [cat("6948", "Adventure"), cat("6949", "Fantasy")] },
  ],
};

const tagsOn = (p: P, source: string) => (p.source === source ? p.tags : p.others?.find((o) => o.source === source)?.tags ?? []);
const sourcesOf = (p: P) => [p.source, ...(p.others ?? []).map((o) => o.source)];

/** Mock versions of project `p` on `source`: one per Minecraft version (and, on CurseForge, per loader), newest first. */
function versionsOf(p: P, source: string, id: string, kind: Kind): FileRef[] {
  const out: FileRef[] = [];
  let n = 0;
  const cf = source === "curseforge";
  for (const [i, mc] of p.mc.entries()) {
    for (let build = (p.builds ?? 3) - 1; build >= 0; build--) {
      const groups = p.horizon ? [["horizon"]] : kind === "mod" || kind === "modpack" ? (cf ? p.loaders.map((l) => [l]) : [p.loaders]) : [[]];
      for (const loaders of groups) {
        const v = `${3 - i}.${build}.${cf ? 1 : 0}`;
        const name = cf ? `${p.title.split(" ")[0]}-${loaders[0] ?? "mc"}-${mc}-${v}` : `${v}+${mc}`;
        out.push({
          source: source as FileRef["source"], project_id: id, version_id: `${source}-${id}-${mc}-${build}-${loaders.join("+")}`, version_name: name,
          filename: `${p.title.toLowerCase().replace(/[^a-z0-9]+/g, "-")}-${v}.${p.horizon && kind === "mod" ? "hmod" : p.horizon && kind === "shader" ? "hshader" : kind === "mod" ? "jar" : kind === "modpack" ? (cf ? "zip" : "mrpack") : "zip"}`,
          native: p.native ?? false,
          url: cf && n === 2 ? null : "#", sha1: null, size: 1e6, required_deps: [], page: "#",
          published: new Date(now - 86400e3 * (n * (p.builds ? 0.7 : 11) + (cf ? 3 : 0) + rank(source))).toISOString(), game_versions: [mc], loaders,
        });
        n++;
      }
    }
  }
  return out;
}

function allVersions(kind: Kind, refs: { source: string; id: string }[]): FileRef[] {
  const p = findP(refs);
  if (!p) return [];
  return refs.flatMap((r) => versionsOf(p, r.source, r.id, kind)).sort((a, b) => b.published.localeCompare(a.published));
}

const MD_BODY = `# {title}

**{title}** is a mock project page, rendered from Markdown the way Modrinth sends it.

<center><img src="https://picsum.photos/seed/{seed}/720/240" alt="Banner"></center>

## Features
- Works with **Fabric**, NeoForge and Quilt
- Fast: see the [benchmarks](https://modrinth.com) and \`/sodium config\`
  - nested lists work too
- Links open in your browser: https://github.com/CaffeineMC/sodium

| Setting | Default |
|:--|--:|
| Chunk builder threads | auto |
| Use fog occlusion | on |

> Scripts and styles from descriptions never run: <script>alert("nope")</script><b style="position:fixed;inset:0;background:red">this text stays inline</b>

\`\`\`json
{ "example": true }
\`\`\`
`;
const HTML_BODY = `<p style="text-align: center;"><img src="http://picsum.photos/seed/{seed}/720/200" alt="Banner" width="720"></p>
<h2>About {title}</h2><p>This description is <strong>HTML from CurseForge</strong>, sanitized before it's shown.
It links to <a href="/linkout?remoteUrl=https%253a%252f%252fgithub.com%252fexample">GitHub through CurseForge's linkout</a>
and <a href="javascript:alert(1)">a javascript: link that does nothing</a>.</p>
<iframe src="https://www.youtube.com/embed/dQw4w9WgXcQ" width="560" height="315"></iframe>
<ul><li>Teleport between waystones</li><li>Configurable costs</li></ul><form><input value="forms are removed"></form>`;

export function browseHandlers(ctx: { instances: () => any[]; content: Record<string, any[]> }): Record<string, (a: any) => unknown> {
  return {
    content_categories: async ({ kind }) => { await wait(250); return { sources: structuredClone(CATEGORIES[kind as Kind] ?? []), notices: [] }; },
    search_content: async ({ query }) => {
      await wait(200);
      const tagged = Object.entries(query.categories ?? {}).filter(([, v]) => (v as string[]).length) as [string, string[]][];
      const searched = ORDER.filter((s) => !query.sources?.length || query.sources.includes(s)).filter((s) => !tagged.length || tagged.some(([k]) => k === s));
      // Java and Horizon content never mix, except Java resource packs in Horizon Content.
      const horizon = query.platform === "horizon";
      const pool = horizon ? [...(horizonContent[query.kind] ?? []), ...(query.kind === "resourcepack" ? resourcepacks : [])] : byKind(query.kind);
      const hits = pool.filter((p) => p.title.toLowerCase().includes(query.text.toLowerCase()))
        .filter((p) => sourcesOf(p).some((s) => searched.includes(s) && tagged.filter(([k]) => k === s).every(([, v]) => v.every((t) => tagsOn(p, s).includes(t)))))
        .filter((p) => horizon || !query.minecraft || p.mc.includes(query.minecraft))
        .filter((p) => !query.loader || !["mod", "modpack"].includes(query.kind) || p.loaders.includes(query.loader) || (query.loader === "quilt" && p.loaders.includes("fabric")))
        .map((p) => {
          // Like the engine: the highest-priority source is the main entry; the others are badges.
          const all = [{ source: p.source, id: p.id, downloads: p.downloads }, ...(p.others ?? [])].sort((a, b) => rank(a.source) - rank(b.source));
          const main = all[0];
          return {
            source: main.source, id: main.id, slug: p.id, title: p.title, author: p.author, summary: p.summary, icon: p.icon ?? null, url: "#",
            downloads: all.reduce((n, o) => n + o.downloads, 0), others: all.slice(1).map((o) => ({ source: o.source, id: o.id, slug: o.id, url: "#", downloads: o.downloads })),
            platform: p.horizon ? "horizon" : "java", native: p.native ?? false,
          };
        })
        .sort((a, b) => (query.sort === "downloads" || !query.text ? b.downloads - a.downloads : query.sort === "updated" ? a.title.localeCompare(b.title) : 0));
      return { hits: hits.slice(query.offset, query.offset + query.limit), total: hits.length, has_more: query.offset + query.limit < hits.length, notices: [] };
    },
    content_versions: async ({ id, kind, refs, minecraft, loader }) => {
      await wait(400);
      const inst = id ? ctx.instances().find((i) => i.id === id) : null;
      const mc: string | null = inst ? (kind === "modpack" ? null : inst.minecraft) : minecraft ?? null;
      const l: LoaderKind | null = inst ? (kind === "mod" && inst.loader.kind !== "vanilla" ? inst.loader.kind : null) : loader ?? null;
      const versions = allVersions(kind, refs).filter((f) => (!mc || f.game_versions.includes(mc))
        && (!l || kind === "resourcepack" || kind === "shader" || kind === "datapack" || fitsInstance(f, f.game_versions[0], l, "mod")));
      return { versions, notices: [] };
    },
    content_versions_page: async ({ query }) => {
      const { refs, kind, minecraft: mc, loader, sources, page, per_page } = query;
      await wait(250);
      const every = allVersions(kind, refs);
      const l: LoaderKind | null = kind === "mod" || kind === "modpack" ? loader : null;
      const matching = every.filter((f) => (!sources?.length || sources.includes(f.source))
        && (!mc || f.game_versions.includes(mc)) && (!l || l === "vanilla" || f.loaders.includes(l) || (l === "quilt" && f.loaders.includes("fabric"))));
      return {
        versions: structuredClone(matching.slice(page * per_page, (page + 1) * per_page)), page, per_page,
        total: matching.length, total_exact: true, has_more: (page + 1) * per_page < matching.length, notices: [],
        game_versions: [...new Set(every.flatMap((f) => f.game_versions))], loaders: [...new Set(every.flatMap((f) => f.loaders))], options_complete: true,
      };
    },
    version_changelog: async ({ source, version }) => {
      await wait(300);
      if (/-0-/.test(version)) return null;
      return source === "curseforge"
        ? { format: "html", text: `<p><strong>${version}</strong></p><ul><li>Fixed a crash with <code>WorldRenderer</code></li><li>Updated translations</li></ul>` }
        : { format: "markdown", text: `### Changes\n- Faster chunk meshing\n- Fixed [#2481](https://github.com/example/issues/2481)\n\n**Full changelog:** ${version}` };
    },
    project_details: async ({ refs }) => {
      await wait(500);
      const p = findP(refs);
      if (!p) throw "This project isn't on any of your sources any more.";
      // The given refs in source priority (one ref: that source only); CurseForge needs a key.
      const tried: string[] = [];
      for (const r of [...(refs as { source: string; id: string }[])].sort((a, b) => rank(a.source) - rank(b.source))) {
        if (!sourcesOf(p).includes(r.source)) continue;
        if (r.source === "curseforge" && !mockHasKey("curseforge")) { tried.push("CurseForge: CurseForge needs an API key (Settings → Sources)."); continue; }
        const on = r.source;
        const ref = on === p.source ? { id: p.id, downloads: p.downloads } : p.others!.find((o) => o.source === on)!;
        const seed = p.id.toLowerCase();
        const html = on === "curseforge";
        const gallery = on === "modrinth" || on === "horizon";
        return {
          source: on, id: ref.id, slug: p.id, title: p.title, summary: p.summary, author: p.author, icon: p.icon ?? null,
          body: (html ? HTML_BODY : MD_BODY).replaceAll("{title}", p.title).replaceAll("{seed}", seed), body_format: html ? "html" : "markdown",
          gallery: !gallery ? [] : [1, 2, 3, 4].map((n) => ({ url: `https://picsum.photos/seed/${seed}${n}/1280/720`, thumbnail: `https://picsum.photos/seed/${seed}${n}/480/270`, title: n === 1 ? "In a forest" : `Screenshot ${n}`, description: n === 1 ? "Render distance 32, at 400 FPS." : "" })),
          links: html ? [{ kind: "source", url: "https://github.com/example/waystones" }, { kind: "issues", url: "https://github.com/example/waystones/issues" }]
            : on.startsWith("custom:") ? [{ kind: "source", url: "https://github.com/friends/mc-mods" }]
            : [{ kind: "source", url: "https://github.com/CaffeineMC/sodium" }, { kind: "issues", url: "https://github.com/CaffeineMC/sodium/issues" }, { kind: "wiki", url: "https://github.com/CaffeineMC/sodium/wiki" }, { kind: "discord", url: "https://caffeinemc.net/discord" }, { kind: "donation", url: "https://ko-fi.com/example" }],
          categories: (html ? ["Utility & QoL", "Map and Information"] : p.tags.filter((t) => !/^\d+$/.test(t)).map((t) => t[0].toUpperCase() + t.slice(1))), downloads: ref.downloads, followers: html ? null : 23450,
          published: new Date(now - 86400e3 * 900).toISOString(), updated: new Date(now - 86400e3 * (html ? 11 : 4)).toISOString(),
          license: html || on.startsWith("custom:") ? null : { id: "LicenseRef-Polyform-Shield-1.0.0", name: "Polyform Shield License 1.0.0", url: "https://polyformproject.org/licenses/shield/1.0.0/" },
          client_side: html ? null : "required", server_side: html ? null : "unsupported", notices: tried,
        };
      }
      throw tried[0] ?? "There's nothing to show for this project.";
    },
    compatible_instances: async ({ kind, refs, version }) => {
      await wait(500);
      const versions: FileRef[] = version ? [version] : allVersions(kind, refs);
      const instances = ctx.instances().map((i) => {
        const fitting = versions.filter((f) => fitsInstance(f, i.minecraft, i.loader.kind, kind));
        const best = Math.min(...fitting.map((f) => rank(f.source)));
        const file = fitting.find((f) => rank(f.source) === best) ?? null;
        const it = (ctx.content[i.id] ?? []).find((c) => c.kind === kind && refs.some((r: any) => r.source === c.source && r.id === c.project_id));
        return { instance: i.id, file: structuredClone(file), installed: it ? { source: it.source, version_id: it.version_id, version_name: it.version_name } : null };
      });
      return { instances, versions: structuredClone(versions), notices: [] };
    },
  };
}
