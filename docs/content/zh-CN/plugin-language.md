一种语言就是一个插件。DevForge 本身不包含任何语言的名称：着色、补全、检查、运行和测试都来自插件的声明，**增加语言不需要修改 DevForge 的代码**。其中很多内容只需要 `plugin.toml`，其余由插件自己的代码完成。本页从最简单的部分讲起，每一部分都是可选的。

## 开始

```bash
cargo run -p devforge-cli -- plugin new ./toy --id com.example.toy
```

`run.test` 这样的文字是插件 `locales/en.json` 中的键，参见[界面、设置与消息](../plugin-ui/)。

## 文件、注释与着色

```toml
[[extensions."org.devlive.devforge.platform.language"]]
id = "toy"
product = "Toy"
extensions = [".toy"]
lineComments = ["#"]
strings = ['"']

[[extensions."org.devlive.devforge.platform.textmateGrammar"]]
language = "toy"
scopeName = "source.toy"
grammar = "grammars/toy.tmLanguage.json"
extensions = [".toy"]
```

核心中没有语言清单，与某种语言有关的显示和行为都来自这份声明。适用时请写明：

| 字段 | 作用 |
| --- | --- |
| `product` | 显示给用户的名称，如 `C#`；省略时为首字母大写的 `id`。新建草稿文件的列表和**设置**中的语言标签使用它 |
| `sourceFolders` | 其下级文件夹对应包名的文件夹，如 `src/main/kotlin` 中的 `kotlin`。构建工具没有说明时，新建文件模板的 `$PACKAGE$` 由此得出 |
| `namedIn` | 会写出该语言全名（`a.b.Order`）的文件后缀，如 `.xml`。重命名时同步修改这些文件 |
| `importedIn` | 同上，用于先导入全名、再写简单名称的文件，两种写法都会修改 |
| `artifactsIn` | 同时会写出已发布构件名称的文件名结尾，如 `pom.xml`。与被重命名的包同名的构件保持不变 |
| `nameFolders` | 其中的文件以全名命名的文件夹，如 `META-INF`。重命名时这些文件一起改名 |
| `dependencyFolders` | 存放依赖或缓存的文件夹，搜索和索引会跳过 |
| `outputFolders` | 存放构建结果的文件夹，Git 忽略它们时才跳过 |
| `generatedFolders` | 构建结果中存放生成源码的文件夹，项目会用到，因此保留 |

## 用规则运行和测试

说明如何识别测试或程序，以及用什么命令运行，不需要编写代码：

```toml
[[extensions."org.devlive.devforge.platform.runConfigurationType"]]
id = "test"
title = "run.test"
icon = "test"
places = [".toy"]           # 规则适用的文件
tests = true
folders = true

[extensions."org.devlive.devforge.platform.runConfigurationType".rules]
root = ["toy.json"]
file = ["toy", "test", "{path}"]
folder = ["toy", "test", "{path}"]
lines = [{ pattern = '^\s*test "(?<name>[^"]+)"', command = ["toy", "test", "{path}", "--only", "{name}"] }]
results = [
    { pattern = '^ok (?<name>.+)$', status = "passed" },
    { pattern = '^not ok (?<name>.+?)(?:: (?<message>.*))?$', status = "failed" },
]
```

这样就有了：行号旁的运行标记；编辑器和项目视图右键菜单中的**运行**，可运行单个测试、整个文件和整个文件夹；运行配置的表单；以及可以跳回源码的测试结果树。

| 规则 | 含义 |
| --- | --- |
| `lines` | 匹配测试或程序开始的那一行，按顺序尝试。`name` 分组是它的名称，也可以用 `name = "{分组}"` 拼出名称。`command` 只运行这一项；省略时使用 `file` |
| `file` | 运行整个文件。对于测试，只有文件中有测试时才提供 |
| `folder` | 运行文件夹中的测试，需要同时写 `folders = true` |
| `root` | 命令在文件上方最近的、包含这些文件之一的文件夹中运行，找不到时在项目文件夹中运行 |
| `results` | 匹配输出中说明测试结果的行：`name`，以及可选的 `message` 和 `file`。`status` 为 `passed`、`failed` 或 `skipped` |
| `env` | 环境变量 |

命令是单词列表，不是一行 Shell。`{file}` 是绝对路径，`{path}` 是相对于命令运行目录的路径，`{line}` 是从 1 开始的行号，其他名称对应匹配规则中的分组。`{name:regex}` 会为接受正则表达式的测试工具转义名称。如果运行的是普通程序而不是测试，省略 `tests`、`folders`、`folder` 和 `results` 即可。

