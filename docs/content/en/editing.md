## Tabs and source structure

The editor supports tabs and splits. You can open a project file in a preview tab and double-click the tab to pin it. The editor shows line numbers and syntax highlighting, matches brackets, and folds source. Structure providers supply fold ranges, paired tags, and outline entries.

Open the current file’s structure with `Cmd/Ctrl+F12` by default and select an item to jump to it. When a file has an outline, breadcrumbs below the editor show the declarations the cursor is in; select one to jump to it. The outline comes from the plugin of the language, or from its language server; from a server it appears once the server has started. `Alt+Up` and `Alt+Down` expand and shrink the selection through the file’s structure.

**Edit > Lines and Names** joins lines (`Ctrl+Shift+J`), sorts them (the other way when they are sorted already) and removes the ones that are there twice, in the whole file when nothing is selected. It also switches between capitals and small letters (`Cmd/Ctrl+Shift+U`), and writes the name at the cursor in the next style: camelCase, PascalCase, snake_case, SCREAMING_SNAKE_CASE, kebab-case.

`Cmd/Ctrl+/` comments the selected lines out and in again, `Cmd/Ctrl+Shift+/` puts a comment around the selection. `Cmd/Ctrl+D` duplicates a line, `Cmd/Ctrl+Alt+D` deletes it, and `Alt+Shift+Up` and `Alt+Shift+Down` move it. The Edit menu has all of them, and the keymap settings change their keys.

Where a language provider supports it, the **Navigate** menu jumps from the name at the cursor: **Declaration** (`Cmd/Ctrl+B`, `F12`, or `Cmd/Ctrl`-click) to where it is declared, **Implementations** (`Cmd/Ctrl+Alt+B`, or `Cmd/Ctrl+Alt`-click) to the classes that extend or implement a type and the methods that override a method, and **Type Declaration** (`Cmd/Ctrl+Shift+B`) to the declaration of its type. When a jump finds more than one place, pick one from the list. **Find Usages** (`Alt+F7`) lists every place the name's declaration is used, the declaration first; pick one to go there.

**Type Hierarchy** (`Ctrl+H`) shows the type at the cursor, or the type the cursor is in, with its subtypes or, on the **Supertypes** tab, the types it extends and implements. **Call Hierarchy** (`Ctrl+Alt+H`) shows the method at the cursor, or the method the cursor is in, with its callers or, on the **Callees** tab, the methods it calls. Each level is loaded when you open it: `Right` opens a node, `Left` closes it, and `Enter` goes to the item, or to the call that made it a caller or callee.

Hold the pointer over a name to see what it is and its documentation. **Navigate > Quick Documentation** (`F1` on macOS, `Ctrl+Q` on Windows and Linux) shows the same for the name at the cursor; it closes with `Escape` or when the cursor moves.

Typing `(` or `,` in a call shows the parameters of the methods it may call, the parameter you are typing in bold. **Navigate > Parameter Info** (`Cmd/Ctrl+P`) shows them for the call at the cursor. They follow the cursor through the arguments, and close with `Escape` or when the cursor leaves the call. Inlay hints are short labels the language shows in the code without adding them to it, such as the name of the parameter a literal argument goes to. Turn them off with **Show inlay hints** in **Settings > Editor**.

## Go back to files and lines

**Navigate → Recent Files** (Ctrl+E, or Cmd+E on macOS) lists the last 50 files you opened in the project. It starts on the file you were in before, so pressing Enter goes straight back. Press the shortcut again, or click **Edited only**, to list only files you changed.

**Navigate → Toggle Bookmark** (F11, or Cmd+Option+K on macOS) marks the cursor’s line by its line number, and **Navigate → Bookmarks** (Shift+F11, or Cmd+Option+Shift+K) lists every bookmark in the project. Bookmarks move with the code as you edit and are kept after you close the project. The marks need line numbers to be shown.

**Edit > Paste from History** (Ctrl+Shift+V, Cmd+Shift+V on macOS) lists the last 50 texts you copied, with a preview. Type to narrow the list and press `Enter` to paste one at the cursor, in the editor, a text field, or a terminal. The list holds what was copied in DevForge and what was pasted into it from other applications, and all open projects share it. It is kept in memory only and is gone when DevForge closes; `Delete` takes a text off it.

## Compare files and keep scratch files

**Edit > Compare With File** shows the active file beside another one with their differences marked; pick it from the recent files, by typing its name, or anywhere on disk. **Edit > Compare With Clipboard** compares it with the text you copied; if the clipboard cannot be read, paste the text into the window that opens. With text selected in the editor, only the selection is compared. Both are also in the menus of tabs and of files in the project view.

**File > New Scratch File** makes a file to try something in without adding it to the project: pick a language, or type any file ending. **File > Scratch Files** lists them all, whichever project you are in; press `Delete` to move one to the trash.

## Preview Markdown

In a Markdown file, the buttons at the right end of the tabs (or **Window > Preview**) show the text as it reads. The preview follows what you type, and the editor and the preview scroll together. Links to headings and to files of the project work, and web addresses open in your browser. Pictures in the project are shown; pictures from the web are not loaded, and their description appears instead.

Install the **Mermaid Diagrams** plugin from the marketplace to see `mermaid` code blocks as diagrams, here and in what the AI answers. A diagram follows what you type and the theme. When it cannot be drawn, the reason is shown below the last picture. Files that end in `.mmd` or `.mermaid` have a preview of their own, with buttons to enlarge it.

## Choose where the preview is shown

Markdown, CSV, TSV, SVG and diagram files have four layouts: **Editor only**, **Side by side**, **Editor above preview**, and **Preview only**. The layout you choose and the size of the preview are remembered for each file on this computer, also after a restart. **Show or Hide Preview** switches between the editor alone and the layout you used last.

Files you never changed use the layout of their type, which is **Editor only** at first. To change it, choose **Window > Preview > Use This Layout for Files of This Type**, or open **Settings > Editor > Previews**.

With **Preview only**, going to a place in the file, such as a search result or an error, shows the editor beside the preview. Choose **Preview only** again to hide it.

## Write Markdown

The Markdown plugin helps while you write.

- **Edit > Reformat Code** aligns the tables and brings the table of contents up to date. Nothing else changes.
- **Edit > Show Quick Fixes** aligns the table at the cursor, or, at a heading or on an empty line, inserts a table of contents. It lists the headings that follow it.
- After `](`, the files of the folder are offered, and after `#` the headings of the file.
- Links and pictures whose file does not exist, and links to missing headings, are marked when a document is opened or saved. Turn this off in the plugin’s settings.

Paste a picture to put it into the document. It is saved in the folder of pictures beside the document (`images`, `image`, `img`, `assets` or `pictures`); if there is none, `images` is made.

## Encoding and line separators

The status bar shows how the file in front is stored: its line separators (LF, CRLF, or CR) and its encoding. Files that are not UTF-8 are read as GBK when they look like Chinese text, and as windows-1252 otherwise. Saving keeps the file as it was stored.

- Select the encoding, then **Read again as**, when the text looks wrong. Nothing is written, and DevForge remembers the choice for the file. Save or undo your changes first.
- **Convert to** saves the file in another encoding. If that encoding cannot hold some of the characters, the file stays as it is and DevForge tells you.
- Select the line separators to save the file with others.

A warning sign beside the encoding means that some of the file cannot be read in it, and that saving would replace those parts.

## Save automatically

DevForge saves a file when you switch to another tab, another part of the window, or another program, and when you close its tab. **Settings > Editor > Save automatically** can also save after a pause in typing, or turn this off. `Cmd/Ctrl+S` saves at once, as always.

A file is not saved automatically when that could lose something: another program changed or deleted it, some of it cannot be read in its encoding, or its unsaved text was kept from an earlier run. Save it yourself to keep your text.

## Pictures, tables, and drawings

Pictures open in a tab of their own: PNG, JPEG, GIF, WebP, AVIF, BMP, and ICO files up to 10 MB, inside the project. Zoom with the buttons, or with `Cmd/Ctrl` and the mouse wheel.

