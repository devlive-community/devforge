## 消息

用户看到的每段文字都是插件自身消息的键，而不是字面文本。英文写在 `locales/en.json`（扁平对象）里；其他语言由语言包提供，因此插件只需附带英文。

```json
{
  "plugin.name": "Hello",
  "action.say": "Say Hello",
  "settings.greeting": "Greeting",
  "counter.value": "{count, plural, one {# click} other {# clicks}}"
}
```

消息使用 ICU 消息格式。含占位符的消息里不要使用撇号，ICU 会把它当作引号。插件返回的错误是带参数的错误码，同样由这些文件翻译。

## 动作与菜单

动作把命令放进菜单、编辑器和项目视图的右键菜单以及键位表。`when` 决定在哪里提供；用户可以在设置中重新绑定 `keybinding`。

```toml
[[actions]]
id = "com.example.hello.say"
command = "com.example.hello.say"
text = "action.say"
when = "window.kind == 'project'"
groups = ["ProjectView.Popup.New"]
keybinding = "CmdOrCtrl+Alt+H"
```

各字段的作用、`when` 可用的键和 `groups` 可用的菜单见[清单参考](../plugin-manifest/)。

## 设置

设置是 JSON Schema，可以写在清单里，也可以放在单独的文件中。设置对话框用自己的控件绘制页面；值按用户保存，项目或组织策略可以覆盖。

```toml
[settings]
page = { id = "hello", title = "settings.title", parent = "languages" }

[[settings.properties]]
key = "greeting"               # stored as hello.greeting
type = "string"
default = "Hello"
title = "settings.greeting"
description = "settings.greeting.hint"

[[settings.properties]]
key = "repeat"
type = "integer"
minimum = 1
maximum = 10
default = 1
title = "settings.repeat"
```

`[settings]` 表：

<!-- fields:settings -->

其中的 `page`：

<!-- fields:settings-page -->

每项设置：

<!-- fields:setting -->

分组的页面可以容纳其他插件的设置：`page = { parent = "ai", group = "models" }` 会把设置放进该分组，不再单独占一页。AI 页的分组有 `models`、`agent`、`tools` 和 `organization`。

没有 `page` 表时页面以插件命名。设置项较多时可用 `schema = "settings.schema.json"` 代替 `properties`。已存的值需要迁移时提高 `version`。

如果某项设置是用户电脑上的程序或文件夹，请在声明中写明，还可以由插件自动查找：

```toml
[[settings.properties]]
key = "compiler"
type = "string"
x-choices = "file"             # 程序；文件夹用 "directory"
x-detect = "settings"          # 插件代码中的一个实现
default = ""
title = "settings.compiler"
```

设置页会显示浏览按钮，并在下方显示查找结果。声明了 `x-detect` 时，插件代码会收到 `detect` 调用，参数为 `{key, value, project?}`，返回 `{choices: [{value, detail?}], uses?, downloads?}`：找到的路径，默认使用的排在最前；当前设置值实际对应的路径，找不到时为 null；以及没有找到时插件是否会自行下载。用户可能选择程序本身，也可能选择它所在的文件夹，两种都要支持。

使用设置同步时，开关、数字和选项（`enum`）的值会在用户的多台电脑间共用；文本、列表和对象不会，因为其中可能有密码或路径。要同步这类设置，请声明 `"x-sync" = true`；只适用于一台电脑或表示授权的设置，请声明 `"x-sync" = false`。

## 工具窗口

工具窗口是项目窗口左侧、右侧或底部的面板，有三种绘制方式：

| 方式 | 键 | 权限 | 适用于 |
| --- | --- | --- | --- |
| 声明式视图 | `view = "ui/views/x.toml"` | `toolwindow` | 由宿主绘制的树、列表和表单 |
| UI 模块 | `module = "ui/x.js"` | `toolwindow`、`ui-module` | 用宿主组件构成的交互面板 |
| 沙箱页面 | `webview = "ui/x.html"` | `toolwindow`、`webview` | 已有的网页内容 |

```toml
[[extensions."org.devlive.devforge.platform.toolWindow"]]
id = "counter"
anchor = "bottom"
button = false                 # 可选：默认不占按钮，从“…”里打开
title = "toolwindow.counter"
icon = "terminal"
module = "ui/module/index.js"
```

UI 模块是普通的 ES 模块。它的默认导出接收宿主 SDK（React、组件库以及取消息用的 `t`），返回要挂载的组件。请使用宿主的组件和设计变量（`var(--df-…)`）设置样式，这样它会随所有主题变化。

```js
export default function define(sdk) {
  const { React, ui } = sdk;
  return function Panel() {
    const [count, setCount] = React.useState(0);
    return React.createElement(ui.Button, { onClick: () => setCount((n) => n + 1) }, sdk.t("counter.value", { count }));
  };
}
```

