## 桌面与核心

桌面壳由 Tauri 托管，React 前端负责工作台和编辑界面。前端经 DevForge 协议与 Rust 核心通信。核心管理项目和工作区模型、虚拟文件系统、文档、命令、设置和后台任务。

项目导入器和语言服务由插件贡献。构建工具可发布模块和依赖模型，语言服务可以基于相同工作区提供编辑能力。

## 插件宿主

运行时负责装载清单、解析依赖、检查兼容范围和分发贡献。独立进程插件和 WebAssembly 插件通过宿主接口访问授予的能力。UI 模块随所属插件打包，由工作台展示。

随应用分发的插件从[桌面打包清单](https://github.com/devlive-community/devforge/blob/dev/crates/app/devforge-desktop/bundled-plugins.toml)读取。本站的 [插件目录](../../plugins/)与该清单使用同一数据来源。

## 贡献与验证

从仓库的 `dev` 分支开始，按单个逻辑变更组织提交。安装依赖后在仓库根目录运行 `cargo xtask check`，核对格式、Clippy、Rust 测试、协议以及前端类型和构建。

文档位于 `docs/`，使用 Next.js 静态导出。通过 `pnpm --filter @devforge/docs dev` 本地预览，通过 `pnpm --filter @devforge/docs build` 构建并检查输出链接。
