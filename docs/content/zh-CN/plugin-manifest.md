## plugin 表

每个包的根目录都有 `plugin.toml`。它以 schema 版本和 `[plugin]` 表开头：

```toml
schema = 1

[plugin]
id = "com.example.hello"        # reverse domain name, lowercase
name = "plugin.name"            # a key of locales/en.json
version = "1.0.0"               # semantic version
license = "Apache-2.0"          # SPDX expression, or Commercial
runtime = "wasm"                # wasm | process; omit for data-only plugins
entry = "plugin.wasm"           # the component or executable inside the package
kind = "plugin"                 # plugin | pack | language-pack
dynamic = "auto"                # or false when every change needs a restart
category = "language"           # optional: offered at the first run as a language to work with

[plugin.vendor]
name = "Example"
url = "https://example.com"
```

<!-- fields:plugin -->

`[plugin.vendor]` 说明由谁提供：

<!-- fields:vendor -->

清单中的其他表，下文逐一说明：

<!-- fields:manifest -->

## 兼容性与依赖

```toml
[compatibility]
platform = ">=0.1.0, <1.0.0"
api = { "devforge:platform" = "^1.0" }
os = ["macos", "linux", "windows"]     # empty: every system
arch = ["x86_64", "aarch64"]           # empty: every architecture

[dependencies]
"org.devlive.devforge.toolchains" = ">=0.1.0, <1.0.0"

[optional-dependencies]
"org.devlive.devforge.git" = ">=0.1.0"

[incompatible]
"com.example.legacy" = "<2.0.0"
```

<!-- fields:compatibility -->

版本范围可以写成 `^1.2`、`>=0.1.0, <1.0.0` 或 `*`。

只有平台版本、必需依赖和操作系统都满足时插件才会加载。可选依赖存在时会先加载。插件管理器会说明缺少什么。

## 权限

除非清单申请，插件无法访问包以外的任何东西。用户在安装前会看到申请的权限。

| 类别 | 取值 | 允许插件 |
| --- | --- | --- |
| `fs` | `project:r`、`project:rw` | 读取项目文件，或同时可以写入 |
| | `temp:rw`、`plugin-data:rw` | 使用临时文件，以及插件自己长期保留的文件夹 |
| | `user:~/.m2:r` | 读取用户的某个文件夹 |
| `process` | `@toolchain:<名称>`、`@plugin:<包内路径>`、`@shell` | 启动 SDK 中的程序、包内的程序或任意命令 |
| `network` | `repo.maven.apache.org`、`*.example.com` | 访问这些主机 |
| | `@settings:<键>`、`*` | 访问设置中填写的地址，或所有主机 |
| `workspace` | `model:read`、`model:write` | 读取或修改项目模型：模块和依赖 |
| | `documents:read`、`documents:write` | 读取或修改打开的文件，包括未保存的内容 |
| | `index:read`、`vcs:read` | 读取索引和版本控制状态 |
| `ui` | `toolwindow`、`statusbar`、`settings`、`editor` | 在这些位置添加内容 |
| | `notifications`、`dialogs` | 显示通知和对话框 |
| | `ui-module`、`webview` | 附带 UI 模块或网页 |
| `secrets` | `own` | 在系统钥匙串中保存密码，只能读取自己的 |
| `accounts` | `credentials` | 使用用户已登录的账号 |
| `ai` | `complete`、`ask`、`tools`、`agent`、`organization`、`audit` | 使用 AI，见下文 |

```toml
[permissions]
fs = ["project:r"]
network = ["@settings:example.server"]
```

`ai = ["organization"]` 允许插件设置组织的 AI 策略（`ai/organization`）：用户无法放宽的一层，可以关闭 AI、只允许部分提供者、锁定各角色的模型、禁用 `@web`、限制 Agent 的最高模式，并用 `hosts` 让提供者插件只能访问私有网关。`ai = ["audit"]` 让插件收到每次 AI 请求结束后的审计记录（事件 `ai.audited`，不含请求与回答正文），用于上报集中审计。

`ai = ["agent"]` 允许插件在自己数据文件夹内的目录（例如为后台任务创建的 Git worktree）中运行 Agent 会话（`ai/agentStart`、`ai/agentStatus`、`ai/agentStop`）。需要批准的调用会等待用户，用户可在 Agent 窗口中找到该会话；会话结束时插件收到事件 `ai.agentFinished`。

`ai = ["ask"]` 允许插件按用户的 AI 设置，向编辑角色的模型询问某个文件（`ai/ask`）。如果问题里还包含其他文件的内容（例如代码审查），要在 `files` 中列出这些文件：每个都必须在项目内并通过 AI 忽略规则，请求日志会把它们全部记下。

## 激活

代码只在需要时启动。激活事件列出启动它的时机；没有激活事件的插件在其某个扩展首次被使用时启动。

```toml
[activation]
on = ["workspaceContains:**/pom.xml"]
```

| 事件 | 启动时机 |
| --- | --- |
| `onStartup` | 随 DevForge 启动。只用于必须从一开始就运行的内容，它会让每次启动变慢 |
| `workspaceContains:<通配符>` | 打开的项目中有匹配的文件时，如 `workspaceContains:**/*.toy` |

清单也接受 `onLanguage:`、`onFileType:`、`onView:`、`command:` 和 `onPlugin:`，供后续版本使用，目前不需要写：带代码的插件在它的命令、窗口、服务或扩展首次被使用时就会启动。

## 贡献

贡献按扩展点的完整 id 提交。[扩展点参考](../extension-points/)列出了每个扩展点及其条目格式。