**Edit > Compare With Folder** lists the files that differ between the project and another folder, or between a folder you right-click in the project view and another one: those only one side has, and those whose content differs. Double-click a file, or press Enter, to compare it. Choose files with Shift or Cmd/Ctrl and copy them to the other side; you are asked first, and told how many files there are replaced. A file with unsaved changes stops the copy. Folders of dependencies and build output are left out until you tick **Include dependencies and build output**.

Compare two versions of a picture where you compare other files: in the Commit and Git Log windows, or with **Edit > Compare With File**. **Side by side** shows both, **Swipe** uncovers one over the other as you drag, **Overlay** lets one show through, and **Difference** is black wherever they are the same. The size in points and in bytes of each stands above it.

CSV and TSV files can show a table beside the text, and SVG files their drawing: use the buttons at the right end of the tabs. In a table, click a column’s name to order by it, type to filter, and click a row to go to its line. The table is for reading; change the values in the text.

## Colors

A swatch stands before each color: values in style sheets, `style` attributes, and in other code strings that are a color as a whole (`"#ff8800"`, `rgb(…)`, `hsl(…)`) and `Color(0xFFFF8800)` as Android writes it. Click it to choose another shade, hue, or opacity, or type a color. What you choose is written the way the old one was, and **HEX**, **RGB**, and **HSL** write it another way. Each choice is one step to undo. Turn swatches off with **Settings → Editor → Show colors**. Colors that must be worked out, such as `var(--main)` or `rgb(from …)`, have none.

## Choose how files are opened

When you open a file whose ending nothing knows, such as `a.a`, DevForge asks how: as **text**, as **another kind** of file (choose one, or type its ending, such as `.json`, for its colors and help), as **bytes**, or with the **system's program** for it. The answer is kept for all files with that ending. Files without an ending open as text.

**Open With…** in the menu of a file or a tab changes it, also for the files that are open. **Settings › Editor › File types** lists the endings you chose for; remove one to be asked again. Programs and scripts are never opened with the system's program, which would run them.

## Files that are not text

A file that is not text says so when you open it, and “Open as text” shows it anyway. With the **Hex Viewer** plugin from the marketplace it opens as its bytes instead, however large it is: go to an offset, search for text or bytes, and select bytes to read them as numbers or copy them. The viewer does not change the file.

### Office documents

With the **Office Viewer** plugin from the marketplace, `.docx`, `.xlsx`, and `.pptx` files open for reading. Word documents and slides show their text, lists, tables, and pictures, not their exact layout; slides also show their notes. Workbooks show their sheets as a grid with the values saved in the file; the line above the grid shows the formula of the selected cell. Search with `⌘F` / `Ctrl+F` in the viewer, and copy text or cells.

The AI reads these documents too: mention one with `@file`, or use **Ask the Agent** in the viewer for the selection or the whole document. Documents with a password and the formats from before 2007 (`.doc`, `.xls`, `.ppt`) cannot be shown.

### Archives

With the **Archive Viewer** plugin from the marketplace, `.zip`, `.jar`, `.war`, and other archives in the ZIP format open as a tree of their files with sizes and dates. Double-click a file, or press Enter, to open it for reading; pictures and archives inside the archive open too. **Find files** looks for words in the paths.

The AI can read the list and the files: mention the archive with `@file`, or use **Ask the Agent**. Files your `.devforge/aiignore` keeps from the AI stay closed to it inside archives as well. Files with a password, and those larger than 256 MB, cannot be opened.

### PDF documents

With the **PDF Viewer** plugin from the marketplace, PDF documents open as their pages. Go to a page, zoom, search with `⌘F` / `Ctrl+F` in the viewer, follow links and the document's contents, and select text to copy it. A search also finds words that go over the end of a line. A document with a password asks for it; the password is not kept after the tab is closed. When the file changes on disk, such as after building it anew, the viewer reads it again and stays at the same place.

The AI reads PDF documents too: mention one with `@file`, or let the AI Agent open it with its file tool. **Ask the Agent** in the viewer adds the selected text, the page shown as a picture, or the whole document to your next message. Of a document outside the project, the text is attached, up to 256 KB. For scanned pages and drawings, which have no text, use the picture; the model must accept pictures.

Font files (`.ttf`, `.otf`, `.woff`, `.woff2`) open in the Font Viewer plugin, from the marketplace. It shows text you type in several sizes, says which of its characters the font lacks, and lists every character in the font. Find one by typing it or its number, such as `U+4E2D`. Fonts with axes, such as weight, have a field for each. WOFF2 files show the usual characters only.

Sound and video files play in the Media Player plugin, also from the marketplace. Which formats play depends on the system. Choose the speed, repeat the file, or select **Give this picture to the Agent** to ask about the frame shown. Files of more than 512 MB are not played.

## Translations

`.properties` files that differ only in their language, such as `messages.properties` and `messages_zh_CN.properties`, show beside each other in the **Translations** window. So do JSON and YAML files named after their language in a folder such as `locales` or `i18n`: `locales/en.json`, `locales/en/common.json`, or `messages.en.yml`. Keys of nested maps are joined by dots. What a language lacks is marked; **Only missing** hides the rest. Click a text to change it: Enter keeps it, Escape does not, Shift+Enter starts a new line, and an emptied text is taken out of that language. **Add Key** and **Add Language** add to the files, and each change can be undone. If a file already writes characters as `\uXXXX`, so do changes to it.

In Java, Kotlin, HTML, JavaScript, TypeScript, Vue, and Python files, a string or `#{…}` that names one of the keys leads to it with Go to Definition, and hovering it shows its texts. Keys are completed inside `getMessage("…")`, `t("…")` and similar calls, `"{…}"` messages of constraints, and `#{…}`. A key named there that no language has is marked, except where the key is put together as the program runs.

The buttons beside a key show where code uses it, rename it in every language and, if you want, in the code, or remove it.

## Class and method lines at the top

While you scroll, the first lines of the class and method you are in stay at the top of the editor. Click one to go to it. Turn this off in **Settings > Editor**.

## Marks beside the scroll bar

The narrow strip right of the text stands for the whole file. On its left edge it shows the lines you changed since the last commit; beside them it shows errors, warnings, and what the find bar finds. Click a mark to go to its place, or anywhere else on the strip to scroll there. **Settings > Editor > Mark places beside the scroll bar** turns it off.

## Map of the file

Turn on **Show a small map of the file** in **Settings > Editor** to see the shape of the whole file, in its colors, at the right. The marked part is what is in sight. Click elsewhere to go there, or drag to scroll. It is off at first, and hidden while the editor is narrow.

## Copy code as a picture

Select some lines and choose **Edit > Copy as Picture…**, or the same in the editor's context menu. Without a selection, the whole file is used. The picture has the colors of your theme; you can show or hide the file name, the line numbers, and the background. Then choose **Copy Picture** or **Save…**. A picture shows 200 lines at most, and lines longer than 120 characters wrap.

## Spelling

The Spelling plugin marks English words its dictionary does not have, in comments, Markdown, and text files, when a file is opened or saved. American and British spelling are both right. Names from the code, words in backticks, and addresses are left out. At a marked word, press `Alt+Enter` to choose a correction or add the word to your dictionary. **Settings > Plugins** lists your words and turns the check off.

## Reopen a closed tab

**File > Reopen Closed Tab** (`Cmd/Ctrl+Shift+T`) opens the file you closed last, at the line you left. Choose it again for the ones closed before. It is also in the context menu of a tab. The last 50 files are remembered until the window closes.

## Indent guides and bracket colors

Thin lines show how deep code is indented, and the block the cursor is in has a stronger one. Brackets are colored by depth, so both of a pair have the same color; brackets in strings and comments stay plain. Turn either off in **Settings > Editor**. In files over 500,000 characters, brackets are not colored.

## Find and replace in a file

