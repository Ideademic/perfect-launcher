# Custom sources

Besides Modrinth and CurseForge, Perfect Launcher can install from **custom sources**: a git repository (GitHub, GitLab, Codeberg, Gitea, Forgejo, self-hosted or not) or a plain HTTPS folder holding a few JSON files. People add one in **Settings → Sources → Add source** by pasting its address. Its projects then show up in search, install with dependencies, update, show icons, get recognised in instances, and can be packed into exports, like the projects on the two big sites.

A source is static files. You don't need a server, and people don't need git installed.

## Layout

```text
source.json                       what the source is
index.json                        one entry per project (what search reads)
projects/<id>.json                a project
projects/<id>/versions.json       its versions and files
icons/<anything>.png              optional, referenced from projects
```

The JSON is shaped like Modrinth's v2 API (project, version and search hit objects), so tools that write Modrinth JSON need few changes, and a Modrinth response can be pasted and trimmed. Fields not listed below are ignored.

### source.json

```json
{
  "format": 1,
  "name": "Friends' Mods",
  "description": "Mods we made for our server",
  "color": "lavender",
  "homepage": "https://example.com"
}
```

- `format` must be `1`.
- `name` is the name people see. They can rename it on their side.
- `color` is optional and suggests a badge color. It must be one of `rose coral peach apricot butter lime mint sage teal aqua sky periwinkle lavender lilac orchid blush sand slate`.

### index.json

```json
{
  "format": 1,
  "projects": [
    {
      "project_id": "glow",
      "slug": "glow",
      "title": "Glow",
      "description": "Glowing ores.",
      "author": "sam",
      "icon_url": "icons/glow.png",
      "project_type": "mod",
      "downloads": 0,
      "categories": ["decoration"],
      "versions": ["1.21.4", "1.21.5"],
      "date_modified": "2025-06-01T12:00:00Z"
    }
  ]
}
```

- `project_id` and version ids may use only letters, digits, `-`, `_` and `.` (up to 64 characters). They must be unique, and so must slugs.
- `project_type` is one of `mod`, `modpack`, `resourcepack`, `shader`, `datapack`, `plugin`.
- `versions` lists the Minecraft versions, which search uses to filter.
- **`date_modified` must change whenever the project or any of its versions changes.** The launcher re-reads `projects/<id>.json` and `versions.json` only when it differs from the copy it has. A timestamp, a counter or a commit hash all work.

### projects/&lt;id&gt;.json

```json
{
  "id": "glow",
  "slug": "glow",
  "title": "Glow",
  "description": "Glowing ores.",
  "body": "Longer description, Markdown.",
  "project_type": "mod",
  "categories": ["decoration"],
  "loaders": ["fabric", "quilt"],
  "game_versions": ["1.21.4", "1.21.5"],
  "icon_url": "icons/glow.png",
  "author": "sam",
  "source_url": "https://github.com/sam/glow",
  "issues_url": "https://github.com/sam/glow/issues",
  "published": "2025-01-01T00:00:00Z",
  "updated": "2025-06-01T12:00:00Z"
}
```

`id` and `project_type` must match `index.json`. `icon_url` can be:

- an `https://` URL,
- a `data:image/...` URL, or
- a path inside the repository.

