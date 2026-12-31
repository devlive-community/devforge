## 安装构建工具

准备 Rust stable（仓库通过 `rust-toolchain.toml` 声明工具链和 WASM 目标）、Node.js 22+、pnpm 10 和 JDK 21 或更新版本。JDK 用于构建随桌面应用打包的 Java 辅助 JAR。

在 Debian 或 Ubuntu 上，还需要桌面 WebView 的系统库。

```bash
sudo apt-get install libwebkit2gtk-4.1-dev libxdo-dev libssl-dev librsvg2-dev
```

## 从源码启动

```bash
git clone https://github.com/devlive-community/devforge.git
cd devforge
pnpm install --frozen-lockfile
pnpm desktop
```

`pnpm desktop` 启动桌面开发环境。启动命令会先构建和组装内置插件，再启动带热重载的前端。

要生成本机平台的桌面包，运行 `pnpm desktop:build`。构建产物属于 Community 开发版本。文档以当前公开源码中的功能为准。

## 打开一个项目

1. 从欢迎页选择「打开」并选中已有目录。DevForge 为该项目打开独立窗口。
2. 在项目视图打开文件。项目目录下方的**外部库**包含 SDK 和各个依赖；点标题栏的**选中打开的文件**，可以在其中找到当前打开的库文件。可以拖动分隔条调整工作区，或打开内置终端运行项目命令。
3. 对于 Java 项目，首启技术栈选择可安装 Java 开发插件包。也可以稍后在设置的插件页管理它。
4. 在工具链设置里检测本机 JDK，或下载项目需要的版本，再查看构建系统的导入结果。

接着阅读[工作台指南](../workbench/)或[Java 开发](../java/)。

## 核对当前构建

```bash
cargo run -p devforge-cli -- version
cargo xtask check
```

检查命令会扫描仓库约定，运行 Rust 格式检查、Clippy、测试与协议绑定检查。安装前端依赖后也会检查前端类型并构建。