## 用代码运行和测试

规则每次只看一行。如果这还不够，或者需要调试、检查 SDK、使用自己的表单，可以由插件代码回答：

```toml
[[extensions."org.devlive.devforge.platform.runConfigurationType"]]
id = "test"
title = "run.test.title"
icon = "test"
impl = "test"               # 调用插件代码时使用的名称
places = [".rb"]            # 在哪些文件的行旁显示标记
produces = true             # 能根据光标位置生成配置
tests = true                # 运行的是测试
folders = true              # 也能运行整个文件夹的测试
sdk = "ruby"                # 启动前先检查
schema = { type = "object", properties = { file = { type = "string", title = "run.test.file" } } }
```

插件代码回答以下方法。只有 `launch` 是必需的；行号从 0 开始。

| 方法 | 参数 | 返回 |
| --- | --- | --- |
| `places` | `{project, path, text}` | `{places: [{line, name}]}`：测试或程序开始的行 |
| `produce` | `{project, path, text, line}` | `{name, options}`，该处没有可运行的内容时返回 `null` |
| `folder` | `{project, path, files}` | 同上，用于文件夹中的测试 |
| `launch` | `{project, configuration, tests?}` | `{command, args?, env?, cwd?}` |
| `sdk` | `{project, configuration}` | 所需的 SDK 是否存在 |

不需要自己判断光标在哪个测试里：DevForge 根据 `places` 和代码缩进找到它，再用该测试开始的那一行调用 `produce`。程序通过 `##devforge-test {…}` 形式的输出行报告测试。

要提供**调试**，需要指定 `debugger`，并添加 `type` 相同的调试适配器；代码还要回答 `debug`：

```toml
[[extensions."org.devlive.devforge.platform.debugAdapter"]]
id = "toy"
type = "toy"
impl = "adapter"
```

`debug` 的参数与 `launch` 相同，返回 `{request, arguments, launch, waitFor?}`：如何启动程序并让它等待调试器，以及它准备好时输出的内容。`adapter` 返回如何启动调试适配器 `{command, args?}`，或它监听的位置 `{host, port}`。如果语言自身能够停下并查看内部状态（如 Ruby 和 Lua），可以使用 crate `devforge-native` 中的适配器（`line_adapter`），它与程序中的一小段脚本通信，不需要自己实现协议。

## 语言的 SDK

带代码的插件可以让用户在「设置 → 工具链」中为每个项目选择 SDK。先依赖 `org.devlive.devforge.toolchains`，再贡献一个提供者：

```toml
[[extensions."org.devlive.devforge.toolchains.provider"]]
id = "toy"
impl = "sdk"
kind = "toy"
product = "Toy"
files = ["*.toy", "toy.toml"]
```

`files` 写明该 SDK 对应的项目文件：完整文件名，或星号加后缀。只有包含这些文件的项目才会询问它，其他语言的项目不会受到影响。请务必填写。

| 字段 | 作用 |
| --- | --- |
| `id` | 提供者的标识 |
| `impl` | 调用插件代码时使用的名称 |
| `kind` | SDK 的类型：`.devforge/toolchains.toml` 中的表名，也是运行配置类型中 `sdk` 填写的值 |
| `product` | 用户看到的名称，如 `Python` |
| `files` | 适用项目中的文件，状态栏也据此判断当前文件所用的 SDK |
| `downloads` | 官方和包管理器都不提供时才写 `false`，这时用户只能自己去找 |

每个提供者在「设置 → 工具链」中自动拥有自己的标签，名称取自 `product`，不需要在其他地方登记。

| 方法 | 参数 | 返回 |
| --- | --- | --- |
| `detect` | 无 | `{toolchains: [...]}`，本机已有的 SDK |
| `requirements` | `{project}` | `{requirements: [{kind, version, recommended?, source: {file, detail}}], own?}`：项目版本文件的要求；`own` 为没有选择时插件自己会使用的版本，用于状态栏 |
| `verify` | `{dir}` | `{toolchain}`，用户添加的文件夹 |
| `remoteOptions` | 无 | `{vendors: [{id, name}], versions: [{major, earlyAccess?, support?}]}`：下载窗口中可以选择的发行商和版本 |
| `listRemote` | `{version?, vendors?}` | `{packages: [{id, vendor, vendorName, version, arch, size?, system?}]}`：符合条件的安装包 |
| `resolve` | `{id}` | 压缩包返回 `{url, filename, checksum, checksumType?, size?}`，校验值单独发布时用 `checksumUrl` 代替 `checksum`；由包管理器安装时返回 `{run: {program, args, env}}` |

