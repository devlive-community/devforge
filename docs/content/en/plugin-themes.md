A theme gives the workbench, the editor and the terminal new colors. It needs only a manifest and a JSON file. The user chooses it under **Settings > Appearance > Theme**.

## Start

```bash
cargo run -p devforge-cli -- plugin new ./dusk --id com.example.dusk
```

## Declare it

```toml
[[extensions."org.devlive.devforge.platform.theme"]]
id = "dusk"
label = "theme.dusk"
base = "dark"
file = "themes/dusk.json"
```

`label` is a key of `locales/en.json`. `base` is `light` or `dark`: colors the file leaves out stay as they are there. One plugin may declare several themes.

## Choose the colors

```json
{
  "colors": {
    "bg": "#1c1917",
    "surface": "#211d1b",
    "fg": "#ece4dc",
    "fg-muted": "#b8ada3",
    "border": "#3a332e",
    "primary": "#f59e4b",
    "syntax-keyword": "#f0915a",
    "syntax-string": "#a9cf7a",
    "ansi-red": "#ef6b5e"
  }
}
```

| Names | What they color |
| --- | --- |
| `bg`, `surface`, `surface-2`, `elevated`, `chrome`, `overlay` | Areas, from the back to the front |
| `fg`, `fg-muted`, `fg-subtle`, `fg-on-primary` | Text |
| `border`, `border-strong`, `ring`, `hover`, `active`, `scrollbar` | Lines and states |
| `primary`, `success`, `warning`, `danger`, `info` | Meaning; each also with `-soft` for its background, `primary` and `danger` also with `-hover` |
| `syntax-keyword`, `-string`, `-number`, `-comment`, `-type`, `-type-parameter`, `-function`, `-property`, `-annotation` | Code |
| `ansi-black` … `ansi-white`, `ansi-bright-black` … `ansi-bright-white` | The terminal |

Colors are `#rrggbb` or `rgb(r g b / alpha)`. Keep text at a contrast of at least 4.5 to 1 with the area behind it. The `theme-pack` and `theme-high-contrast` plugins name every color.

## Try it

```bash
cargo run -p devforge-cli -- plugin pack ./dusk --output ./dusk.dfp
```

Install the `.dfp` file from the plugin manager, see [Manage plugins](../plugins/). Raise `version` in `plugin.toml` for every change you publish: of two copies of a plugin DevForge uses the newer one. [Package, sign, and publish](../plugin-publishing/) says how others get it.
