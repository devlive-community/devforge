## Create a run configuration

Use the run selector in the title bar to open the configuration window. Available configuration types depend on enabled plugins. Examples include a command line, a Java main class, an executable JAR, a Maven goal, and a JUnit test.

Configurations live in `.devforge/run/`, one TOML file per configuration. You can share these files with the project. Review environment variables and machine-specific paths before committing a configuration.

In a `package.json`, click the mark beside a script to run it. DevForge uses the package manager that `package.json` or the nearest lock file names (npm, pnpm, Yarn, or Bun), and npm otherwise. **Run Current File** runs a JavaScript or TypeScript file with Node.js; TypeScript files need Node.js 22.18 or later. Debugging JavaScript is not supported yet.

## Read the run console

Use the title bar to run or stop a configuration. The Run tool window shows standard output and standard error. It also accepts input where the running process supports it. Each execution has its own state.

## Debug with breakpoints

Set a breakpoint beside the line numbers in the editor. A configuration with an available debugger offers a debug action in the title bar. The Debug tool window supports threads, stack frames, variables, continue, pause, stepping, and expression evaluation.

Java debugging uses a debug adapter and the Java language service. Its first run may need access to download resources. Check background tasks and the Debug tool window if preparation fails.

## Run and rerun JUnit tests

A JUnit configuration can run tests by class, method, package, or module. The run console presents a test tree. Open a test’s source, rerun a selection, or rerun failed tests.

JUnit Platform supports JUnit 5 and 6, and can run JUnit 4 tests through the project’s Vintage engine.

When a program such as a Spring Boot application writes the address it listens on, a globe button beside its output opens that address in the browser. With the Spring Boot plugin, the marks beside an application's class run it as a Spring Boot application.
