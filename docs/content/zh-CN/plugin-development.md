## 创建最小插件

DevForge 命令行可以创建和打包插件。先在仓库根目录运行下面的命令，目标目录应不存在。

```bash
cargo run -p devforge-cli -- plugin new ./hello-devforge --id com.example.hello
cargo run -p devforge-cli -- plugin pack ./hello-devforge --output ./hello-devforge.dfp
cargo run -p devforge-cli -- plugin verify ./hello-devforge.dfp
```

生成的目录包括 `plugin.toml` 和 `locales/en.json`。最小模板只提供清单。要实现功能，按所需扩展点继续填写贡献，或用 `--runtime wasm`、`--runtime process` 创建相应入口配置。

## 声明贡献与权限

清单描述插件 ID、版本、平台兼容范围、依赖关系和扩展贡献。菜单动作、设置页、工具窗口、语法、语言服务、项目导入和运行类型都通过声明式贡献接入。插件需要额外权限时，在清单中明确声明。

DevForge 支持独立进程和 WebAssembly 插件。进程 SDK 和 WIT 接口分别提供相应的宿主能力；内置和第三方扩展均走平台公开的路由与贡献接口。

## 添加界面与文本

工具窗口可以使用声明式视图、插件 UI 模块或沙箱 WebView。用户可见文本通过插件的英文消息文件声明，额外语言由语言包添加。

## 打包与检查

使用 `plugin pack` 生成 `.dfp`。对外分发时可使用 `plugin keygen`、`plugin sign` 和 `plugin verify` 管理签名和检查包内容。签名私钥应单独保管。安装步骤见[管理插件](../plugins/)。

## 继续阅读

- [语言插件](../plugin-language/)：一种语言的着色、运行、测试、调试和补全。
- [主题插件](../plugin-themes/)、[图标插件](../plugin-icons/)和[快捷键插件](../plugin-keymaps/)。
- [清单参考](../plugin-manifest/)：`plugin.toml` 的每个表与字段。
- [界面、设置与消息](../plugin-ui/)：动作、设置页、工具窗口、首次运行向导步骤与主题。
- [打包、签名与发布](../plugin-publishing/)：签名、校验与插件仓库。
- 由源码生成的[扩展点参考](../extension-points/)与 [API 参考](../api-reference/)。
- 仓库中的[示例插件](https://github.com/devlive-community/devforge/tree/dev/plugins/samples)。
