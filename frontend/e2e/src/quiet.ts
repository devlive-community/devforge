// What the tests of the menus share (menus.click.ts, popups.click.ts).

/** Items that rightly show nothing here, each with the reason. */
export const QUIET: Record<string, string> = {
  "Open…": "the system's dialog, which is cancelled",
  "Add Project to This Window…": "puts another project over this one; see projects.click.ts",
  "Open File…": "the system's dialog, which is cancelled",
  "Apply Patch from File…": "the system's dialog, which is cancelled",
  "Import Settings…": "the system's dialog, which is cancelled",
  "Save All": "nothing is unsaved",
  Undo: "nothing was typed; see editing.click.ts",
  Redo: "nothing was undone; see editing.click.ts",
  Copy: "goes to the clipboard",
  Paste: "a page may not read the clipboard",
  "Shrink Selection": "nothing was expanded; see editing.click.ts",
  "Select in Project View": "the file is selected there already",
  "Select Next Occurrence": "only selects a word",
  "Move Line Up": "the cursor is on the first line; see editing.click.ts",
  "Lines and Names > Sort Lines": "joining lines before left one; see editing.click.ts",
  "Lines and Names > Remove Duplicate Lines": "joining lines before left one; see editing.click.ts",
  "Lines and Names > Toggle Case": "the cursor is on no word",
  "Lines and Names > Switch Naming Style": "the cursor is on no name; see editing.click.ts",
  Minimize: "there is no window",
  Zoom: "there is no window",
  "Zoom In": "the window is what grows; see settings.click.ts",
  "Zoom Out": "the window is what shrinks; see settings.click.ts",
  "Reset Zoom": "the window has its size already",
};

/** The project whose `script.sql` the menus are opened on. */
export const FILES = { "script.sql": "create table users (id int, name text);\n\nselect name from users;\n", "notes.json": "{}\n", "queries/all.sql": "select 1;\n" };