SDK 提供的内容：

| 名称 | 作用 |
| --- | --- |
| `apiVersion`, `plugin` | 该接口的版本（`1`）和插件的 id |
| `React` | 宿主的 React，不要自行打包 |
| `ui` | 宿主的组件，如 `Button`、`Empty`、`Spinner`、`Tabs`，以及 `CodeField`（小型代码编辑框）、`Markdown` 和 `ConsoleText` |
| `t(key, values?)` | 取插件消息中某个键的文字，使用用户的语言 |
| `backend.call(method, params?)` | 调用插件自己的代码并得到结果，代码没有运行时会先启动 |
| `backend.on(topic, handler)` | 接收插件代码以 `topic` 发出的事件，返回用于停止的函数 |
| `run(command, args?)` | 执行命令，也可以是 DevForge 的命令 |
| `onCommand(command, handler)` | 菜单或快捷键执行插件自己的命令时由它处理，返回用于停止的函数 |
| `openFile(path, at?)` | 在编辑器中打开文件；`at` 为 `{line, from, to}`，行号从 0 开始 |
| `activeFile()`, `onActiveFile(listener)` | 用户正在编辑的文件路径（没有时为 `null`），以及它改变时的通知 |
| `openToolWindow(id)` | 按完整 id（`<插件>.<窗口>`）打开工具窗口 |
| `openSettings(page, part?)` | 打开插件自己的 `settingsPage` 页面，`part` 会传给该页面的模块 |
| `openProject(path)` | 在单独的窗口中把文件夹作为项目打开，已打开时切换过去 |
| `openUrl(url)` | 在浏览器中打开 `http` 或 `https` 地址 |
| `showDiff({title?, left, right})` | 对比两段文本（`{title?, text}`）或两张图片（`{title?, picture}`） |
| `showMerge({title?, ours, base, theirs})` | 显示三方合并，得到用户应用的文本，取消时为 `null` |
| `applyChanges({title, changes})` | 把多个文件的修改作为可撤销的一步应用，见下文 |
| `saveFiles()` | 保存所有未保存的文件。需要从磁盘读取文件之前调用 |
| `pickFile()`, `pickFolder()` | 让用户选择文件或文件夹，得到路径，取消时为 `null` |
| `saveFile(name)`, `saveText(name, text)` | 询问保存位置；`saveText` 还会写入文本 |
| `linksIn(line, folder?)` | 找出程序输出的一行中的文件和网址 |
| `ai.commitMessage(diff, root?)` | 用用户为提交选择的模型，为差异生成提交说明 |
| `ai.toAgent({files?, path?})` | 打开 Agent，并把它们附加到下一条消息 |

旧版本中可能没有 `saveText`、`openSettings`、`ai` 和 `ai.toAgent`，调用前请先检查，例如 `sdk.openSettings?.("page")`。调用失败时会以 `{code, params}` 拒绝，用 `sdk.t("error." + code, params)` 显示。

`sdk.pickFile()` 和 `sdk.saveFile(name)` 打开系统的文件对话框，返回用户所选文件的完整路径，取消时返回 `null`。读写文件由插件自己的后端代码完成。

`sdk.openProject(path)` 在单独的窗口中把文件夹作为项目打开；已经打开时，切换到它的窗口。

`sdk.applyChanges({ title, changes })` 把多个文件的编辑作为一次改动应用，用户可以撤销。`changes` 的每一项包含 `path`、`kind: "edit"` 和 `edits`；每个编辑包含按字节计算的 `start`、`end`，原来的文本 `old` 和新的 `text`。已在编辑器中打开的文件会在编辑器里修改，不会自动保存。

`sdk.run(command, args)` 运行一条命令。插件自己的命令如果没有由代码注册，会交给它的界面模块（`sdk.onCommand`）；`<plugin>.<window>.<name>` 会先打开对应的工具窗口，与菜单动作一致。

`sdk.linksIn(line, folder)` 像运行控制台一样，找出程序输出的一行中的文件和网址。每个链接包含它在该行中的 `start`、`end`，以及用于打开它的 `open()`。`folder` 是程序运行时所在的目录。

## 编辑器按键

插件可以提供其他编辑器的按键方式。它的模块会在编辑器之前收到文本编辑器中的每一次按键。需要 `ui-module` 权限；`setting` 是插件自己的一个是否类设置，用来开启它。

```toml
[[extensions."org.devlive.devforge.platform.editorKeys"]]
id = "sample"
module = "ui/keys/index.js"
setting = "enabled"
```

默认导出接收 SDK，返回一个函数；每个编辑器都会用编辑器对象和插件设置调用它。该函数返回 `key(event)`（这次按键是否已处理）、`typing()`（输入的文字是否写入文件），以及可选的 `moved()`（文本或选区因其他原因改变时调用）。

