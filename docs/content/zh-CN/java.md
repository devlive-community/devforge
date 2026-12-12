## 安装 Java 开发插件包

在首次技术栈选择，或稍后在插件页，选择 [Java 开发插件包](../../plugins/pack-java/)。包的安装计划汇集 [Java](../../plugins/java/)（自研解析器提供的语法着色、语法错误、代码折叠、括号匹配、文件结构、面包屑和扩选）、JVM、Java 辅助进程、构件索引、Maven、Gradle、Java 调试和 JUnit 测试。基于 JDT LS 的 Java 语言服务是带有过渡标记的可选成员。若选择调试能力，安装计划仍会检查它需要的语言服务依赖。

安装完成后在「设置 → 工具链」中检测现有 JDK，或下载并设置默认版本。

## Maven 项目

打开包含 `pom.xml` 的目录。DevForge 先从 POM 读取可用的项目结构，再在后台解析有效模型与传递依赖。保存 POM 后会重新导入相应项目。

右侧 Maven 工具窗口展示模块、生命周期、插件、依赖和 Profile，也可重载或切换离线模式。可运行阶段及插件目标，也能保存 Maven 目标运行配置。

## Gradle 项目

Gradle 插件识别 `settings.gradle`、`settings.gradle.kts`、`build.gradle` 和 `build.gradle.kts`。导入通过 Java 辅助进程中的 Gradle Tooling API 在后台完成，优先使用项目的 Gradle Wrapper。构建文件变化时会安排重新导入。

工具链应包含能运行项目 Gradle 版本的 JDK。匹配失败时，任务会提示所需范围。

## 语言服务和依赖源码

启用 Java 语言服务后，首次打开 Java 文件可能需要下载 JDT LS 并准备 Java 运行时。它提供补全、悬停、定义跳转和诊断。Maven 工具窗口可请求依赖的源码包，构件索引插件用于查找本地缓存或按需下载。

接着阅读[运行、调试与测试](../run-debug-test/)。