**Edit > Find…** (`Cmd/Ctrl+F`) opens a bar above the text. What you type is found at once, starting from the cursor, and the bar says how many places there are and which one is selected. Selected text is filled in for you. The buttons in the field match case, whole words, or a regular expression.

Press Enter for the next place and Shift+Enter for the previous one, or use **Edit > Find Next** and **Find Previous**, which also work after the bar is closed. Alt+Enter selects every place, so you can type in all of them. Escape closes the bar.

**Edit > Replace…** (`Cmd/Ctrl+R`) adds a second field. Enter there replaces the selected place and goes on to the next; `Cmd/Ctrl+Enter` replaces all of them. With a regular expression, `$1` stands for the first group. More than 1,000 places are shown as `1000+`; in files over 5 million characters, places are not counted.

**Navigate > Line…** (`Cmd+L` on macOS, `Ctrl+G` elsewhere) goes to a line, or to `line:column`.

## Find and replace in files

**Edit > Find in Files…** (`Cmd/Ctrl+Shift+F`) searches the project's files and starts with the text you selected. Choose where to search: the whole project, the open files, the files that are not committed, or one folder. A folder's context menu has **Find in Folder…**. A file mask such as `*.java, !*Test.java` narrows it further, and the clock button lists your last 30 searches.

**Edit > Replace in Files…** (`Cmd/Ctrl+Shift+R`) replaces what is found. **Replace All…** first shows every change, file by file, and you can leave some out. After applying, **Undo** in the message or **Refactor > Undo Refactoring** takes it all back. Open files change in their editors and stay unsaved if they had unsaved changes; other files are written and keep their encoding and line ends. With a regular expression, `$1` is the first group, `$&` the whole match, and `\n` and `\t` a line break and a tab.

Searches go line by line, so an expression cannot span lines. At most 5,000 places are found or replaced at once; files over 8 MB and files that are not UTF-8 are left out.

## Search the project

Press Shift twice to search files, commands, and settings. Use `Cmd/Ctrl+Shift+F` for text search across project files. Apply a file mask or a regular expression when needed, then select a result to open the matching location.

## Find Java code by its structure

The **Java Patterns** tool window at the bottom finds Java code by what it is, not by how it is laid out: write the code you are looking for, with variables for the parts that may differ. White space and comments do not matter.

- `$name$` stands for one expression, type, statement, or name. Written twice, it must be the same code both times: `$a$ == $a$`.
- `$name...$` stands for any number of them: `log($all...$)`, or `if ($a$ != null) { $body...$; }`.
- `$name:get.*$` stands for one that matches a regular expression.

Annotations and modifiers you leave out may still be there: `@Autowired $T$ $field$;` also finds private fields. Fill in **Replace with** to see what each place becomes, clear the ones to keep, and select **Replace**. A place that would no longer be right Java is left as it is. Imports are not added, and types are not looked at, only the code as written.

The **Duplicates** tab of the same window lists statements and members that are in the project’s Java files more than once, the longest first. Open one to go to its places or to compare two of them. Choose how long a duplicate must be, and whether code that differs only in names and values counts.

## Inspect the whole project

**Run > Inspect Code** looks through every file of the project, not only the open ones, and lists what it finds in the **Problems** tool window, grouped by file: errors, warnings, and suggestions from the language plugins and the code checkers you use. Click a problem to go to it, then press `Alt+Enter` for its quick fixes. Narrow the list by severity, or by typing part of a message or path. Hidden folders, dependencies, and build output are left out, and so are problems only a language server reports, such as those of JavaScript and TypeScript.

## Small tools

The **Developer Tools** window at the right has five tools. They work on this computer and send nothing.

- **JSON to Classes** makes a Java class, a record, a class with Lombok, or TypeScript interfaces from a piece of JSON. The objects of a list become one class with the fields of all of them. A name that Java writes differently, such as `user_name`, gets a `@JsonProperty`.
- **Regular Expression** marks the matches of an expression in a text, lists their groups, and shows the text after replacing. The expression is also given as a Java string. The rules are close to Java’s but not the same everywhere, so try rare constructs in your program too.
- **Convert** changes Base64, URL encoding, JSON layout, Java strings, timestamps and dates, hashes, name styles, and number bases.
- **Cron** tells what each field of a cron expression takes and when it runs next, as crontab, Spring, or Quartz reads it. The three differ: in Quartz, Sunday is 1, and in crontab a day fits when either the day of the month or the day of the week does.
- **JWT** shows the header, the payload, and the times of a JSON Web Token, and whether it has expired. It does not check the signature.

## Project analysis

The **Project Analysis** window at the right reads the project on this computer and sends nothing. Hidden folders, dependencies, and build output such as `target` and `node_modules` are left out.

- **Lines** counts files and lines of code, comments, and blank lines by language and by folder. Click a folder to go into it. A line with both code and a comment counts as code; lock files and minified files are not counted.
- **Licenses** groups the dependencies of Maven, Gradle, npm, and Cargo projects by license, with those that state none first. It reads what each dependency says about itself, so install the dependencies first. Double-click one to open the file that says so, or choose **Export…** for a CSV file. The list helps you check licenses; it is not legal advice.
- **Packages** shows which Java and Kotlin packages use each other and lists the circles. Open a use to see the imports behind it, and double-click one to go there. A class written with its full name and no import is not seen.

## Macros and focus mode

Choose **Edit > Macros > Start or Stop Recording**, wait for the red mark in the title bar, and work in the editor with the keyboard. Choose it again, or click the mark, to stop. **Play Last Macro** repeats the keys at the cursor, and **Macros…** plays a macro up to 1000 times, or keeps it under a name for all your projects. One undo takes back everything a macro did.

Clicks and what you do in dialogs are not recorded. A completion is recorded as the text it put in. Undoing while you record also takes the undone keys out of the macro.

**Window > Focus Mode** leaves only the editors. **Leave Focus Mode** in the title bar brings the tool windows back as they were.

## Notes in the code

The **TODO** tool window at the bottom lists the `TODO` and `FIXME` notes in the project’s files, grouped by file; click one to go to it. The list follows the files as they are saved. Hidden folders, dependencies, and build output are left out. Choose other words in **Settings > Editor > Words marked as notes**.

In the editor these words are colored, and the strip beside the scroll bar shows where they are; click a mark to go to it.

## Language services

TextMate grammars handle syntax highlighting until a structure provider colors the file itself. Language providers contribute deeper features. The Java plugin reads Java files with DevForge’s own parser for highlighting, syntax errors, folds, bracket pairs, the outline, and formatting. With the transitional JDT LS plugin enabled, JDT LS supplies completion, hover information, definitions, and diagnostics for Java files. The XML plugin reads XML files with DevForge’s own parser too, for highlighting, well-formedness problems, folds, paired tags, and the outline. The Properties plugin does the same for `.properties` files: colors, folds, an outline of keys, malformed `\u` escapes, and keys given twice. The YAML plugin reads `.yaml` and `.yml` files for colors, syntax errors, folds, an outline of keys and items, keys given twice, and aliases to no anchor. The JSON plugin reads `.json` and `.jsonc` files the same way and checks them against their JSON Schema: the one a file names with `"$schema"`, one you map to its files in the `json.schemas` setting, or the one the public catalog at schemastore.org lists for well-known files such as `package.json`. Remote schemas are downloaded in the background and kept for a week; turn off the `json.schemaDownload` setting to keep the plugin off the network. JSON inside YAML files is read as JSON too, with its own colors and problems: the value of a key named like a JSON file, such as `config.json: |` in a Kubernetes ConfigMap, and the configuration kubectl keeps in the `kubectl.kubernetes.io/last-applied-configuration` annotation.

The SQL plugin reads `.sql`, `.ddl`, and `.dml` scripts for MySQL, MariaDB, PostgreSQL, SQLite, Oracle, and SQL Server. It colors them, folds statements, lists the tables, views, and routines they create, and marks strings, comments, and parentheses that are never closed, and columns given twice. It does not judge whether a statement is valid for your database. Completion offers tables, columns, types, and keywords; Go to Definition and hover work on tables and columns. Tables and columns come from the scripts in the project as saved on disk, so a migration's `CREATE TABLE` and `ALTER TABLE ... ADD` are known everywhere, while a dropped column is still offered. The dialect is detected in each file; set `sql.dialect` to choose one.

