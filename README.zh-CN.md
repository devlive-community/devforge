# DevForge

[English](README.md) | 简体中文 | [文档](https://devforge.devlive.org)

DevForge 是一款跨平台 IDE，内核使用 Rust 构建，所有能力都以插件形式提供。Java 是第一个完整的语言生态；平台的设计目标是让任何语言都能获得同等深度的代码智能。

> **状态：早期开发中。** 可从源码构建桌面工作台和内置插件。文档介绍当前 Community 开发版提供的功能。

## 目标

- **一切皆插件。** 语言支持、构建工具、框架、版本控制，甚至 JDK 管理器，都是可以独立安装、更新、禁用和卸载的插件。Java Development Pack 等插件集合可以一步装好完整的开发环境。
- **安全、声明式的插件。** 插件在清单中声明贡献、依赖与权限，运行在 WebAssembly 沙箱或独立进程中，经过签名；只要能安全卸载，更新时就不需要重启。
- **深度代码智能。** 基于 Rust 构建的容错增量解析器、持久化索引与语义模型，支撑补全、导航、检查与重构。
- **开箱即用。** 缺少的 JDK、Maven 或 Gradle 可以按指定厂商和版本下载，并支持镜像，适用于受限网络环境。

## 下载

macOS（Apple 芯片和 Intel）、Windows 和 Linux 的安装包都在 [Releases 页面](https://github.com/devlive-community/devforge/releases)，校验值见其中的 `SHA256SUMS`。

安装包暂时没有 Apple 或 Microsoft 的证书签名。macOS 首次打开被拦下后，到“系统设置 › 隐私与安全性”里放行；Windows 提示时点“更多信息 › 仍要运行”。

## 版本

DevForge 只有一个下载包。未激活时就是免费的 Community 版；激活许可证（在线登录、许可证密钥或文件、离线激活）后，在同一个安装中解锁 Ultimate 功能。

| 版本 | 内容 | 许可证 |
|------|------|--------|
| Community | 平台、插件系统、Java、Maven、Gradle、测试、调试、Git、终端、工具链管理 | Apache-2.0（本仓库） |
| Ultimate | 框架支持（Spring、JPA、MyBatis）、数据库工具、HTTP Client、性能分析等 | 商业许可，激活后使用 |

从本仓库构建得到的是只包含 Community 功能的开发构建。

## 从源码构建

环境要求：Rust（`rust-toolchain.toml` 中固定的 stable 工具链）、Node.js 22+、pnpm 10。Linux 上运行桌面应用还需要 WebKitGTK 开发库（Debian、Ubuntu 上为 `libwebkit2gtk-4.1-dev libxdo-dev libssl-dev librsvg2-dev`）。

```bash
pnpm install
pnpm desktop               # 运行桌面应用，前端热重载
cargo xtask check          # 每次提交都必须通过的完整检查
cargo run -p devforge-cli -- version
```

`cargo xtask check` 依次运行约定扫描、rustfmt、clippy、测试和依赖策略检查（已安装 `cargo-deny` 时）；安装前端依赖后，还会运行前端检查。

## 参与贡献

- 每个提交只包含一个逻辑变更，使用英文 [Conventional Commits](https://www.conventionalcommits.org/) 格式。
- 每个提交都必须能单独通过 `cargo xtask check`。
- Rust 测试放在被测代码旁边独立的 `*_test.rs` 文件中。
- 功能分支从默认分支 `dev` 切出。

## 许可证

Community 版本基于 [Apache License 2.0](LICENSE) 发布。
