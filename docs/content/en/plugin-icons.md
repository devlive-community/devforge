A set of icons changes how files and folders look in the project view, tabs, search and lists. It needs only a manifest, a JSON file and pictures. The user chooses it under **Settings > Appearance > File icons**.

## Start

```bash
cargo run -p devforge-cli -- plugin new ./my-icons --id com.example.icons
```

## Declare it

```toml
[[extensions."org.devlive.devforge.platform.iconTheme"]]
id = "mine"
label = "icons.mine"
file = "icons.json"
```

## Say which file has which icon

```json
{
  "icons": "icons",
  "file": "file",
  "folder": "folder",
  "names": { "dockerfile": "docker" },
  "extensions": { "ts": "typescript", "d.ts": "typescript-types" },
  "folders": { "src": "folder-src" }
}
```

| Field | Meaning |
| --- | --- |
| `icons` | The folder of the pictures |
| `file`, `folder` | The icons of everything not named below |
| `names` | Whole file names. They count before endings |
| `extensions` | Endings without the first dot. The longest one counts: `d.ts` before `ts` |
| `folders` | Folder names |

Names are in lowercase here and match any case. An icon that is named but not there is an error, which the plugin manager shows.

## Draw the icons

An icon is the file `icons/<name>.svg`: at most 32 KB, its name in lowercase letters, digits and `-`, starting with `<svg`. `<name>-open.svg` is used for an open folder. Draw on a square `viewBox` and look at the icon at 16 pixels, over a light and a dark background. Scripts and outside links in an SVG do not work. Use only shapes you may use: logos usually belong to someone.

The `file-icons` plugin is a complete example, and draws its icons with a script.

## Try it

```bash
cargo run -p devforge-cli -- plugin pack ./my-icons --output ./my-icons.dfp
```

Install the `.dfp` file from the plugin manager, see [Manage plugins](../plugins/). Raise `version` in `plugin.toml` for every change you publish: of two copies of a plugin DevForge uses the newer one. [Package, sign, and publish](../plugin-publishing/) says how others get it.