The JavaScript and TypeScript plugin asks TypeScript’s own language server about `.ts`, `.tsx`, `.js`, `.jsx`, `.mts`, `.cts`, `.mjs`, and `.cjs` files: errors as you type, completion, types and documentation on hover, going to definitions, finding usages, renaming, and quick fixes. The server is TypeScript 7, a native program that needs no Node.js. DevForge downloads it from the npm registry the first time such a file opens; to use one you already have, enter the path of its `tsc` program in **Settings → JavaScript and TypeScript**. The program a project carries in `node_modules` is never started by opening a file.

The Kotlin plugin asks the Kotlin language server about `.kt` and `.kts` files. It uses `kotlin-lsp` from the `PATH` or the program named in **Settings → Kotlin**; without one, DevForge asks whether to download it (about 370 MB) when you open the first Kotlin file. Until then Kotlin files are colored, and can still be run and debugged.

The Python plugin asks Pyright about `.py` and `.pyi` files: errors, completion, types on hover, going to definitions, finding usages, and renaming. It uses the `pyright-langserver` on the `PATH`, or the one named in **Settings → Python**; without one it downloads Pyright from the npm registry, which needs Node.js. The interpreter is the one chosen in the settings, then a `.venv`, `venv`, or `env` folder of the project, then the one on the `PATH`.

The Go plugin asks `gopls` about `.go`, `go.mod`, and `go.work` files. If it is not installed, a notice offers to install it with `go install`; nothing is downloaded before you click **Install**.

The Rust plugin asks `rust-analyzer` about `.rs` files. If it is not installed for the project’s toolchain, a notice offers to add it with `rustup`; nothing is downloaded before you click **Install**.

The C/C++ plugin asks `clangd` about C and C++ files. It uses the one on the `PATH`, of Xcode, or of an installed LLVM, or the one named in **Settings → C/C++**; without one, DevForge asks whether to download it. `clangd` needs to know how files are compiled: build or run a CMake target once, and it finds that in the `build` folder. For other build systems, put a `compile_commands.json` into the project folder.

The PHP plugin colors and folds `.php` files, lists what they declare, and runs `php -l` on them. It asks Intelephense or Phpactor when one is on the `PATH` or named in **Settings → PHP**, and otherwise offers to download Phpactor, which needs PHP 8.1 or later. Without one, completion, hover, and Go to Definition work from the project's files and from what the installed PHP brings.

The C# plugin colors and folds `.cs` files and lists what they declare. Completion, hover, and Go to Definition work from the project's files, the installed .NET, and the packages of the last restore; a type whose namespace is missing is offered with its `using`. For compiler errors while you type, it uses `csharp-ls`. If that is not installed, a notice offers to install it with `dotnet tool install`; nothing is downloaded before you click **Install**.

The Ruby and Lua plugins color and fold their files, list what they declare, and mark the mistakes Ruby or Lua finds when it reads a file, without running it. They ask `ruby-lsp` or `solargraph`, or `lua-language-server`, and offer to install `ruby-lsp` (Ruby 3.0 or later) or `lua-language-server` when there is none. Without one, completion, hover, and Go to Definition work from the project's files and from what the installed Ruby or Lua brings. Where it is not known what a value is, members of that name from the whole project are offered. YARD (`@return`, `@param`) and LuaCATS (`---@return`, `---@param`, `---@type`) comments tell it.

Nothing is downloaded before you agree. If you choose **Not Now**, a banner above the editor keeps a **Download** button until you close it.

Language settings that name a program, such as `clangd` or `gopls`, show the one found on your computer. To use another, click the folder button to pick one of those found, a program, or the folder it is in.

The Dockerfile plugin reads files named `Dockerfile` or `Containerfile`, with any ending (`Dockerfile.dev`) or as an ending (`dev.Dockerfile`). It colors them, folds stages and instructions, lists the build stages in the outline, and marks unknown instructions, instructions without arguments, instructions before the first `FROM`, repeated stage names, and heredocs that never end. Completion offers instructions, their options, earlier stages after `--from=`, and variables after `$`. Go to Definition, Find Usages, and hover work on stages and variables.

The Shell plugin reads scripts (`.sh`, `.bash`, `.zsh`, `.ksh`) and files such as `.bashrc`, `.zshrc`, and `.envrc`. It colors and folds them, lists functions in the outline, and marks quotes, blocks, and heredocs that never end. Completion offers the script's functions, shell commands, programs on the `PATH`, and variables after `$`. Go to Definition, Find Usages, and hover work on functions and variables. If [ShellCheck](https://www.shellcheck.net) is installed, its findings appear when you open or save a script; DevForge does not download it. A script whose first line names its program, such as `#!/bin/bash`, has a run mark beside that line. Scripts for zsh are colored but not checked.

In `.env` files, including `.env.local` and the like, the plugin marks lines that are not `NAME=value` and names that are set twice, and completes names after `$`: the file's own and those of the other `.env` files in its folder. At the start of a line it offers names that only the others set, such as those of `.env.example`. Command-click or Ctrl-click a name to go to where it is set.

The Nginx plugin reads `.conf`, `.nginx`, and `.vhost` files. Other programs also use `.conf`; a file that does not look like one of Nginx's is left alone. It marks missing semicolons and braces, directives inside a block that does not take them, and names that look misspelled. Completion offers the directives that fit the block, `on` and `off`, variables, upstreams, named locations, and log formats. Go to Definition works on these names and on the file of an `include`. Directives of third-party modules are not marked. The file is not tested with `nginx -t`.

**Edit > Reformat Code** lays out queries, table definitions, and views clause by clause. The SQL plugin's settings choose the case of keywords, the indent, and the line width. Procedures, functions, triggers, client commands, and rows of data stay as they are, and a script with a string, comment, or parenthesis that is never closed is not formatted.

**Find Usages** and **Rename** work on tables, columns, aliases, and `WITH` queries. They cover all SQL scripts in the project, but not the SQL in Java code and mapper files: when you rename a table or column and leave the option for comments and strings on, the preview lists the same word in Java, Kotlin, Groovy, and XML files for you to confirm place by place. A column is looked for only in files that also mention its table. Renaming changes only scripts, never a database. It warns you about migration scripts, because databases that have already run them keep the old name.

Strings in Java code that read like SQL statements, such as `"select ... from ..."`, are treated as SQL as well, including strings joined with `+` and text blocks. They get the same colors, completion, hover, and Go to Definition. Problems are not marked in them, because a string may hold only part of a statement.

Choose **Edit > Reformat Code** (`Cmd/Ctrl+Alt+L`) to format the current file with the formatter its plugin provides; the IDE says so when no installed plugin formats that kind of file.

JSON, YAML, and XML files are formatted too. Only white space changes, comments stay where they are, and a file with syntax errors is left alone. In XML, an element that holds text keeps everything in it as written, because white space may matter there. **Settings > Plugins** has the indent size for each of the three.

Choose **Edit > Generate…** (`Ctrl+Enter` on macOS, `Alt+Insert` on Windows and Linux) to add code that the file's language can write for you at the cursor, such as a constructor or getters. Pick what to generate, then the fields or methods it is for: arrow keys move, `Space` ticks or clears one, and `Enter` generates. The code is added as one change, which a single undo takes back.

Live templates write common code from a short abbreviation. Type the abbreviation, such as `sout` in Java, and press `Tab`, or pick it from the completion list, where templates show their description. The code's fields are selected one after another: type to fill one in (a field used in several places changes everywhere at once), then press `Tab` for the next one or `Shift+Tab` for the one before. The last `Tab` puts the cursor where the code continues; `Escape` stops early. A template is offered only where its code fits, such as a statement inside a method, and never in comments or strings. `Tab` after anything else indents as usual.

