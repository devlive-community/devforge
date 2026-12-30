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

## 耗时操作与提问

凡是可能超过片刻的操作，都作为后台任务运行：属于某个项目的用进程 SDK 的 `start_project_task`，这样只在该项目的窗口中显示；其他的用 `start_task`。任务不能默默运行。用户会在标题下方看到最新一行日志，点击**显示详情**可以看到全部。

| 调用 | 作用 |
| --- | --- |
| `task.progress(fraction, step)` | 进度（0 到 1）和当前步骤。步骤是插件消息的键，每个新步骤也会写入日志 |
| `task.log(level, text)` | 原样写入一行，例如工具的输出 |
| `task.say(text, params)` | 用用户的语言写入一行：插件消息的键及其参数 |
| `task.run(command, started)` | 运行一个程序，并在运行过程中把命令行和全部输出写入日志。`started` 会得到这个程序，取消任务时用它结束程序 |
| `host.task_note(event)` | 把其他插件的服务就你的调用发来的说明显示在你的任务中。收到 `SERVICE_NOTE` 事件时调用。JVM 桥接插件就是这样告知它在等待什么 |

下载时把任务的键填在 `task` 中，平台就会记录正在询问用户什么、下载地址、大小和进度。

提示条只出现在与问题有关的地方：`host.notice(window, …)` 显示在一个窗口，`host.notice_project(project, …)` 显示在某个项目的窗口。`host.notice_everywhere(…)` 只用于与所有项目都有关的事。其他语言的项目不应被问到你的语言。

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