`toolchain` 的格式为 `{kind, vendor?, version, arch, home, source: {type: "detected", how}, executables: {名称: 路径}}`。压缩包必须有 SHA-256 或 SHA-512 校验值，下载主机要写在 `[permissions]` 的 `network` 中。下载或运行之前由 IDE 询问用户，并显示进度和日志；解压后会用 `verify` 确认。

使用 Rust 时，`devforge_native::sdk` 查找并识别程序，`devforge_native::wanted` 读取版本文件，`devforge_fetched::Releases` 和 `Managed` 回答与下载有关的三个方法：

```rust
fn call_extension(&self, cx: &Cx, implementation: &str, method: &str, args: Value) -> Result<Value> {
    match (implementation, method) {
        ("sdk", "detect") => Ok(sdk::answer("toy", &installed(), &describe)),
        ("sdk", "remoteOptions" | "listRemote" | "resolve") => {
            PACKAGES.answer(method, &args).unwrap_or(Ok(Value::Null))
        }
        // requirements, verify, and the methods of the run configuration type
        _ => Err(Error::new("plugin.extension.unsupported").with("method", method)),
    }
}
```

启动程序前，用 `bound` 和 `{project, kind}` 询问服务 `devforge:toolchains/registry@1.0.0`，得到项目使用的 SDK。用户的选择保存在项目的 `.devforge/toolchains.toml` 中。

## 完整示例

`plugins/samples/language-process` 是一个包含以上功能的小语言：它有自己的 SDK、启动前检查、程序旁的运行标记以及运行本身（不含着色）。制作自己的插件：

1. 创建带独立进程的插件，会生成 `plugin.toml`、`locales/en.json` 和 Rust 工程 `backend`：

   ```bash
   cargo run -p devforge-cli -- plugin new ./toy --id com.example.toy --runtime process
   ```