Use Language settings to choose providers for individual capabilities where applicable. Editing can continue while a language service is being prepared. Check background tasks and diagnostics for its state.

See [Java and build tools](../java/) and [Toolchains and network](../toolchains/).

## Style sheets, HTML, Vue, ESLint, and Prettier

CSS, SCSS, Less, HTML, and Vue files are colored, the code inside `<script>` and `<style>` too. In style sheets and in `<style>`, completion offers properties, their values, at-rules, pseudo-classes, and the variables of the file, and hovering a word describes it.

Vue, HTML, ESLint, and Prettier are plugins of their own, so you can install only those you use. Three of them work with a tool that comes with the project itself. It runs code of the project, so DevForge asks once for each project and tool before it uses it. The tools need Node.js. To stop using one and forget the projects you allowed, turn it off on its page: **Settings > Vue**, **ESLint**, or **Prettier**.

- **Vue.** If the project has `vue-tsc` 2 or later and `typescript` in `node_modules`, components are checked for types, template included, with completion, hover, going to a definition, finding uses, and renaming. In TypeScript files, a component imported from a `.vue` file has no type of its own yet, and renaming from there does not reach components.
- **Prettier.** If the project uses Prettier and has it installed, **Edit > Reformat Code** formats with it, by the project’s configuration and `.prettierignore`. This covers JavaScript, TypeScript, Vue, style sheets, HTML, JSON, Markdown, and YAML.
- **ESLint.** If a project has ESLint installed in `node_modules` and a configuration for it, JavaScript, TypeScript, and Vue files are checked with it when they are opened or saved. **Edit > Show Quick Fixes…** at a marked place offers ESLint’s own fix, or all of the file’s at once.

## Vim keys

The Vim Keys plugin, from the marketplace, edits with Vim's keys. Turn it on under **Settings → Vim Keys**; it applies to open editors at once. A line below the text shows the mode and what you typed of a command.

It has the normal, insert, visual, and visual line modes with counts, registers (`"a`, `"+` for the clipboard), marks, and `.` to repeat. Motions include words, paragraphs, `f` and `t`, `%`, and searching with `/`, `?`, `*`, and `#`. The operators `d`, `c`, `y`, `<`, `>`, `gu`, `gU`, and `gc` (comments) work with motions and with text objects such as `iw`, `i"`, `a(`, `it`, and `ip`. Commands are `:w`, `:q`, `:wq`, `:x`, a line number, `:d`, `:y`, and `:s` with ranges, for example `:%s/old/new/g`; patterns are JavaScript regular expressions.

`gd`, `gD`, `gi`, `gr`, and `K` go to the declaration, the type, the implementations, the usages, and the documentation. `u` undoes in the IDE's own history. While you insert, completion works as usual. If you need the IDE's shortcuts on `Ctrl` with a letter, turn off **Ctrl keys belong to Vim**.

There is no block selection, no `.vimrc`, and no recording with `q`; the IDE's own macros do not record Vim's commands.

## Changes by the AI Agent

What the AI Agent changes in your files is marked in the editor until you have looked at it. New lines are colored, the lines they replaced are shown above them, and each change has **Accept** and **Reject**. The bar at the top of the editor goes to the previous or next change, and accepts or rejects all of them.

- The AI Agent window lists the changed files. Click a file to see its first change, or accept or reject the whole file there. Rejecting a file the agent created deletes it.
- Click the file of a step to go to the place that step changed.
- What you type elsewhere in the file is yours and is not marked.
- The agent is told which files you rejected changes in when you give it the next task.
- A file that is open without unsaved changes is saved after the agent changes it, so builds and tests see the change. A file with unsaved changes stays unsaved.

**Review changes** in the AI Agent window still takes back whole steps, whether you accepted them or not.

### While the agent works

- For a longer task the agent keeps a list of its steps above the text box and marks each one as it goes.
- Type into the text box and choose **Add** to give it more to consider while it works. It takes that along with its next step. If it ends before that, your text is put back into the box.

- When several parts of a large project have to be understood, it can have up to four questions looked into at the same time, each by an agent of its own. These only read files, except for agents of your own that you let change them; the call shows how each one is getting on. They count towards your use of the model. They use the one of the agent unless you choose another for **Sub-agents** under **Settings › AI › Models**, such as a faster or cheaper one.

### Commands that run along

Under Settings › AI › Commands that run along, name commands of your own that run in the project’s folder while the agent works:

- **When a session starts**: what the command says goes to the model with your first message.
- **Before your message is sent**: the command reads `{"event":"prompt","workspace":…,"prompt":…}` from its input. What it says goes along to the model. When it fails, the message is not sent, and you see what it said. Your text stays in the input.
- **Before a tool runs**: to check a call first; see below.
- **After files changed**: such as a formatter. `{files}` in the command stands for the files the agent just changed.
- **Before the conversation is summarized**: what the command says goes into the summary, so that it is not forgotten in a long task.
- **At the end of a task**: such as the tests, when the task changed files.

Say which files a command is for, such as `*.ts web/`, or leave that empty for all. When a command fails, the agent is told what it said and tries to put it right, up to three times at the end of a task. What a formatter changes is taken back together with the agent’s change.

The commands are yours alone: a project cannot bring its own. They run without asking, so name only what you would run yourself.

A command that runs before a tool decides by its exit code:

| Exit code | What happens |
|---|---|
| 0 | The call goes on as it would without the check, including asking you where it does |
| 2 | The call does not run. What the command said is shown to you and told to the agent |
| Anything else | You are asked, with what the command said, even in a mode that would not ask |

A command that cannot start or takes more than 30 seconds also has you asked. Name the tools it looks at, such as `terminal_command mcp__*`; when that is empty, it looks at every tool that does more than read. With files named, it looks only at calls that name such a file: a terminal command names none, and renaming a symbol can change files beyond the one it names. The command reads the call as JSON from its input: `tool`, `risk`, `input`, `files` and `workspace`. For example, `echo The migrations are done by hand; exit 2` for the files `db/migrations/` keeps the agent’s editing tools out of that folder.

Checks apply to DevForge’s own agent and its sub-agents, not to Claude Code, Codex and other installed agents, which have checks of their own.

### Going on until a command succeeds

In edit and auto mode, the target button below the task opens a field for a command, such as `npm test`. The task is then done only once that command succeeds: each time the agent would end, DevForge runs the command in the project’s folder, and when it fails, the agent is told what it said and goes on.

It ends without that after 10 failures, when the agent changed nothing more, when the task’s budget is spent, or when you stop it; the line below the conversation says which. The command is yours, so it runs without asking and is not confined. A task that works in a copy of the project, because another agent is changing it, cannot have one.

### Limiting what the agent takes

Under Settings › AI › Spending limits, set the most tokens or money for one agent session and for one day. Once a limit is reached, the agent asks before its next request: go on with as much again, or stop there. Work it has begun is not cut off, so it may go a little past the limit. All of the agent’s requests count, those of its sub-agents and summaries too; the chat and completion do not.

Money is counted with the prices you gave for models under “Prices of models”, each currency by itself. Models without a price count in tokens only.

### Confining the agent’s commands

Under Settings › AI › Confine the agent’s commands, choose how far the commands the agent runs may reach:

- **In auto mode, write only in the project**: the default. Commands you approve yourself run as usual; those the agent runs on its own in auto mode are confined, where the system can do it.
- **Off**: commands are never confined.
- **Write only in the project**: they write in the project, in temporary folders, and in the caches of build tools, and nowhere else. The repository’s hooks and configuration stay as they are, and Docker is out of reach. Nor do they read the keys and passwords in your home folder, such as `~/.ssh`, `~/.aws`, `~/.kube`, and `~/.netrc`, so `git push` over SSH does not work in a confined command. What build tools need for their downloads, such as `~/.npmrc` and `~/.m2/settings.xml`, stays readable.
- **Also only listed hosts**: they also reach only your own computer and the hosts under “Hosts commands may reach”, such as `registry.npmjs.org` or `*.example.com`. Programs get there through a proxy DevForge runs on your computer and names in `HTTP_PROXY`, `HTTPS_PROXY`, and `JAVA_TOOL_OPTIONS`; one that ignores these reaches nothing. If you need a proxy to reach the internet yourself, this does not go through it.
- **Also without network**: they also reach no other computer. Servers on your own computer still work.

