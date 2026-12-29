主题为工作台、编辑器和终端提供新的颜色，只需要一份清单和一个 JSON 文件。用户在**设置 > 外观 > 主题**中选择。

## 开始

```bash
cargo run -p devforge-cli -- plugin new ./dusk --id com.example.dusk
```

## 声明主题

```toml
[[extensions."org.devlive.devforge.platform.theme"]]
id = "dusk"
label = "theme.dusk"
base = "dark"
file = "themes/dusk.json"
```

`label` 是 `locales/en.json` 中的键。`base` 为 `light` 或 `dark`：文件中没有写的颜色沿用它的颜色。一个插件可以声明多个主题。

## 选择颜色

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

| 名称 | 用途 |
| --- | --- |
| `bg`、`surface`、`surface-2`、`elevated`、`chrome`、`overlay` | 各层区域，由后到前 |
| `fg`、`fg-muted`、`fg-subtle`、`fg-on-primary` | 文字 |
| `border`、`border-strong`、`ring`、`hover`、`active`、`scrollbar` | 线条和状态 |
| `primary`、`success`、`warning`、`danger`、`info` | 含义色；都有用作背景的 `-soft`，`primary` 和 `danger` 还有 `-hover` |
| `syntax-keyword`、`-string`、`-number`、`-comment`、`-type`、`-type-parameter`、`-function`、`-property`、`-annotation` | 代码 |
| `ansi-black` … `ansi-white`、`ansi-bright-black` … `ansi-bright-white` | 终端 |

颜色写作 `#rrggbb` 或 `rgb(r g b / 透明度)`。文字与背景的对比度应不低于 4.5:1。`theme-pack` 和 `theme-high-contrast` 插件列出了全部颜色。

## 试用

```bash
cargo run -p devforge-cli -- plugin pack ./dusk --output ./dusk.dfp
```

在插件管理器中安装生成的 `.dfp` 文件，参见[管理插件](../plugins/)。每次发布修改都要提高 `plugin.toml` 中的 `version`：同一个插件有两份时，DevForge 使用较新的一份。提供给其他人使用的方法见[打包、签名与发布](../plugin-publishing/)。
