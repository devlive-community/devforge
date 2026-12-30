## 管理工具链

打开「设置 → 工具链」。页面按工具类型分组：JDK、Maven、Gradle，以及 Python、Go、Node.js、Rust、Kotlin、PHP、Ruby、Lua、.NET 和 C/C++ 的 SDK。可以检测本机已有的安装，用**添加文件夹…**添加，也可以点击**下载…**选择版本。JDK 下载还支持选择厂商。

不同类型的来源：

| 类型 | 来源 |
| --- | --- |
| JDK、Maven、Gradle、Go、Node.js、.NET、Rust、Kotlin | 官方安装包，校验后解压到用户主目录下的 `.devforge/toolchains` |
| Python | python-build-standalone 的安装包，安装方式相同 |
| PHP、Ruby、Lua、C/C++ | 系统的包管理器：Homebrew、winget，或 apt、dnf、pacman |

包管理器会安装到整个系统，可能会一并安装或更新它依赖的其他软件包，对话框会在开始前说明。没有包管理器时，macOS 请先安装 Homebrew；Windows 的 winget 随“应用安装程序”提供。

每种工具可设置一个默认版本。项目有显式要求时，DevForge 会按项目要求选择匹配的版本。每种工具顶部的**当前项目使用**可以为窗口中的项目单独指定版本，优先于项目文件的要求；运行、测试、构建和语言服务都会使用它。移除工具链条目只会取消记录，不会删除安装目录。

## 在状态栏查看和切换 SDK

状态栏显示当前项目为正在编辑的文件所用语言选用的 SDK，例如 `Python 3.12`。鼠标停留时说明为什么使用它：为当前项目指定、符合项目要求、自动找到，或默认版本。点击即可换成其他版本：选择只对当前项目有效，保存在 `.devforge/toolchains.toml` 中。**自动选择**会取消指定，**管理 SDK…**会打开设置中该语言的部分。显示“JDK 自动”表示项目没有指定版本。

## 项目使用哪个 SDK

除 JDK、Maven、Gradle 外，还可以检测 Python、Go、Node.js、Rust、PHP、Ruby、Lua、.NET 和 C/C++ 的 SDK，或用**添加文件夹…**手动添加。对这些语言，DevForge 按以下顺序取第一个：

1. Python 运行配置中指定的解释器；
2. **当前项目使用**中选择的版本；
3. 该语言自己的设置页中填写的程序；
4. 对 Python，项目中的虚拟环境；
5. 该类型的默认项；
6. `PATH` 中的程序。

检测也会查找 pyenv、conda、uv、nvm、fnm、Volta、n、asdf、mise、goenv、rustup 等版本管理器保存的版本。选择变化后，已打开项目的语言服务会随之切换；用其他编译器配置过的 CMake 构建目录会重新配置。

页面会直接打开项目所用的语言；如果还没有该语言的 SDK 记录，会自动查找。**检测**只查找当前显示的类型。项目里有哪种语言的文件，才会处理哪种语言的 SDK。

选择保存在项目的 `.devforge/toolchains.toml` 中。你也可以自己编写并提交这个文件；修改选择时，文件的其他内容保持不变：

```toml
[python]
version = "3.12"

[jdk]
version = "21"
vendor = "temurin"    # 仅在有多个厂商时需要
```

没有选择时，如果项目默认会用到的 SDK 不符合要求，则按项目的版本文件选择：

| 语言 | 文件 |
| --- | --- |
| Java | `.java-version`、`.sdkmanrc` 和构建文件 |
| Python | `.python-version`、`pyproject.toml`、`setup.cfg`；项目有虚拟环境时不读取 |
| Node.js | `.nvmrc`、`.node-version`、`package.json`（`volta`、`engines`） |
| Go | `.go-version`、`go.work`、`go.mod`；Go 1.21 及以上会自行获取模块要求的版本 |
| Rust | `Cargo.toml`（`rust-version`）；`rust-toolchain.toml` 由 rustup 处理 |
| Ruby | `Gemfile`、`.ruby-version` |
| PHP | `.php-version`、`composer.json` |
| Lua | `.lua-version` |
| .NET | `global.json` |

除 Java、Rust 和 .NET 外，还会读取 `.tool-versions` 和 `mise.toml`。只读取项目根目录中的文件。本机没有符合要求的 SDK 时，会提示需要的版本。

## 查找下载和导入进度

工具链安装经过查找下载、下载、解包与校验，任务面板会显示当前步骤。某些 Java 服务也会单独准备自己的运行时。选择好项目 JDK 后，项目仍可能需要等待后台依赖解析或语言服务启动。

## 配置网络连接

在「设置 → 网络」中可使用环境代理或手动代理，也可以设置代理例外、额外 CA、预设和自定义镜像，以及下载限速。连接检查可以用来确认当前配置是否生效。

工具链和插件资源有各自的来源和校验信息。对 JDK、Maven 或 Gradle 的疑问，优先打开失败任务查看对应资源及提示。

参见 [Toolchains](../../plugins/toolchains/) 和 [Java 与构建工具](../java/)。