```js
export default function define(sdk) {
  return function attach(editor, settings) {
    return {
      typing: () => true,
      key(event) {
        if (!event.ctrlKey || event.key !== "j") return false;
        const { head } = editor.selection();
        editor.change([{ from: head, to: head, insert: "\n" }], head + 1);
        return true;
      },
    };
  };
}
```

编辑器对象提供 `text()`、`selection()`、`select(anchor, head)`、`change(edits, head)`、`group(on)`（一起撤销的内容）、`undo(times)`、`redo(times)`、`run(command)`、`save()`、`close()`、`scroll(where)`、`page()`、`indent()`、`copy(text)`、`paste()`，以及显示块状光标和正文下方状态行的 `show({ block, mode, line })`。`vim` 插件是一个完整示例。

## 文件编辑器

插件可以用自己的方式显示某种文件，而不是显示为文本，例如把笔记本显示为单元格。需要 `ui-module` 权限：

```toml
[[extensions."org.devlive.devforge.platform.fileEditor"]]
id = "notebook"
title = "editor.notebook"
extensions = [".ipynb"]
module = "ui/notebook/index.js"
```

组件通过 `file` 得到文件：

```js
export default function define(sdk) {
  return function Editor({ file }) {
    // file.path、file.name、file.readonly
    // file.text()                    当前文本，包括未保存的修改
    // file.setText(text, group)      修改文本；同一 group 的修改一起撤销
    // file.onText(listener)          文本被别处修改，例如撤销
    // file.onCommand(handler)        菜单命令；已执行时返回 true
    // file.onClosed(listener)        已没有标签页打开该文件
  };
}
```

保存、撤销和磁盘变化由 IDE 处理，与其他文件一样。文本框撤销的是自己输入的内容；只用来接收按键的文本框请加上 `data-undo="file"`，在其中撤销就是撤销对文件的修改。编辑器上方可以切换到文本：这时组件会被移除，但只有文件关闭后才会调用 `onClosed`。`ui.CodeField` 的 `language` 接受一个文件名，用来给文本着色；`ui.Markdown` 和 `ui.ConsoleText` 显示相应格式的 `text`。

对于不是文本的文件，请加上 `binary = true`；不写 `extensions` 时，凡是没有其他编辑器认领的这类文件都由它打开。这时组件得到的 `file` 不同，只能读取：

```js
// file.path、file.name、file.size
// await file.bytes(from, length)      Uint8Array，最多 1 MiB；失败时的 Error 可以直接显示
// await file.entries()                ZIP 压缩包中的文件：{root, entries}；用 sdk.openFile(root + name) 打开
```

扩展名在 `extensions` 中的文件，即使内容看起来像文本，也由它打开。如果这类文件含有文字，可以用 `textModule` 指定另一个模块，让 AI 能读到：Agent 的读文件工具和 `@file` 会使用它给出的文字。该模块的默认导出返回一个函数而不是组件，参数是同样的 `file`，结果是文字；没有文字时，以可以直接显示的 `Error` 拒绝。不打开编辑器也会运行。

`sdk.ai.toAgent({ files, path })` 打开 AI Agent，并为用户的下一条消息准备内容：附上 `files`（图片，以及 256 KB 以内的文本），提及 `path` 处的文件。对于项目外的文档，改为附上它的 `textModule` 给出的文字。没有 Agent，或者项目外的文件没有这样的模块时，返回 `false`，不做任何事。

文件在磁盘上变化后，组件会收到新的 `file`，其中是新的大小。请重新读取，并保持用户所在的位置。

## 绘制代码块

`codeBlock` 插件把某种语言的代码块画成图，用于 Markdown 预览和 AI 回答；写了 `extensions` 时也用于整个文件：

```toml
[[extensions."org.devlive.devforge.platform.codeBlock"]]
id = "sample"
languages = ["sample"]
extensions = [".sample"]
module = "ui/sample/index.js"
```

默认导出返回的是函数，而不是组件。它接收文本和 `{ dark }`，返回 `{ svg, width, height }`。文本有误时，用 `Error` 拒绝并在消息中说明原因。SVG 以图片方式显示，其中的内容不会运行或加载。

## 首次运行向导

插件可以向首次启动时显示的向导添加步骤。步骤用与设置对话框相同的控件显示（任意插件的）设置，不需要编写界面代码。一个存在的设置都没有的步骤不会显示。

```toml
[[extensions."org.devlive.devforge.platform.onboarding"]]
id = "style"
title = "onboarding.style"
description = "onboarding.style.hint"
settings = ["hello.greeting", "editor.tabSize"]
order = 50                     # smaller first; 0–9 belong to the platform
```

[示例插件](https://github.com/devlive-community/devforge/tree/dev/plugins/samples)中有可直接复制的声明式视图、UI 模块和沙箱页面。