This works on macOS, and on Linux with bubblewrap installed and allowed to make user namespaces, which recent Ubuntu versions do not do by default. Where commands cannot be confined, they do not run if you chose to confine them. A project (`sandbox = "project"`, `"hosts"` with a list `sandboxHosts`, or `"offline"` in `.devforge/ai.toml`) or your organization can make it stricter, never looser.

On Windows, only *Write only in the project* works, and it confines writing alone: commands still read your keys and reach the network and Docker. The levels that close the network do not run commands there. DevForge adds an entry to the access rights of the project, a temporary folder of its own, and the build caches, so the first confined command in a large project takes longer. The drive must keep access rights, as NTFS does. Files moved into the project from elsewhere on the drive keep their own rights, so confined commands may not be able to change them.

It guards against mistakes, and is no perfect barrier. Commands still read your files. Your run configurations, the commands that run along, and MCP servers are not confined.

### MCP servers

Set up servers under **Settings › AI › Tools and MCP**, or in `.devforge/mcp.json` of a project whose AI policy you trust. The plug button of the agent’s window lists them, says why one cannot be reached, and connects it again.

- **Tools** join the agent’s own. A server that adds or removes tools while it runs is asked again by itself.
- **Resources** are texts a server offers. Type `@resource:` in a task or question and choose one.
- **Prompts** are called with a slash, as `/server:prompt`. Write what they need after the name, in order or as `name=value`; quotes keep several words together.

A server over HTTP may want you to sign in. Choose **Sign in** in the list: your browser opens, and DevForge goes on once you are done. The sign-in is kept in your system’s credential store, not in the settings, and is renewed by itself until you choose **Sign out**. In a remote project you sign in the same way, in the browser of your own computer. For a server that lets no application register itself, register DevForge there and add its ID to the server’s settings as `"oauth": { "clientId": "…" }`. A server given its own `Authorization` header uses that instead.

Descriptions of many tools fill every request. When the servers’ tools would take more than about 4,000 tokens, the model gets only their names, looks up the ones it needs with `find_tools`, and then calls them. You are asked about such a call as about any other. **Load tools when needed** under **Settings › AI › Tools and MCP** makes this so always or never.

### Commits and pull requests

Ask the agent to commit, to push, or to open a pull request, and it does so with the Git support of the IDE. It names the files it commits and leaves your other changes alone. For a pull request it makes a branch, commits, pushes, and opens the request on GitHub, GitLab, or Gitee with the account you are signed in with.

It asks before each of these steps, in auto mode too. It never forces a push and never rewrites a commit. A pull request goes from a branch of the repository itself; for one from a fork, use the service's page.

With DevForge Ultimate the agent also looks after a pull request once it is open. Ask it to fix the failed checks or to deal with the review: it reads why a job failed from its log, the comments on lines that are not settled yet, and the conversation, then changes the code and tests it. Without a number it takes the open pull request of the branch checked out. You approve each commit and push. After a push it can wait for the checks to end and go on from there. Ask it to answer the comments as well, and it writes in your name what it changed; you read and approve each answer first. It does not merge.

### Debugging

When reading the code does not tell why something goes wrong, the agent can debug it: it sets breakpoints, runs a configuration, a main function, or a test up to them, steps on, and reads the variables. You see all of it in the editor and the Debug window, and can go on by hand at any time.

It asks before it sets breakpoints, starts the program, steps, or evaluates an expression. This works for every language whose plugin has a debugger.

### Looking at web pages

The agent can look at a page that your computer serves, such as the one you are working on: it opens the address in Chrome, Edge, or Chromium without a window, and gets a picture of the page and the messages of its console. You see the same picture in the conversation. Ask it to check how the page looks on a phone, and it uses a narrower window.

It only opens addresses of your own computer, such as `http://localhost:5173`, and asks you first. The browser starts with an empty profile, so a page that needs you to sign in first shows its sign-in page. The model has to be able to look at pictures; others get only the messages.

It can also use the page to check that it works: click buttons, fill in fields, choose options, press keys, drag something onto something else, and upload a file of the project. The approval lists every step beforehand. It stops at the first step it cannot do, and when a step leads to a page of another computer, which it neither looks at nor uses.

When a page needs you to be signed in, the agent can sign in once and stay so the next time it looks. What the page stored is kept in memory for this project until you quit DevForge.

### Commands that keep running

The agent can leave a server or a watcher running while it goes on, reads later what it says and ends it. Such a command shows in the **Run** window like any other run: you see its output, stop it there, or run it again. It keeps running when the agent is done. An ordinary command that is stopped or takes too long ends together with everything it started.

### Finding and keeping sessions

The name of the session at the top of the window opens the list of the project's sessions. What you type there is looked for in everything you and the agent said, not only in the titles. The arrow beside it saves the session as a Markdown file: what was said and which tools were used, without the contents the tools returned. Point at an answer to copy it.

### Searching by meaning

The agent finds code by the words in it. To let it also search by what code does (“where orders are priced”), name a model that turns text into vectors: **Settings > AI > Models > Search by meaning**. DevForge has no such model of its own and downloads none.

- When the service you use has one, choose the service and the model. For a model on this computer, such as with Ollama, choose **Local models**.
- When it has none, enter the address of another service under **Embedding service address**, choose **Embedding service**, and enter its key on the Accounts page under **Custom endpoint**.
- When a service does not list the model, choose **Other…** and type its name.

With the first search, the project’s code is sent to that service in pieces, which its provider may charge for; later only what changed is. Files the AI ignore rules keep home, lock files, and data are left out, and secrets are taken out before. A large project may take several searches, each going on where the last one stopped. The vectors stay in DevForge’s cache on this computer. Choosing another model makes them anew; choosing **None** switches the search off.

### Tasks that start by themselves

With DevForge Ultimate, open **Settings > AI > Scheduled tasks** to have the agent start a task at a time of day, every few hours, or when a branch has new commits. Choose whether it only reads or works on its own. Each run works in a copy of the project and is listed under **Background tasks** in the agent’s window, where you read the answer and apply its changes; nothing comes into your project before that.

The tasks start while DevForge is open. One that was missed runs once when you open DevForge again, and none starts while its last run still goes on. Runs that changed no file are cleared away after a while.

### Running the agent without a window

For scripts and CI, the agent also takes a task on the command line:

```bash
devforge agent --mode edit --commands --goal "npm test" "Fix the failing test"
```

`devforge` is the program of the installed application (`DevForge.app/Contents/MacOS/devforge` on macOS). It works with your settings, plugins, and sign-ins, and the session appears in the agent’s window afterwards. It may run while DevForge is open. Plugins that need a license are not used here. On Windows, write the output to a file or a pipe to see it.

| Option | What it does |
|---|---|
| `--project <folder>` | The project; the current folder otherwise |
| `--mode ask`, `plan`, or `edit` | `ask`, the default, only reads. `edit` changes files without asking |
| `--commands` | May also run commands, open web pages where the settings allow it, and use the tools of MCP servers; needs `--mode edit` |
| `--model <provider/model>` | A model other than the one in the settings, such as `custom/step-5` |
| `--goal <command>` | What has to succeed before the task is done; needs `--mode edit` |
| `--session <number>` | Goes on with an earlier session |
| `--output text`, `json`, or `events` | The answer alone; everything about the run; or each step as a line of JSON |

With `-` as the task, it is read from the input. Nobody can be asked, so a call that is not allowed by these options is declined, and the agent is told. So is one that a command of yours wants you to be asked about, and the run stops at a spending limit. The confinement of commands and your AI policies hold as in the window. The program ends with 0 when the task is done and with 1 when it is not.

