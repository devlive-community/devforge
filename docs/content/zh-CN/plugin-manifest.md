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

`edition`（`community` 或 `ultimate`）与 `entitlements` 标记需要授权的插件。`native` 运行时只留给第一方语言引擎。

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

只有平台版本、必需依赖和操作系统都满足时插件才会加载。可选依赖存在时会先加载。插件管理器会说明缺少什么。

## 权限

除非清单申请，插件无法访问包以外的任何东西。用户在安装前会看到申请的权限。

| 类别 | 取值 |
| --- | --- |
| `fs` | `project:r`、`project:rw`、`temp:rw`、`plugin-data:rw`、`user:~/.m2:r` |
| `process` | `@toolchain:<名称>`、`@plugin:<包内路径>`、`@shell` |
| `network` | `repo.maven.apache.org`、`*.example.com`、`@settings:<键>`、`*` |
| `workspace` | `model:read`、`model:write`、`documents:read`、`documents:write`、`index:read`、`vcs:read` |
| `ui` | `toolwindow`、`notifications`、`editor`、`statusbar`、`dialogs`、`settings`、`ui-module`、`webview` |
| `secrets` | `own` |
| `accounts` | `credentials` |
| `ai` | `complete`、`ask`、`tools`、`organization`、`audit` |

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
on = ["workspaceContains:**/pom.xml", "onLanguage:java", "command:maven.*", "onPlugin:org.devlive.devforge.java"]
```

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

如果要让用户修改插件的模板，就把模板放在插件自己的一项设置里，用户在该插件的设置页中编辑：

```toml
[[extensions."org.devlive.devforge.platform.fileTemplate"]]
id = "rules"
setting = "templates"            # 本插件的一项设置
edit = "template.edit"           # 分组中的最后一项：打开这项设置
append = true

[settings]
[[settings.properties]]
key = "templates"
type = "array"
x-control = "fileTemplates"
title = "settings.templates"

[[settings.properties.default]]  # 插件自带的每个模板各写一段
title = "template.rust"          # 插件的文案键，或任意文字
file = ".gitignore"
body = "target/\n"
```

动作、设置和服务有各自的表：

```toml
[[actions]]
id = "com.example.hello.say"
command = "com.example.hello.say"
text = "action.say"
when = "window.kind == 'project'"
groups = ["Editor.Popup.Vcs"]
keybinding = "CmdOrCtrl+Alt+H"

[[services]]
interface = "example:hello/greeter@1.0.0"
impl = "greeter"
level = "project"             # app | project
```

设置的写法见[界面、设置与消息](../plugin-ui/)。

## 自己的扩展点

插件可以为其他插件开放扩展点，完整 id 为插件 id 加名称。

```toml
[[extension-points]]
name = "archetype"
declarative = true          # entries are data
dynamic = true              # may change without a restart
area = "app"                # app | project
```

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
requires = ["@toolchain:jdk>=21"]
```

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

```toml
[plugin]
kind = "language-pack"

[language-pack]
locale = "fr-FR"
native-name = "Français"
targets = [{ plugin = "org.devlive.devforge.platform", version = ">=0.1.0", file = "translations/platform.json" }]
```

发布前对包运行 `devforge-cli plugin verify` 检查清单。