A repository path is read like the other files (with the source's key, if it has one) and kept inline, so **icons of a private source must be repository paths**.

### projects/&lt;id&gt;/versions.json

An array, newest first or in any order (the launcher sorts by `date_published`):

```json
[
  {
    "id": "glow-1.2.0",
    "project_id": "glow",
    "name": "Glow 1.2.0",
    "version_number": "1.2.0",
    "changelog": "Brighter.",
    "game_versions": ["1.21.4", "1.21.5"],
    "loaders": ["fabric", "quilt"],
    "version_type": "release",
    "date_published": "2025-06-01T12:00:00Z",
    "dependencies": [
      { "project_id": "P7dR8mSH", "source": "modrinth", "dependency_type": "required" },
      { "project_id": "glow-lib", "dependency_type": "required" }
    ],
    "files": [
      {
        "url": "https://github.com/friends/mc-mods/releases/download/glow-1.2.0/glow-1.2.0.jar",
        "filename": "glow-1.2.0.jar",
        "primary": true,
        "size": 48213,
        "hashes": {
          "sha1": "0c7f1f2e0d3f5e8b9a1c2d3e4f5a6b7c8d9e0f1a",
          "sha512": "…128 hex digits…"
        }
      }
    ]
  }
]
```

- `version_type` is `release`, `beta` or `alpha`.
- `date_published` is an RFC 3339 date.
- `loaders` uses Modrinth's names: `fabric quilt forge neoforge` for mods, `minecraft` for resource packs, `iris optifine canvas` for shaders, `datapack` for data packs.
- File `url`s are **absolute** (`https://`) and can point anywhere: GitHub Releases, a CDN, or the repository itself.
- `filename` is a plain file name.
- With several files, mark exactly one `primary`.
- **Give hashes.** The launcher checks SHA-1 and SHA-512 (whichever are given) after downloading, and uses them to recognise a file that's already in an instance. A file without hashes can't be verified or recognised.

#### Dependencies

- A `project_id` with no `source` is a project in **this** source.
- `"source": "modrinth"` or `"source": "curseforge"` points at those sites. CurseForge ids are numbers as strings.
- The prefixed forms `"project_id": "modrinth:P7dR8mSH"` and `"curseforge:306612"` mean the same.
- `dependency_type` is `required`, `optional`, `incompatible` or `embedded`. Required dependencies are installed with the project, from wherever they live.

## Modpack sources

A project with `"project_type": "modpack"` whose version files are `.mrpack` files (Modrinth's modpack format) installs as a new instance and updates the way Modrinth packs do: files the new version dropped are removed, the person's own content stays, edited config files are kept. In the `.mrpack`'s `modrinth.index.json`, each file's `downloads` can be links to Modrinth, to this source, or to anywhere else. If the files come from this or another custom source, also add `perfectlauncher.json` at the zip root so importing knows which source a link belongs to (see [Exports and imports](#exports-and-imports)).

## Hosting

### Git repositories

Point people at the repository's address, for example:

- `https://github.com/friends/mc-mods`
- `https://gitlab.com/group/sub/repo`
- `https://codeberg.org/me/mods`
- `https://git.example.com/me/mods`

The files are read at the repository root on the default branch. For another branch or tag, use **More options → Branch or tag**, or paste the address of that branch (`https://github.com/me/repo/tree/dev`). The files have to be at the root. To serve a source from a subfolder of a public repository, add its raw folder as a plain HTTPS folder (`https://raw.githubusercontent.com/me/repo/main/source`).

| Host | Read without a key | Read with a key |
| --- | --- | --- |
| GitHub (github.com) | `raw.githubusercontent.com` | contents API, `Authorization: Bearer <key>` |
| GitHub Enterprise | `<host>/raw/...` | `<host>/api/v3` contents API, Bearer |
| GitLab | `/api/v4/projects/<path>/repository/files/<file>/raw` | same, Bearer |
| Gitea / Forgejo / Codeberg | `/api/v1/repos/<owner>/<repo>/raw/<file>` | same, `Authorization: token <key>` |
| Plain HTTPS folder | `<folder>/<file>` | same, Bearer |

Well-known hosts are recognised by name. For other hosts the launcher probes for Gitea and GitLab APIs, and you can pick the host type under **More options**.

### Files in GitHub Releases

Release assets are a good place for jars: they're served from a CDN and don't bloat the repository. Use the asset's normal download link (`https://github.com/<owner>/<repo>/releases/download/<tag>/<file>`).

- **Public repositories:** the link is downloaded as is.
- **Private repositories:** that link doesn't work with a token, so the launcher looks the release up through the API (`/repos/<owner>/<repo>/releases/tags/<tag>`) and downloads the asset from `.../releases/assets/<id>` with `Accept: application/octet-stream`. GitHub then redirects to a short-lived signed URL on another host. The token is **not** forwarded there; the signature is enough.

`https://github.com/<owner>/<repo>/raw/<ref>/<path>` links to files in the repository work too.

## Private sources and API keys

To make a source private, make the repository private and give people a read-only token. When adding the source they put it in **API key**, and the import dialog asks for it when a pack needs it.

- **GitHub:** a fine-grained personal access token with read-only **Contents** on that one repository. It covers release assets too.
- **GitLab:** a project access token (or deploy token) with `read_repository` and `read_api`.
- **Gitea / Forgejo / Codeberg:** an access token with read access to repositories.
- **Plain folder:** whatever your server accepts as `Authorization: Bearer <key>`.

Keys are kept in the system keychain (macOS Keychain, Windows Credential Manager, Linux Secret Service), never in settings files or exports. A source's key is sent only to that source's own host: for github.com that's `github.com`, `api.github.com` and `raw.githubusercontent.com`; for other hosts the exact host and port. It's sent only over HTTPS (or plain HTTP to `localhost`). Files linked on other hosts are downloaded without it, so put private files on the same host.

## Caching

The launcher keeps a snapshot of each source in its cache folder. When a source is used and the snapshot is more than 30 minutes old, `index.json` is fetched again with `If-None-Match` / `If-Modified-Since`. Projects whose `date_modified` changed are then re-read.

**Settings → Sources → Refresh** checks right away. If a refresh fails, the last good snapshot keeps working and the error shows under the source. Projects with errors are left out; **Problems** in the source's menu lists them.

## Check a source

```sh
cargo run -p launcher-core --example source -- https://github.com/friends/mc-mods [api key]
#   --ref <branch or tag>    --host github|gitlab|gitea|plain
#   the key can also come from PL_SOURCE_KEY
```

It reads the source the way the launcher does and prints every problem. It exits with status 1 if any are errors. Warnings, such as missing hashes or a missing `date_modified`, don't stop a project from working.

## Exports and imports

When an instance is exported, each source gets its own section, and so do the person's own files. For a custom source the choices are:

- **include a reference:** a link in `modrinth.index.json`,
- **include the file:** copied into `overrides/`,
- **don't include.**

References keep the file's own URL (public or private) and its SHA-1, SHA-512 and size. The pack's `perfectlauncher.json` names each source with `id`, `name`, `url`, `git_ref`, `host` and the paths that came from it, so the importing launcher can offer to add it. **API keys are never written into a pack.**

When a pack is imported, files that can't be downloaded don't stop the import. This happens when the source isn't added yet, its key is missing, or a link is dead. The instance is created, and those files wait in its Content tab with **Try again** and **Remove**. A dialog offers to add each unknown source, with a field for its API key.