On a build server, use `devforge-server agent` from the server package for macOS or Linux. It keeps everything in `~/.devforge/server`, or the folder `--home` names; its settings are in `devforge/settings.json` there. It takes the key of the model’s service from the variable `DEVFORGE_AI_KEY` and keeps it in memory only. For a service whose address you set yourself, name its host in `DEVFORGE_AI_HOST`.

### Changing an earlier message

Point at one of your messages and choose the pencil to change it and send it again. The answer and everything after it leave the session, so the agent goes on as if they had never been. Files stay as they are unless you tick **Also undo the changes to files made since**; if one of them was changed by hand in the meantime, nothing is undone or removed and you are told which file it is.

### Going on in another session

To try something else without losing where you are, point at an answer and choose **Go on from here in a new session**. The new session holds the conversation up to that answer, and the first one stays as it is. Files are not changed. What the agent changed before that point can be taken back in the first session only.

### Several tasks at once

A task goes on when you leave its session: choose **Go on in the background** or start a new session. What goes on is listed there, and a note tells you when a task you left is done or waits for your approval; **Open** takes you to it.

When you start a task while another one is changing the project, and a plugin offers it, the new task works in a copy of the project by itself, so the two do not get in each other’s way. The copy starts from your files as they are, in a Git repository with at least one commit. When the task is done you look at its changes and apply them to the project, commit them to a branch, or discard them.

### Notices

While DevForge is in the background, the system tells you when the agent is done, ended early or waits for your approval. On macOS this takes the installed application and your permission, which macOS asks for the first time; the icon in the Dock bounces in any case. On Linux it takes `notify-send`. On Windows the button in the taskbar flashes. You can turn it off under **Settings → AI**.

### Questions of the agent

When what you want is open in a way that changes the result, the agent asks before it works. Choose one of the answers, or write your own; some questions take several. **Skip** leaves it to the agent, which says at the end what it assumed. While DevForge is in the background, the system tells you that the agent waits.

Claude Code and Codex ask on the same card. Tasks in the background ask nothing, as nobody is there to answer.

### Use agents installed on your computer

The list at the top of the Agent window has DevForge's own agent and those installed on this computer: **Claude Code**, **Codex** and **OpenCode**. Choose one and give it a task; it starts in the project with your account and settings there. It asks before it acts, as far as its own settings say so. **Take back** undoes what it changed with its edit tools; what it changed with commands cannot be taken back.

They are found by themselves. **Settings › AI › Tools and MCP** shows where, and lets you choose another program. Other agents that speak the Agent Client Protocol go under **Other agents** there. These agents read files by themselves, so the AI ignore list does not hold for them.

**Read the agents' earlier conversations**, off at first, lists what you said with them in this project before, also outside DevForge. The clock button in the window then opens one, to go on with it; type part of a title to find one.

The button below the text box chooses the agent's model; it is kept for the next sessions with that agent, and the agent's own settings stay as they are. Add pictures with the button beside it, or paste or drop them. The line above shows the tokens the session took, how full its context is, and the cost, as far as the agent tells. With a subscription, that cost is not what you pay.

### Model and usage

The agent uses the model the AI settings name for it. Below the text box you can choose another one for a session, and how hard it thinks where the model offers that; it counts from the next task on and stays with the session. Below the last answer you see how many tokens the task and the whole session took, sub-agents and summaries included.

Services do not say what a token costs. Enter the prices of a model under **Settings → AI → Prices of models**, and the line shows about what the session cost. Sessions started with an earlier version may show nothing.

The line below the model shows how full its context is. Click it to set the size yourself under **Settings → AI → Context size of models**, for example when your service does not tell it; before it is full, the conversation is summarized. A size you set counts at once, for a task that is running too.

Calls, sub-agents and the whole task show how long they run. The **Trace** button above the session lists every request to the model, call and sub-agent of a task, with its tokens and how long it took.

While an answer comes in, its speed is estimated beside the running time. Afterwards you see the tokens per second, how long the first token took, and how much of the input came from the service’s cache; the trace has the speed and the cache’s share of each request, and AI Chat shows them below each answer. The speed is measured from the first token to the last. It is too high for a service that counts thinking but does not send it.

### Rules for a project

Put an `AGENTS.md` file into the project's root folder to tell the agent how to work there: how to build and test, which conventions count, what to leave alone. It goes along with every task. An `AGENTS.md` in a folder below counts for the files in that folder and goes along once the agent has to do with one of them.

Rules can name other files with an `@`, such as `@docs/style.md`: their text goes along too. The path starts at the folder of the file that names it. Only files of the project count, at most ten; names within code are left alone.

### The agent's folder

Commands, skills, rules, and memory lie in a folder of the project, `.devforge` unless you choose another one under **Settings › AI › Agent folder in projects**. Choose `.claude` or `.codex` to use what you already keep there, or any other folder inside the project; the line below the field tells what the open project has in it. `.devforge` is still looked at after it. With `.claude`, `CLAUDE.md` counts like `AGENTS.md`.

- `memory/` holds what the agent is to remember about the project: Markdown files, and `MEMORY.md` with a line for each. The list goes along with every task. Ask the agent to remember something and it writes it there, with your approval as for any change. To make it forget, edit or delete the file.
- The Markdown files and skills in this folder are read and may go to the model even when Git ignores the folder. Keys and `.env` files are not, nor is what `.devforge/aiignore` lists.

The files cannot allow what the mode or you do not: changes and commands need the same approval as before. Files listed in `.devforge/aiignore` are not read.

### Manage skills, agents and commands

**Settings › AI › Agent › Skills, agents and commands** lists what the agent finds now, in the open project or for all your projects: skills, agents, commands, rules and memory. Click one to edit it, or remove it, which moves it to the trash. **New…** asks for a name and what it is for, and opens the file for you to write. The button beside it copies a skill from a folder that holds a `SKILL.md`.

If the project keeps skills in another folder, such as `.claude`, that the agent does not look at, the list says so and offers to use that folder.

### Your own folder for all projects

What should count everywhere, such as how you like answers or commits, goes into a folder of your own. **Settings › AI › Agent › Your folder for all projects** names it. The folder is DevForge's own unless you choose another, such as `~/.claude` or `~/.codex`.

- Where a project has a command or skill of the same name, or other rules, the project counts.
- Ask the agent to remember something for all projects and it does so once you approve. It always asks for this, in auto mode too, because what is remembered reaches every project.
- The folder stays on this computer. It is not part of settings sync.

### Commands and skills

Type `@` in the text box of the AI Agent or the AI Chat to mention something: a list offers the kinds of mention and the files, folders, and symbols whose names match. Choose with the arrow keys and Tab or Enter.

Drag a file or folder from the project view, or an editor tab, onto the text box to mention it. Files named in the conversation open in the editor when you click them.

In the AI Agent you can also drop pictures and text files of up to 256 KB from outside DevForge. Their text goes to the model with your message.

Type `/` in the text box for what is asked often. Every project has `/explain`, `/fix`, `/init` (writes `AGENTS.md`), `/investigate` (has several agents look into it side by side), `/review`, and `/test`. Keep your own in the project; one of the same name takes the place of a built-in one:

- A **command** is a file `commands/<name>.md` in the agent's folder. `/<name> words` stands for its text; `$ARGUMENTS` in it is replaced by the words. One in a folder has the folder in its name: `commands/git/commit.md` is `/git:commit`.
- A **skill** is a file `skills/<name>/SKILL.md` there that explains how to do something, such as making a release. The agent is told what each skill is about and reads the one a task needs by itself; `/<name>` gives it one directly.
- An **agent** is a file `agents/<name>.md` there that says how one kind of question is to be looked into, such as security or performance. The AI Agent has it answer such questions, several at the same time if need be, without your asking for it; `/<name> words` has it look into the words. It only reads, until you let it change files; see below. Files made for Claude Code work too: their `tools` and `model` lines are left aside.

All may begin with a line `description: …` between two lines of `---`. None can allow the agent more than the mode does.

