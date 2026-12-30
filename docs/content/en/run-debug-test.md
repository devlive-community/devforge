## Create a run configuration

Use the run selector in the title bar to open the configuration window. Available configuration types depend on enabled plugins. Examples include a command line, a Java main class, an executable JAR, a Maven goal, and a JUnit test.

Configurations live in `.devforge/run/`, one TOML file per configuration. You can share these files with the project. Review environment variables and machine-specific paths before committing a configuration.

In a `package.json`, click the mark beside a script to run it. DevForge uses the package manager that `package.json` or the nearest lock file names (npm, pnpm, Yarn, or Bun), and npm otherwise. **Run Current File** runs a JavaScript or TypeScript file with Node.js; TypeScript files need Node.js 22.18 or later.

## Run from the project view

Right-click a file in the project view to run or debug what it has: its programs, such as a class with a `main` method, a Spring Boot application, or a script, and its tests as a whole. Where coverage is available, **Run … with Coverage** is there too. A file with several programs has a submenu for each.

Right-click a folder to run the tests in it and in the folders below. This works for Java and Kotlin (the package that the tests share, or the whole module), Python, JavaScript and TypeScript, Go, Rust, PHP, Ruby, Lua, C# (one test project), and C and C++ (one CMake project). A folder without tests, or with tests of several Java modules, has no such item.

Before anything starts, or is built first, DevForge checks that there is an SDK to run with. When there is none, a dialog says what is missing, and **Choose an SDK…** opens the settings where you add or choose one. A configuration that runs on another target uses what is there and is not checked.

## Have configurations work together

Under **Run first**, choose other configurations: they run to their end, in order, before this one starts, such as
generating code before a server starts. When one of them fails, this configuration does not start; stopping it also
stops the one that runs first. Choose only programs that end by themselves.

To start several programs together, such as a server and its web page, add a configuration of the type **Group** and
check them. Stop in the title bar stops the whole group. When a group is debugged, configurations that cannot be
debugged just run.

**Environment files** takes variables from files such as `.env`: choose one of those found in the project, or browse
with the folder button. Later files win over earlier ones, and variables set in the configuration itself win over all
files. A file has one `NAME=value` per line, with quotes and `${NAME}` if you need them. Keep files with passwords out
of Git.

## Run somewhere else

Plugins can add run targets: other places than this computer to run and debug a configuration in. The Run Targets plugin of DevForge Ultimate adds Docker containers, other computers over SSH, and, on Windows, Linux distributions in WSL.

Choose the target under **Runs on** in the configuration window. **Targets…** opens the window to add, test, and remove targets. They are kept in `.devforge/targets.toml`, which you can share with the project.

DevForge builds the project on this computer first, then runs it on the target. The target needs what runs the program, such as a Java runtime. For SSH, sign-in has to work with a key and without questions. Coverage can only be measured on this computer.

## Open a project on another computer

The Remote Development plugin of DevForge Ultimate opens projects that stay on another computer. Editing happens in a window here; code analysis, Git, terminals, builds, and debugging run there, with the tools installed there.

Open the Remote Projects tool window, choose **Add…**, and name the host (`user@host` or a name from your SSH configuration) and the project folder. **Open** shows the project in a window of its own, with the host beside its name. The first time, DevForge copies its server to `~/.devforge/server` on that computer.

- The other computer runs Linux or macOS. Sign-in has to work with a key and without questions, and the host must already be known to `ssh`.
- When the connection is lost, the window offers to reconnect. Programs started from it end with the connection.
- Passwords and tokens entered in the window are not kept after it closes.
- For networks without GitHub, set the folder with the server packages in the plugin’s settings.

## Read the run console

Use the title bar to run or stop a configuration. The Run tool window shows standard output and standard error. It also accepts input where the running process supports it. Each execution has its own state.

## Read log files

Install **Log Viewer** from the marketplace to read log files, however large. Right-click a file in the project or its tab and choose **Open in Log Viewer**, or open the **Logs** window at the bottom and choose any file on this computer.

Warnings and errors are colored. Choose the least level to show, or type a text or a regular expression to see only the lines that contain it; the stack trace below an error stays with it. The line at the top stays in place when you change the filter. While **Follow** is on, the window keeps to the end as the program writes; scroll up to stop there. A log that is rotated is read again from its beginning. Click a file, a stack frame of your project’s code, or a web address to open it.

The last line appears once it is complete. Only the first 4,000 bytes of a line are shown and searched.

## Run project scripts

The Project Scripts plugin, from the marketplace, lists the targets of makefiles, the recipes of justfiles, and the scripts of `package.json` files in the **Scripts** window. Double-click one to run it, or select it and press Enter. A recipe that needs arguments asks for them first. The marks beside the lines of these files run them too.