2. 在 `plugin.toml` 中声明语言具备的功能。每个 `impl` 是自己取的名称，调用插件代码时会传入它。
3. 在 `call_extension` 中按 `impl` 和方法名返回本页各表列出的内容。行号从 0 开始。
4. 用户看到的文字都写在 `locales/en.json` 中。错误用 `Error::new("toy.missing")` 表示，它的文字对应键 `error.toy.missing`。
5. 在 `backend` 中运行 `cargo build --release`，把程序复制到 `entry` 指定的位置，然后[打包试用](#试用)。

## 补全、跳转与问题

语言服务器可以一次带来其中的大部分功能。`command` 启动插件包中的服务器；使用 `impl` 时，由插件代码说明如何启动用户已安装的服务器：

```toml
[[extensions."org.devlive.devforge.platform.languageServer"]]
id = "toy"
languageId = "toy"
extensions = [".toy"]
impl = "server"
```

缺少服务器时一定要告诉用户。文件只有着色又不说明原因，看起来就像出了故障。不要让用户自己去找：先询问，再下载或安装。无法做到时，或者用户拒绝后，让 `launch` 返回一段自己的文字，并在设置改变后用 `language/start` 再次请求启动：

```json
{ "missing": "missing.server" }
```

DevForge 会在该项目的窗口里显示这段文字和打开插件设置的按钮。服务器启动后提示自动消失，用户关掉后也不会重复出现。加上 `"action": {"id": "download", "label": "<文字的键>"}` 会多一个按钮，点击后插件会收到事件 `platform.notice.action`，内容为 `{id: "missing-server:<服务器>", action}`。询问或下载期间返回 `{ "waiting": true }`。

一个项目可能包含多个工程，或者工程在子目录里。如果服务器只读取交给它的目录，就在 `launch` 的回答里加上 `folders`，写出各工程的绝对路径。`kotlin` 插件就是这样做的。

服务器用 `$/progress` 报告的工作会显示为项目的后台任务，它发出的消息就是日志。如果消息不是通过 `window/logMessage` 发出的，在 `logs` 中写明通知的名称。这期间跳转没有结果时，会提示项目还在读取，或者没能读完。

支持 `workspace.textDocumentContent` 的服务器可以直接显示依赖库里的文件。用 `shownAs` 指定显示时的后缀，才能正确着色，如 `{ ".class" = ".toy" }`。

用 Rust 编写时，`devforge_fetched::Servers` 已包含这些：询问、以可见任务下载、完成后启动，以及拒绝后的提示条。

SDK 也一样，由工具链插件的提供者提供下载：官方有安装包时用 `devforge_fetched::Releases`，由系统包管理器安装时用 `devforge_fetched::Managed`。两者都没有的语言插件通不过 `cargo xtask rules`。

服务器如果声明了 `documentSymbolProvider`，文件结构和面包屑也由它提供；插件自己的 `languageStructure` 返回了大纲时，以插件的为准。

没有服务器时，可由插件代码提供 `languageStructure`（着色、折叠、文件结构）、`languageService`（补全、跳转、悬停）和 `fileChecker`（打开或保存文件时由工具检查问题）。

补全项和文件结构条目的 `kind` 决定图标：`class`、`struct`、`interface`、`enum`、`record`、`annotation`、`typeParameter`、`method`、`function`、`constructor`、`field`、`property`、`variable`、`constant`、`enumMember`、`value`、`unit`、`operator`、`module`、`package`、`keyword`、`snippet`、`element`、`event`、`color`、`reference`、`file`、`folder`。图标来自用户选择的图标集，参见[开发图标插件](../plugin-icons/)。

`formatter` 收到 `{path, version, text}`，返回 `{text}`。项目规定了缩进时，参数中还有 `indentation`（`{tabs, size, tabWidth}`，只包含写明的项），应优先于插件自己的设置。Rust 中用 `Indentation::of(&args)` 读取。

如果要从自己的文件中读取这类规则，声明 `fileStyle`：

```toml
[[extensions."org.devlive.devforge.platform.fileStyle"]]
id = "toystyle"
impl = "style"
sources = [".toystyle"]
```

当 `sources` 中的文件位于某个文件的同级或上级目录时，会以 `{path}` 调用 `style`。返回规则写明的项，其余省略：`tabs`、`size`、`tabWidth`、`lineSeparator`（`lf`、`crLf`、`cr`）、`encoding`、`bom`、`trimTrailingWhitespace` 和 `finalNewline`。编辑器、格式化和保存都会遵循它。

## 新建文件与控制台链接

```toml
[[extensions."org.devlive.devforge.platform.fileTemplate"]]
id = "file"
text = "template.file"
extension = "toy"
body = "# $NAME$\n$END$"

[[extensions."org.devlive.devforge.platform.consoleFilter"]]
id = "trace"
pattern = '^\s*at (?<link>(?<file>[^\s:]+\.toy):(?<line>\d+))'
```

## 外部库

项目视图中的**外部库**列出项目用到的外部内容。从中打开的文件，以及跳转到声明时打开的库文件，都能在这里定位。带代码的插件负责说明它们的位置：

```toml
[[extensions."org.devlive.devforge.platform.projectLibraries"]]
id = "libraries"
impl = "libraries"
patterns = ["toy.lock", "**/toy.lock"]
```

代码响应 `libraries` 方法，返回文件夹或压缩包。`devforge_native::libraries::answer` 用 SDK 自带的库和各个依赖生成返回值；结果变化时（例如用户换了 SDK）调用 `Host::libraries_changed`。

## 一种语言应该具备的功能

- 每个测试和程序旁边都有运行标记，编辑器和项目视图的右键菜单中都有**运行**。
- 可以运行单个测试、整个文件的测试和整个文件夹的测试。
- 有测试结果树，并显示失败原因。
- 使用代码时：SDK 和依赖显示在**外部库**中。
- 使用代码时：启动前检查 SDK；有调试适配器时支持调试。

`plugins/samples/language-demo` 是只用清单实现的语言，`plugins/samples/language-process` 是带代码的小示例，`ruby` 插件包含补全和调试在内的全部功能。[扩展点参考](../extension-points/)列出了全部字段。

## 试用

```bash
cargo run -p devforge-cli -- plugin pack ./toy --output ./toy.dfp
```

在插件管理器中安装生成的 `.dfp` 文件，参见[管理插件](../plugins/)。每次发布修改都要提高 `plugin.toml` 中的 `version`：同一个插件有两份时，DevForge 使用较新的一份。提供给其他人使用的方法见[打包、签名与发布](../plugin-publishing/)。
