快捷键方案为各操作提供另一套默认按键，例如用户已经习惯的按键，只需要一份清单和一个 JSON 文件。用户在**设置 > 外观 > 快捷键**中选择。

## 开始

```bash
cargo run -p devforge-cli -- plugin new ./my-keys --id com.example.keys
```

## 声明方案

```toml
[[extensions."org.devlive.devforge.platform.keymap"]]
id = "mine"
label = "keymap.mine"
file = "keymaps/mine.json"
```

## 指定按键

```json
{
  "keybindings": {
    "platform.gotoFile": ["CmdOrCtrl+P"],
    "platform.quickDocumentation": ["CmdOrCtrl+K CmdOrCtrl+I"],
    "platform.expandSelection": { "mac": ["Ctrl+Shift+Cmd+Right"], "other": ["Alt+Shift+Right"] },
    "platform.newScratch": []
  }
}
```

- 只列出按键不同的操作。其他操作保留原来的按键，但方案已使用的按键会从它们那里移除。
- 一个操作可以有多个按键，空列表表示没有按键。
- 组合键写成用空格分隔的两个按键。
- `CmdOrCtrl` 在 macOS 上是 Cmd，在其他系统上是 Ctrl。用 `mac` 和 `other` 可以分别指定。
- 用户自己设置的按键优先于方案中的按键。

操作的 id 就是自带的 `keymaps` 插件中 `platform.…` 形式的名称，该插件也是一个完整示例。其他插件的操作使用其清单中的 id。要为自己插件的操作设置按键，请在声明该操作时指定，参见[界面、设置与消息](../plugin-ui/)。

## 试用

```bash
cargo run -p devforge-cli -- plugin pack ./my-keys --output ./my-keys.dfp
```

在插件管理器中安装生成的 `.dfp` 文件，参见[管理插件](../plugins/)。每次发布修改都要提高 `plugin.toml` 中的 `version`：同一个插件有两份时，DevForge 使用较新的一份。提供给其他人使用的方法见[打包、签名与发布](../plugin-publishing/)。