Running targets and recipes needs `make` or `just` on the `PATH`. The scripts of `package.json` files run with the JavaScript plugin. Makefiles are always indented with tabs, whatever your editor settings say.

## Read stack traces and threads

Files of the project named in the output are links. To follow a stack trace, a thread dump, or a log from somewhere else, choose **Run › Show Pasted Output…** and paste it.

While a Java program runs, the layers button beside its output shows what its threads do at that moment. Threads that wait for each other for good are listed first, in red. This needs a JDK on this computer and does not work for programs on a run target.

## Debug with breakpoints

Set a breakpoint beside the line numbers in the editor. A configuration with an available debugger offers a debug action in the title bar. The Debug tool window supports threads, stack frames, variables, continue, pause, stepping, and expression evaluation.

Java debugging uses a debug adapter and the Java language service. Its first run may need access to download resources. Check background tasks and the Debug tool window if preparation fails.

To stop when a field changes, point at the field of an object under Variables and click the eye. Watched fields are listed under Breakpoints and last until the program ends. A breakpoint on the line that declares a Java method stops whenever the method starts.

JavaScript and TypeScript files run by Node.js can be debugged too, with conditional breakpoints and source maps. This needs Node.js 22 or later and downloads nothing. Scripts of a `package.json` cannot be debugged yet; debug the file they run instead.

## Run and rerun JUnit tests

A JUnit configuration can run tests by class, method, package, or module. The run console presents a test tree. Open a test’s source, rerun a selection, or rerun failed tests.

Choose a test to see how it ended in earlier runs, whichever configuration ran it: one bar for each of the last 30 runs, colored by result and as high as the run took long, with how often it failed and its usual time. A test that passes and fails by turns, whose result changed at least twice in its last 10 runs, is marked in the tree. Skipped and unfinished runs do not count.

JUnit Platform supports JUnit 5 and 6, and can run JUnit 4 tests through the project’s Vintage engine.

## Run JMH benchmarks

Click the mark beside a class or a method with `@Benchmark` to run it with JMH. The project needs `jmh-core` as a dependency and `jmh-generator-annprocess` as an annotation processor of its build.

The **Benchmarks** window shows what each run measured, its error, and how it changed since the last run that measured the same. A change smaller than the two errors together is marked as within the error. Select a benchmark to open its source. The last 50 runs of a project are kept on this computer.

JMH takes several minutes for each benchmark unless its annotations say otherwise. Choose **Quick, rough run** in the configuration for a first impression, or give your own JMH arguments there. Debugging runs the benchmark without a separate JVM, so do not trust what it measures then.

## Run JavaScript tests

In a test file, click the mark beside a test or a suite to run or debug it. **Run Current File** runs the whole file. DevForge uses the runner that the file imports, then Vitest or Jest if the project has it installed, and the runner built into Node.js otherwise. The results appear in the same test tree as JUnit’s.

Tests of the Node.js runner are debugged one file at a time.

## Run, test, and debug Kotlin

Click the mark beside a `main` function or a test in a `.kt` file to run or debug it. This works in Maven and Gradle projects; the project’s own build compiles the code first. Tests need the JUnit Platform and appear in the same test tree as Java’s.

Without Maven or Gradle, a single file with a `main` function is compiled and run by the Kotlin compiler. Download one under **Settings → Toolchains → Kotlin** if there is none. Such a file cannot be debugged.

The Kotlin plugin brings its own debugger, which needs a JDK 17 or later on this computer and downloads nothing. It stops in lambdas and inlined functions, steps over inlined library code, and shows variables by the names they have in the code. Conditions, watches, and log messages can use names, properties, calls of members, indexes, arithmetic, and comparisons, but not lambdas, extension functions, or constructors. It does not debug coroutines specially, and it cannot replace changed classes in a running program.

## Run, test, and debug Python

Click the mark beside `if __name__ == "__main__":` to run or debug a file, or beside a test class or function to run its tests. DevForge uses pytest if the interpreter has it, and `unittest` otherwise. Debugging uses the `debugpy` of the interpreter; if it has none, DevForge downloads it from the Python package index.

## Run, test, and debug Go

Click the mark beside `func main()` of a main package, or beside a test, fuzz test, example, or benchmark. Tests run with `go test`, and subtests appear below their test. A package that does not compile is shown as a failed test with what the compiler said.

Debugging needs Delve. If `dlv` is not installed, a notice offers to install it with `go install`. Delve debugs the tests of one package at a time. On macOS the system may ask for your password before the first program is debugged; until you answer, the program does not start.

## PHP

