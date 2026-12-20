## 构建包

`.dfp` 包是一个 zip 文件，根目录是清单，另有入口（`plugin.wasm` 或进程可执行文件）、`locales/`、`ui/` 以及插件读取的其他文件。先构建代码，把入口复制到 `plugin.toml` 旁边，再打包：

```bash
cargo build --release --target wasm32-wasip2          # a WebAssembly plugin
cp target/wasm32-wasip2/release/hello.wasm plugin.wasm
devforge-cli plugin pack . --output hello-1.0.0.dfp
```

`plugin pack` 会校验清单、检查清单引用的每个文件都存在，并排除进程插件顶层的 `backend/` 源码目录。

## 签名

签名让用户知道包由谁制作、此后没有被改动。只需创建一次密钥，并让私钥远离你的代码仓库：

```bash
devforge-cli plugin keygen ~/.devforge-keys/example
devforge-cli plugin sign hello-1.0.0.dfp --key ~/.devforge-keys/example
```

`keygen` 会写出 `example`（私钥）和 `example.pub`（公钥）。仓库可以用 `--marketplace` 加上自己的副署签名。安装前 DevForge 会显示包的可信程度：未签名、自签名、可信作者签名或市场副署。

## 校验

```bash
devforge-cli plugin verify hello-1.0.0.dfp --trust-author <public key in hex> --require trusted-author
```

`verify` 检查清单、文件和每个签名，并输出包达到的可信级别。脚本和 CI 中可加 `--json`。

## 在 DevForge 中试用

打开 **文件 › 插件…**，选择 **从磁盘安装…** 并选中包。DevForge 会在安装前显示插件的权限、依赖和签名。`dynamic = "auto"` 的插件会立即加载，其他插件会请求重启。

## 插件仓库

DevForge 从插件仓库安装和更新插件。仓库是一个文件夹或 `https://` 地址，存放 The Update Framework（TUF）格式的签名元数据，每个包放在其插件 id 下。元数据会过期并由不同的密钥签名，因此过期、被回滚或被篡改的仓库都会被拒绝。

用户在 **设置 › 插件市场** 中添加仓库：名称、地址以及信任它所用的 `root.json`；企业可以借此镜像其批准的插件。仓库还可以吊销某个版本，已安装的该版本会被停用。

## 发布之前

- 在 CI 中对每个包运行 `devforge-cli plugin verify`。
- 只申请插件实际用到的权限；用户在安装前会看到它们。
- 在 `locales/en.json` 中提供英文消息，其他语言交给语言包。
- 在 `[compatibility]` 中写明平台版本范围，测试过新版本后再放宽。
