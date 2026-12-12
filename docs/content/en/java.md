## Install the Java Development Pack

Choose the [Java Development Pack](../../plugins/pack-java/) during first-run setup or later in Plugins settings. Its install plan collects [Java](../../plugins/java/) (syntax highlighting, syntax errors, code folding, bracket matching, the file structure, breadcrumbs, and expanding selections from DevForge's own parser), the JVM, Java sidecar, artifact index, Maven, Gradle, Java debugging, and JUnit testing. Java language support through JDT LS is marked as an optional transitional member. When debugging is selected, the install plan still checks its language-service dependency.

Then open Settings → Toolchains to detect an existing JDK or download and select a default version.

## Maven projects

Open a directory containing a `pom.xml`. DevForge first reads the available project structure from the POM and resolves the effective model and transitive dependencies in the background. Saving a POM schedules another import where applicable.

The Maven tool window shows modules, lifecycle phases, plugins, dependencies, and profiles. It can reload the project and switch offline mode. Run a phase or plugin goal from the window, or save a Maven goal run configuration.

## Gradle projects

Gradle detects `settings.gradle`, `settings.gradle.kts`, `build.gradle`, and `build.gradle.kts`. The Java sidecar uses the Gradle Tooling API to import the build in the background and prefers the project’s Gradle Wrapper. Changes to build files schedule another import.

Install a JDK compatible with the project’s Gradle version. If DevForge cannot find one, its task reports the required range.

## Language service and dependency sources

After enabling Java language support, opening the first Java file may download JDT LS and prepare a Java runtime. Once available, it provides completion, hover information, definitions, and diagnostics. Use the Maven tool window to request available dependency sources. The artifact index can look in local repositories or download source JARs on demand.

## Format Java code

Choose **Edit > Reformat Code** (`Cmd/Ctrl+Alt+L` by default) to format the current Java file. The Java plugin indents blocks, puts each member and statement on its own line, spaces operators and commas, and wraps argument lists, operator chains, long values and declaration headers that do not fit the line. Comments stay where they were, and empty lines are kept up to a limit. The code style is in the Java plugin’s settings: indent, continuation indent, tabs, line width and the empty lines to keep. Formatting changes only whitespace; a file with syntax errors is left as it is. Undo reverts the whole formatting in one step.

Continue with [Run, debug, and test](../run-debug-test/).