Click the mark beside the first statement of a script to run it, or beside a test class or method to run it with PHPUnit. DevForge uses `vendor/bin/phpunit` of the project, or the one on the `PATH`. A **PHP development server** configuration serves a folder with the server PHP brings.

Scripts, the development server, and tests are debugged with [Xdebug](https://xdebug.org) 3, an extension that has to be built for your version of PHP, so DevForge does not download it. Install it with `pecl install xdebug`, or on Debian and Ubuntu with `apt install php-xdebug`; on Windows, choose the file you downloaded in **Settings → PHP → Xdebug**. Its settings in `php.ini` need no change: DevForge turns it on only for what you debug. Each request to the server is a thread of its own. Breakpoints can have a condition or write a message. A script that is running cannot be paused, and takes up changed breakpoints when it stops next.

## C# and .NET

Click the mark beside `Main` or the first top-level statement to run the project of the file with `dotnet run`. Marks beside test classes and methods run xUnit, NUnit, and MSTest tests with `dotnet test`; the tree is filled in when the run is over. Run needs a `.csproj` in the folder of the file or above it.

Debugging uses [netcoredbg](https://github.com/Samsung/netcoredbg): the one on the `PATH` or in **Settings → C# → Debugger**, or one that DevForge downloads once you agree. A program is built with `dotnet build` and debugged with the arguments and variables of its first launch profile; this needs the .NET SDK 8 or later. A debugged program cannot read from the console, and its exit code is always shown as 0. The tests of one project can be debugged at a time.

## Ruby and Lua

Click the mark beside the first statement of a file to run it. Marks beside tests run Minitest, test-unit, and RSpec tests of Ruby, and [busted](https://lunarmodules.github.io/busted/) tests of Lua. DevForge tells the framework of a Ruby test by its file; you can choose one in the configuration. When there is a `Gemfile`, Ruby runs with Bundler unless you select **Without Bundler**. busted is taken from `lua_modules` of the project, the `PATH`, or where LuaRocks installs it for you.

The same marks debug a program or its tests. Both plugins bring their own debugger, which needs nothing installed or downloaded, with conditions, log messages, stepping, and changing variables. Ruby 2.6 or later can also stop at every raised exception; steps skip gems and Ruby’s own files. Lua 5.1 to 5.4 and LuaJIT work; LuaJIT compiles nothing while it is debugged. A Lua program that waits, such as in `os.execute`, pauses only when it goes on. A Ruby or Lua program that the debugged one starts is not debugged.

## Rust

Click the mark beside `fn main()` or a test. Programs run with `cargo run`, tests with `cargo test`.

## C and C++

Click the mark beside `main`. If a `CMakeLists.txt` builds the file, DevForge configures and builds that target in the `build` folder and runs it; otherwise it compiles the single file. Tests registered with CTest run from the marks beside `TEST`, `TEST_F`, and `TEST_CASE`.

Debugging Rust, C, and C++ needs `lldb-dap`, which comes with Xcode and LLVM. One test is debugged at a time. If macOS does not let programs be debugged, run `sudo DevToolsSecurity -enable` once in a terminal.

## Open a program’s address

When a program such as a Spring Boot application writes the address it listens on, a globe button beside its output opens that address in the browser. With the Spring Boot plugin, the marks beside an application's class run it as a Spring Boot application.

## Jupyter notebooks

With the **Jupyter Notebook** plugin, an `.ipynb` file opens as its cells. **Text**, above them, shows the file itself; the kernel goes on running meanwhile.

- **Run**: ⌘/Ctrl+Enter runs the cell you are in, Shift+Enter also goes on to the next. The toolbar runs all cells, interrupts, restarts and shuts the kernel down.
- **Kernel**: chosen at the top right. Without a choice, a notebook runs in the Python of the project, then in the first on this computer that has `ipykernel`. When the one you choose has none, a button installs it. Kernels of other languages that Jupyter knows are listed too.
- **Output**: text, errors, pictures, tables and Markdown are shown below the cell, and `input()` asks there. Scripts in an output are not run, so interactive charts show their plain form.
- **Mistakes**: syntax errors, and names no cell defines, are marked in Python cells before you run them. **Problems** in the toolbar goes from one to the next.
- **Definitions**: F12, or ⌘/Ctrl+click, goes to where a name is defined: in another cell, a file of the project or a library.
- **Variables**: the toolbar opens a list of what the kernel holds, with types, sizes and values, renewed after each run. Python kernels only.
- **Export**: as a script, or as Markdown with the outputs and pictures in it.
- **File**: cells you did not change keep their exact text, so a change stays small in version control. **Edit → Undo** also undoes adding, moving and running cells.

The kernel ends when you close the notebook; cells that are still running finish first.