```toml
[[extensions."org.devlive.devforge.platform.fileTemplate"]]
id = "class"
text = "template.class"
extension = "java"
body = "public class $NAME$ {\n    $END$\n}\n"
```

也可以用 `file` 代替 `extension` 给出完整的文件名：`$NAME$_test.go`，或者 `Dockerfile`，后者新建时不再询问名称。`append = true` 会把缺少的行加到已存在的固定名称文件中。`icon` 是内置图标的名称，`group` 把条目放进你用 `actionGroup` 扩展点声明的菜单组，例如 `ProjectView.Popup.New.Languages` 下的子菜单。`body` 中还会填入 `$PACKAGE$`、`$FOLDER$` 和 `$DATE$`，`#if ($PACKAGE$)…#end` 只在有包名时保留。

用户可以修改每个模板，清单里不需要再写什么：DevForge 会在插件的设置页中加入**新建文件的模板**；插件没有自己的设置时，会为它生成这个页面。如果模板放在子菜单里，子菜单的最后一项会打开该页面。只保存用户改动的部分，并按模板的 `id` 对应，所以各版本之间请保持 id 不变。`edit` 和以 `own.` 开头的 id 已被占用。

只提供自己语言或工具的文件。有多个模板时，请声明一个子菜单，并把它的 `text` 写成插件的名称（`plugin.<名称>.name`），让菜单、插件和设置页的名字一致。

动作、设置和服务有各自的表。

## 动作

动作是用户可以通过菜单、快捷键或查找操作执行的命令：

```toml
[[actions]]
id = "com.example.hello.say"
command = "com.example.hello.say"
text = "action.say"
when = "window.kind == 'project'"
groups = ["Editor.Popup.Vcs"]
keybinding = "CmdOrCtrl+Alt+H"
```

<!-- fields:action -->

`when` 用键与值比较，可用 `&&`、`||` 和 `!` 组合：

| 键 | 值 |
| --- | --- |
| `window.kind` | `project` 或 `welcome` |
| `os` | `macos`、`windows` 或 `linux` |
| `item.kind` | 在项目视图中：`file` 或 `dir` |

`groups` 可以使用的菜单：

| 菜单组 | 位置 |
| --- | --- |
| `MainMenu.File`、`.Edit`、`.Navigate`、`.Refactor`、`.Run`、`.Vcs`、`.Window` | 主菜单 |
| `Editor.Popup`，以及 `.Ai`、`.Clipboard`、`.Code`、`.Navigate`、`.Refactor`、`.Run`、`.Vcs` | 编辑器右键菜单 |
| `EditorTab.Popup`，以及 `.Close`、`.Path`、`.Split` | 标签页右键菜单 |
| `ProjectView.Popup`，以及 `.Edit`、`.New`、`.New.Languages`、`.New.Files`、`.Path`、`.Refactor`、`.Run`、`.Vcs` | 项目视图右键菜单 |
| `ProjectView.Library`，以及 `.Path` | **外部库**中文件的右键菜单，这些文件只读 |

## 服务

服务是其他插件按接口名称调用的代码：

```toml
[[services]]
interface = "example:hello/greeter@1.0.0"
impl = "greeter"
```

<!-- fields:service -->

设置的写法见[界面、设置与消息](../plugin-ui/)。

## 自己的扩展点

插件可以为其他插件开放扩展点，完整 id 为插件 id 加名称。

```toml
[[extension-points]]
name = "archetype"
declarative = true          # entries are data
dynamic = true              # may change without a restart
```

<!-- fields:extension-point -->

## 资源

大体积的外部组件只声明、不打包：首次使用时下载，按哈希校验，并在插件之间共享。

下载前会询问用户，并展示这里声明的 `version`、`size` 和 `license`，所以请填写完整。调用 `resources/ensure` 时，可用 `component` 补充 `name`、`why`（插件文本的键，说明用途）和 `setting`（用来指定用户自有程序的设置项）。没有声明的文件用 `net/download` 下载，它接受同样的 `component`，还可以带上 `version`、`size` 和 `license`；不提供时，用户只能看到文件名。用户已经开始操作、正等着这个组件时，设置 `wanted`，这样拒绝后仍会再次询问。只有用户刚刚亲自选择了这项下载时，才能设置 `asked`。`net/allow` 通过 `components` 一次询问多个组件。用户拒绝时，下载会以 `download.declined` 失败：请显示该错误，并让插件的其他功能照常工作。

```toml
[[resources]]
id = "server"
version = "1.40.0"
kind = "archive"                 # archive | file | jar
platform = "linux-x86_64"        # or any
url = "https://example.com/server-1.40.0.tar.gz"
mirrors = ["@settings:example.mirror"]
sha256 = "…"
size = 52428800
license = "EPL-2.0"
```

<!-- fields:resource -->

## 插件包与语言包

插件包把其他插件一起安装；语言包翻译平台和其他插件。

```toml
[plugin]
kind = "pack"

[pack]
members = [
  { id = "org.devlive.devforge.java", version = "^0.1" },
  { id = "org.devlive.devforge.gradle", version = "^0.1", optional = true },
]
```

成员的字段：

<!-- fields:member -->

```toml
[plugin]
kind = "language-pack"

[language-pack]
locale = "fr-FR"
native-name = "Français"
targets = [{ plugin = "org.devlive.devforge.platform", version = ">=0.1.0", file = "translations/platform.json" }]
```

<!-- fields:language-pack -->

发布前对包运行 `devforge-cli plugin verify` 检查清单。
