## Install the Java Development Pack

Choose the [Java Development Pack](../../plugins/pack-java/) during first-run setup or later in Plugins settings. Its install plan collects [Java](../../plugins/java/) (syntax highlighting, syntax errors, code folding, bracket matching, the file structure, breadcrumbs, and expanding selections from DevForge's own parser), the JVM, Java sidecar, artifact index, Maven, Gradle, Java debugging, and JUnit testing. Java language support through JDT LS is marked as an optional transitional member. When debugging is selected, the install plan still checks its language-service dependency.

Then open Settings → Toolchains to detect an existing JDK or download and select a default version.

## Maven projects

Open a directory containing a `pom.xml`. DevForge first reads the available project structure from the POM and resolves the effective model and transitive dependencies in the background. Saving a POM schedules another import where applicable.

The Maven tool window shows modules, lifecycle phases, plugins, dependencies, and profiles. It can reload the project and switch offline mode. Run a phase or plugin goal from the window, or save a Maven goal run configuration.

## Gradle projects

Gradle detects `settings.gradle`, `settings.gradle.kts`, `build.gradle`, and `build.gradle.kts`. The Java sidecar uses the Gradle Tooling API to import the build in the background and prefers the project’s Gradle Wrapper. Changes to build files schedule another import.

Gradle runs on the project’s JDK when its version can, otherwise on the newest compatible JDK installed on this machine or added in Settings → Toolchains. A build that sets `org.gradle.java.home` in its `gradle.properties` runs on that JDK. When a build has no Gradle to run it, no compatible JDK, or an `org.gradle.java.home` that is missing or too old or new for its Gradle, the project keeps its last model and a notice above the editor explains the problem and the JDK versions that work. **Choose a JDK…** or **Choose Gradle…** opens Toolchains, where you can download one, and **Import Again** retries.

Build scripts (`.gradle` and `.gradle.kts`) are highlighted as Groovy and Kotlin, and searches for a name’s usages skip their comments and strings.

## Update and exclude dependencies

The Dependency Analyzer lists version conflicts of a Maven module and where each artifact comes from. Click **Exclude** beside an artifact that another dependency brings to write an `<exclusion>` into the module’s POM.

Choose **Dependency updates** in the Dependency Analyzer, or in the Gradle tool window, and click **Check for Updates** to find newer versions of what the build files declare. Versions in Maven properties, `gradle.properties`, script variables, and version catalogs are updated where they are written. A pre-release is offered only if you already use one. The check asks Maven Central, which sees the names of your dependencies; it does not look into private repositories or Gradle plugins.

## Language service and dependency sources

After enabling Java language support, opening the first Java file asks to download JDT LS and prepares a Java runtime. Once available, it provides completion, hover information, definitions, and diagnostics. Use the Maven tool window to request available dependency sources. The artifact index can look in local repositories or download source JARs on demand.

## Go to declarations, implementations and types

The Java plugin can find declarations itself, from its own model of the project: the source roots Maven or Gradle import (or the whole project folder when no build tool describes it) and the classes they compile against. It goes from a name to the local variable, parameter, field, method, type or type parameter it stands for, including fields and methods a class inherits and variables a local or anonymous class captures. From there it also finds implementations (the classes of your sources that extend or implement a type, and the methods that override a method) and the declaration of a variable's or field's type, or of what a method returns. It also finds usages: every name in your sources that stands for the same declaration, whatever file it is in. It answers type hierarchies (a type's direct supertypes, and the classes of your sources that extend or implement it directly) and call hierarchies: the methods whose code calls a method or constructor, each with its calls, and the methods and constructors of your sources that a method calls, including `new`, `this(…)` and `super(…)`. Unsaved changes in the current file count.

While JDT LS is enabled it still answers first. To have the Java plugin answer, open **Settings > Languages**, select the **Java** tab and choose it for **Go to definition**, **Go to implementation**, **Go to type declaration**, **Find usages**, **Type hierarchy** or **Call hierarchy** under **Who answers what**. It finds only declarations in your project's sources, and it does not yet work out the type of every receiver, for example one a lambda or a generic method gives, so it may miss calls through such receivers and tells overloads with the same number of parameters apart only by that number. When it finds nothing, JDT LS is asked next. Turn on **Compare with the next provider** to have both asked; DevForge keeps how their answers differ so that the Java plugin's answers can be checked.

## Hover and quick documentation

The Java plugin can also describe a name of your sources: its declaration as you wrote it (annotations, modifiers, type, parameters and `throws`), the class or package it is in, and its Javadoc. To have it answer, choose it for **Hover** under **Who answers what**; until then JDT LS answers. Classes of the JDK and of libraries are left to JDT LS, which reads their documentation, and the plugin answers only once it has read the project.

## Completion

The Java plugin can also complete names itself. After a `.` it offers the members of what is before it: a value's fields and methods, including inherited ones; a type's static members and member types; a package's packages and classes. For a simple name it offers the variables in scope, the members of the classes around the cursor, statically imported members, and the types the file sees: its own, imported ones, those of its package and of `java.lang`. Imports complete packages and classes. A method inserts its parentheses unless one already follows; with parameters, the cursor goes between them, and Tab leaves them.

Where the code expects a type, what fits it comes first: in a variable's initializer, after `return`, in an argument when every method that may be called takes the same type there, on the right of `=`, and after `new`. A value fits its own type and those it extends, a boxed type its primitive, and a wider primitive a narrower one.

After a value's `.`, postfix templates turn the expression before the dot into the code around it:

| Template | Fits | Writes |
|---|---|---|
| `var` | any value | `Item item = expr;` |
| `if`, `else`, `while` | a boolean | `if (expr) { }`, `if (!expr) { }`, `while (expr) { }` |
| `null`, `nn` | an object | `if (expr == null) { }`, `if (expr != null) { }` |
| `for` | an array or an `Iterable` | `for (Item item : expr) { }` |
| `fori` | an array | `for (int i = 0; i < expr.length; i++) { }` |
| `return`, `throw`, `sout` | any value; `throw` an exception | `return expr;`, `throw expr;`, `System.out.println(expr);` |
| `not`, `par`, `cast` | `not` a boolean | `!expr`, `(expr)`, `((Object) expr)` |

Those that write a statement are offered only where the expression is a statement of its own; `not`, `par` and `cast` anywhere. Tab moves through the names a template leaves to fill in.

To have it answer, choose it for **Completion** under **Who answers what**; until then JDT LS answers. Classes of other packages that the file does not import yet are offered too, once you type a letter: those whose names match what you typed, up to 100 at a time, more as you type. Picking one adds its `import`, in order among the file's imports, or after the `package` line when there are none. Packages a JDK module keeps to itself, such as `jdk.internal`, are left out. It does not yet offer keywords, or members of a receiver whose type needs inference, for example one a lambda gives; JDT LS is asked for those.

## Parameter info and inlay hints

The Java plugin can also show parameter info and parameter names. Parameter info lists the methods or constructors of that name that the call may mean, with the parameters' names where the sources or the class files keep them. Before a literal argument, such as `"a.txt"`, `-1`, `true` or `null`, it shows the name of the parameter the value goes to, when every method the call may mean by its number of arguments names that parameter the same. It shows no name for the arguments of a varargs parameter, for the one argument of a setter, or where the name is not known: classes of the JDK usually do not keep their parameters' names. To have it answer, choose it for **Parameter info** and **Inlay hints** under **Who answers what**; until then JDT LS answers. A call on a value whose type needs inference, such as the result of another call in a chain, gets no parameter info from the plugin.

## Colors by meaning

Once the Java plugin has read the project, which takes a few seconds after it opens, it also colors names by what they stand for: types, type parameters, fields, methods and parameters each get their own color, static members are shown in italics, and deprecated classes and members are struck through. This needs no language server. A name whose meaning needs type inference keeps the colors of the syntax.

## Problems from the Java plugin

By default, JDT LS reports the problems in Java files. In **Settings > Languages**, choose the Java plugin for **Problems** to have it report them from its own model of the project instead. It then marks, as you type:

- class names it cannot find, in declarations, `new` expressions and `throws` clauses (errors);
- imports of packages or classes that do not exist (errors);
- imports that nothing in the file uses (warnings);
- statements that can never run, such as one after `return` (errors);
- methods that must return a value but can reach their end without one (errors);
- local variables read before a value is assigned to them on every path (errors).

It only reports what needs no type inference, so it says nothing about wrong method calls or types that do not match. Where whether code can run depends on a field that may be a constant, such as `if (DEBUG)`, the method gets no flow errors, and a method that does not parse gets none until it does. Names of `var` variables, local classes and type parameters are known, and so are member types that an annotation processor such as Lombok may add to an annotated class. Before the project's JDK is found it reports nothing.

## Generate code

In a class, enum or record, **Edit > Generate…** offers:

- **Constructor**, taking the fields you choose; final fields that need a value are chosen to begin with. When the superclass has no constructor without parameters, the new one calls the superclass constructor with the fewest parameters, passing its parameters along.
- **Getter**, **Setter**, and **Getter and Setter** for fields that have none yet. A `boolean` field gets an `is` getter, and final fields get no setter.
- **equals() and hashCode()** on the fields you choose, using `java.util.Objects`, and `Arrays` for array fields. Neither is offered when the class declares one of them already.
- **toString()** listing the fields you choose.
- **Override Methods…** and **Implement Methods…**, which list inherited methods by the class that declares them. Abstract methods still to implement are chosen to begin with. Types follow the class's type arguments: implementing `Comparable<Money>` writes `compareTo(Money o)`. An overriding method calls the one it overrides, and an implemented one returns a default value.

The code goes on the empty line where the cursor is, else after the member the cursor is in or after, indented as the class's members are. Types are written by their simple names, and the imports they need are added. Parameter names come from the sources, or from the class files when they keep them; otherwise a name is made from the type, such as `o` for `Object`. Interfaces and anonymous classes get nothing to generate yet.

## Live templates

Type an abbreviation and press `Tab` (see [Editing](../editing/)):

| Abbreviation | Writes | Where |
| --- | --- | --- |
| `sout`, `serr` | `System.out.println(…);`, `System.err.println(…);` | statements |
| `soutv` | `System.out.println("value = " + value);`, with the value's name filled in once | statements |
| `souf` | `System.out.printf("…%n");` | statements |
| `fori` | `for (int i = 0; i < …; i++) { … }` | statements |
| `iter` | `for (var item : …) { … }` | statements |
| `ifn`, `inn` | `if (… == null) { … }`, `if (… != null) { … }` | statements |
| `thr` | `throw new …` | statements |
| `psvm`, `main` | `public static void main(String[] args) { … }` | class members |
| `psf`, `prsf` | `public static final `, `private static final ` | class members |
| `psfs`, `psfi` | a `public static final` `String` or `int` constant | class members |

Statement templates are offered where a statement can start, such as a line inside a method, after `if (…)` or `else`, or after a `case` label. Member templates are offered where a field or method can start in a class, enum or record. Neither is offered in a comment or a string.

## Format Java code

Choose **Edit > Reformat Code** (`Cmd/Ctrl+Alt+L` by default) to format the current Java file. The Java plugin indents blocks, puts each member and statement on its own line, spaces operators and commas, and wraps argument lists, operator chains, long values and declaration headers that do not fit the line. Comments stay where they were, and empty lines are kept up to a limit. The code style is in the Java plugin’s settings: indent, continuation indent, tabs, line width and the empty lines to keep. Formatting changes only whitespace; a file with syntax errors is left as it is. Undo reverts the whole formatting in one step.

Continue with [Run, debug, and test](../run-debug-test/).