To set one aside without removing its file, click its power button under **Settings › AI › Agent › Skills, agents and commands**. The agent then does not know of it, and it is not offered after `/`, until you turn it on again there.

To let an agent of yours change files, click the pencil next to it under **Settings › AI › Agent › Skills, agents and commands**. The AI Agent can then give it a part of a change, and several of them parts in different files at the same time:

- It can edit files and make new ones, and cannot delete, move, or run commands.
- The mode decides on each change as it does for the AI Agent. Where you are asked, the card names the sub-agent, and you approve its changes one by one: “Approve all” for the AI Agent does not count for it.
- While they work, a file belongs to the first of them that changes it. None can change a file it has not read, or one that changed since it read it.
- **Review changes** names the sub-agent of each step and can take back only what that one changed, as long as nothing else changed those files since.

### Pictures and the web

- Paste pictures into the text box, or add them with the picture button, for example a screenshot of a problem. The model has to be able to look at pictures.
- With **Let AI fetch web pages** turned on in the AI settings, the agent can read web pages. Addresses of your computer and your own network stay closed to it, except those you list under **Local addresses the agent may read**. With the address of a search service that answers with JSON as SearXNG does, it can also search. In edit mode it asks before each.

### What the agent can use of the IDE

Besides reading, searching and editing files and running commands, the AI Agent works with what the IDE knows of your project:

- It finds the usages and the declaration of a name, who calls a method and what it calls, and the types above and below a class.
- It renames, moves, inlines and safely deletes as the refactorings in the editor do, where the language offers them. You approve each one like any other change.
- It builds the project, runs its code checks, the tests of a file and your run configurations. They show in the Run window, and you approve each start unless the mode allows it.
- It extracts code into a variable, constant, field, parameter or method, and formats a file as **Format** does.
- It lists and makes the quick fixes of a problem, such as importing a class or removing unused imports.
- After it changes a file, it is told the errors the IDE finds there, also in files that are not open, and goes on fixing them.

These work while the project is open in a window. What a language offers depends on its plugin.

## Edit Protocol Buffers files

The Protocol Buffers plugin, from the marketplace, colors `.proto` files, completes types, field numbers, and options, and checks names, numbers, and imports. Completing a type of another file adds its import. Command-click or Ctrl-click a type to go to its declaration, and rename it in every `.proto` file of the project at once. Generated code keeps the old name until you generate it again.

Types under `google/protobuf` are found when `protoc` is installed. An import that is not in the project, such as one a build tool brings, is marked but its types are not checked.

## Edit CI files

The GitHub Actions and GitLab CI plugin, from the marketplace, knows what the files in `.github/workflows`, `action.yml`, and `.gitlab-ci.yml` name. The YAML plugin takes care of their keys and values.

- **Completion.** Jobs in `needs`, stages, jobs to extend, inputs in `with`, and workflows and actions of the repository are completed. Between `${{` and `}}`, so are contexts, step and job outputs, matrix values, inputs, and environment variables.
- **Checks.** Jobs, steps, stages, inputs, outputs, and files that do not exist are marked, and so are jobs that depend on each other and steps used before they run. A file is checked when it is opened and saved.
- **Navigation.** Command-click or Ctrl-click a job, step, input, or `uses: ./…` to go to it. **Find Usages** and **Rename** work across the workflows of the repository, or across the files a pipeline includes.

If a GitLab pipeline includes files from another project, a template, or a URL, jobs and stages that are not found are not marked, because they may be declared there.

## Follow a project's .editorconfig

With the **.editorconfig** plugin, the editor follows the `.editorconfig` files of a project. It indents as they say while you type. When you save a file you changed, it also sets the line ends and the encoding, removes spaces at the ends of lines, and ends the file with a line end. The formatters of Java, JSON, XML, YAML, and SQL use the size of a level too; Java and JSON also use tabs.

- What the file does not mention is as in **Settings > Editor**.
- A file in an encoding that is not Unicode keeps it. Choose the encoding in the status bar to change it.
- When files are saved after a pause in typing, the text under your cursor is left alone; the rest is done when you turn to something else.
- In an `.editorconfig` file, the keys and their values are offered as you type, and pointing at a key explains it. **New > .editorconfig** in the project view makes one; change what it starts with under **Settings > .editorconfig**.

Turn the plugin off to ignore these files.

## Edit JSON and YAML files

JSON and YAML files are checked by their schema: keys that are not allowed, missing keys, and wrong values are marked. Keys and values are completed as you type, and pointing at a key shows what it is for. Schemas for `package.json`, GitHub Actions workflows, Compose files, and other common files come from [schemastore.org](https://www.schemastore.org); turn this off with **Download schemas** in the plugin's settings.

To choose a schema yourself, write `"$schema": "./my.schema.json"` in a JSON file, begin a YAML file with `# yaml-language-server: $schema=./my.schema.json`, or add the file to **Schemas** in the settings.

Command-click or Ctrl-click a YAML alias (`*name`) to go to its anchor, or a `$ref` that begins with `#/` in a JSON file to go to what it names.

## Edit TOML files

The TOML plugin, from the marketplace, colors and folds `.toml` files and lock files such as `Cargo.lock`, lists their tables in the outline, and marks syntax errors and keys that are given twice.

By a file's schema it also checks values and completes keys and values, and shows what a key is for when you point at it. Schemas for `Cargo.toml`, `pyproject.toml`, and other common files come from [schemastore.org](https://www.schemastore.org); turn this off with **Download schemas** in the plugin's settings. To choose a schema yourself, begin the file with `#:schema ./my.schema.json`, or add the file to **Schemas** in the settings.

Command-click or Ctrl-click a value that names a file, a folder, or a pattern such as `crates/*` to open what it leads to. On a dependency with `workspace = true` it goes to the entry of the workspace.

## Edit XML files by their schema

When an XML file names an XML schema (XSD) that is among the project's files, through `xsi:schemaLocation` or `xsi:noNamespaceSchemaLocation`, or uses a namespace that one of them declares, DevForge completes the file by it. After `<` it offers the elements that can come next, with their required attributes to fill in. It also offers attributes and the values a schema lists. Elements, attributes, and values the schema does not allow are marked, as are those that are missing.

Hold ⌘ (Ctrl on Windows and Linux) and click a name to go to its declaration in the schema. Rest the pointer on it to read its documentation. In a schema itself, the types, elements, and groups it refers to lead to their declarations the same way.

Only schemas in the project are used; DevForge downloads none. To check a file by a schema from the web, save the schema anywhere in the project. Problems with the schema show once the file has no syntax errors. Patterns, lengths, number ranges, keys, and DTDs are not checked.

## Edit GraphQL files

The GraphQL plugin, from the marketplace, reads the schema from the `.graphql`, `.graphqls`, and `.gql` files of the project, or from a saved introspection answer named `schema.json`, `graphql.schema.json`, or `introspection.json`. By that schema it completes and checks fields, arguments, values, variables, and fragments. Without a schema only the document itself is checked.

Command-click or Ctrl-click a name to go to its declaration. Renaming a field changes its interfaces, the other types that have them, and every query in the project's GraphQL files. Change server code and queries inside other languages yourself.

## Tables

With the **Tables** plugin from the marketplace, `.csv`, `.tsv` and `.psv` files open as a table. **Text**, above it, shows the file as it is.

- **Edit**: type to replace a cell, or press F2, Enter or double-click to change it. Shift+Enter makes a new line within the cell. Only changed cells are written; quotes and line ends of all others stay as they are.
- **Rows and columns**: right-click to insert or delete them. Cells can be copied to and pasted from a spreadsheet.
- **Sort and filter**: with the button in a column's head and the field above the table. This changes the view only, not the file.
- **Totals**: choose several cells to see the sum, average, minimum, and maximum of the numbers among them at the bottom.
- **Copy as Markdown** in the context menu copies the chosen cells as a Markdown table, with the column names on top.
- The delimiter and whether the first row holds the names are guessed, and can be changed above the table. Rows with another number of cells than most are counted there; click the number to go to the next one.
