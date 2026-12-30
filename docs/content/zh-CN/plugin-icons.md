一套图标会改变文件和文件夹在项目视图、标签页、搜索和列表中的样子，也会改变类、方法等代码符号在补全、文件结构、面包屑和搜索中的样子，只需要一份清单、一个 JSON 文件和图片。用户在**设置 > 外观 > 图标**中选择。

## 开始

```bash
cargo run -p devforge-cli -- plugin new ./my-icons --id com.example.icons
```

## 声明图标

```toml
[[extensions."org.devlive.devforge.platform.iconTheme"]]
id = "mine"
label = "icons.mine"
file = "icons.json"
```

| 字段 | 作用 |
| --- | --- |
| `id` | 图标集的标识。用户的选择按它保存，请不要更改 |
| `label` | 设置中显示的名称，写 `locales/en.json` 中的键 |
| `file` | 下面的 JSON 文件 |

## 指定各图标的用途

```json
{
  "icons": "icons",
  "file": "file",
  "folder": "folder",
  "folderOpen": "folder-open",
  "names": { "dockerfile": "docker" },
  "extensions": { "ts": "typescript", "d.ts": "typescript-types" },
  "folders": { "src": "folder-src" },
  "symbols": { "class": "symbol-class", "method": "symbol-method" }
}
```

| 字段 | 含义 |
| --- | --- |
| `icons` | 图片所在的文件夹 |
| `file`、`folder` | 下面没有列出的文件和文件夹使用的图标 |
| `folderOpen` | 展开的文件夹使用的图标 |
| `names` | 完整文件名，优先于扩展名 |
| `extensions` | 不含第一个点的扩展名，以最长的为准：`d.ts` 优先于 `ts` |
| `folders` | 文件夹名 |
| `symbols` | 代码符号，按种类填写 |

文件和文件夹的名称在这里使用小写，匹配时不区分大小写。写了名称却没有对应图片时会报错，并显示在插件管理器中。

`symbols` 可用的种类，大小写必须一致：`class`、`struct`、`interface`、`enum`、`record`、`annotation`、`typeParameter`、`method`、`function`、`constructor`、`initializer`、`field`、`property`、`key`、`variable`、`constant`、`enumMember`、`value`、`unit`、`operator`、`module`、`namespace`、`package`、`keyword`、`text`、`snippet`、`element`、`event`、`color`、`reference`。没有写的种类使用内置图标，因此可以只提供其中几个。

## 绘制图标

图标文件为 `icons/<名称>.svg`：不超过 32 KB，名称只含小写字母、数字和 `-`，内容以 `<svg` 开头。文件夹展开时使用 `<名称>-open.svg`。请使用正方形的 `viewBox`，并在 16 像素大小、浅色和深色背景下查看效果。SVG 中的脚本和外部链接不起作用。只使用你有权使用的图形，标志通常归他人所有。

`file-icons` 插件是一个完整示例，它用脚本绘制图标。

## 试用

```bash
cargo run -p devforge-cli -- plugin pack ./my-icons --output ./my-icons.dfp
```

在插件管理器中安装生成的 `.dfp` 文件，参见[管理插件](../plugins/)。每次发布修改都要提高 `plugin.toml` 中的 `version`：同一个插件有两份时，DevForge 使用较新的一份。提供给其他人使用的方法见[打包、签名与发布](../plugin-publishing/)。
