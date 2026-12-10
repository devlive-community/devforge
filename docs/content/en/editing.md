## Tabs and source structure

The editor supports tabs and splits. You can open a project file in a preview tab and double-click the tab to pin it. The editor shows line numbers and syntax highlighting, matches brackets, and folds source. Structure providers supply fold ranges, paired tags, and outline entries.

Open the current file’s structure with `Cmd/Ctrl+F12` by default and select an item to jump to it.

## Search the project

Press Shift twice to search files, commands, and settings. Use `Cmd/Ctrl+Shift+F` for text search across project files. Apply a file mask or a regular expression when needed, then select a result to open the matching location.

## Language services

TextMate grammars handle syntax highlighting. Language providers contribute deeper features. With the Java language plugin enabled, JDT LS supplies completion, hover information, definitions, and diagnostics for Java files. The XML plugin provides structure information such as folds and paired tags.

Use Language settings to choose providers for individual capabilities where applicable. Editing can continue while a language service is being prepared. Check background tasks and diagnostics for its state.

See [Java and build tools](../java/) and [Toolchains and network](../toolchains/).
