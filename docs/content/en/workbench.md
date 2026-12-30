## Welcome and project windows

The welcome screen lists recent projects. Search, pin, or remove an entry. Removing it from the list leaves the project on disk. Each project has its own window, and opening the same directory focuses its existing window.

The default shortcut to open a directory is `Cmd/Ctrl+O`. System settings control whether to reopen projects at startup.

New Project on the welcome screen makes a project from a template. Choose **Git Repository** there to clone one: enter its address and a folder, and the clone opens as a project. Private repositories use the account from Settings, or the credentials Git keeps.

## Git history

The **Git Log** tool window lists the commits. The menu of a commit can apply or revert it, start a branch, move the branch to it, or put a tag on it. A tag beside a commit can be pushed or deleted from the same menu.

**Patch** in the Commit window saves the chosen files as a patch or copies it, new files included. In the Git Log window, a commit's menu does the same for that commit. To apply a patch, choose **Apply from File** or **Apply from Clipboard** there, or the same items in the VCS menu. DevForge shows each file with its changes and whether they fit. Clear the files you do not want. For files that do not fit, select **Merge the files that do not fit**: Git merges them if the repository has the version the patch was made from, and conflicts are left for you to resolve.

**VCS > Compare Branches** shows two branches beside each other: the commits only one of them has, and the files it changed since it left the other. Double-click a file to compare it, and use **Swap** to look from the other side. The ⇄ beside a branch in the status bar’s branch list compares it with the one checked out.

**Edit Commits from Here** rewrites the branch from that commit on: change the order or the messages, join a commit to the one before it, or delete it. Commit or stash your changes first. If a commit no longer fits, resolve the conflict in the Commit window and continue, or abort to get the branch back as it was. Commits that are already on a remote then need a forced push.

To work on two branches at once, click the branch in the status bar and choose **Working Trees…**. A working tree is another folder of the same repository with its own branch. Create one from a new or an existing branch, and it opens in its own window. **Remove** deletes the folder and keeps the branch; it asks first when there are changes you have not committed.

**Find What Broke Since Here** finds the commit that broke something. Choose it on a commit that still works: the commits after it are checked out in turn, always the middle of those left, and you say **Works** or **Broken** in the bar above the log. Give a test command to have it decide in your place: status 0 means it works, 125 that it cannot tell, any other that it is broken. **End Search** brings back what was checked out before.

## Publish a project

**VCS > Publish Project…** puts a project on GitHub, GitLab, or Gitee. Sign in to the service under **Settings > Accounts** first. Choose the account, the owner (yourself or one of your organizations), and a name; the project is private unless you clear the checkbox. DevForge makes the project there, adds it as a remote, and pushes the current branch. A folder without a Git repository gets one, but none of its files are uploaded: commit those you want to share, then push.

## Pull requests

The **Pull Requests** tool window lists the pull requests of a repository on GitHub, GitLab or Gitee. **View changes…** shows the changed files; click a file to read its changes, and the plus sign beside a line to comment on that line. Comments of others appear below their lines, and you can reply there on GitHub and GitLab. A dot before a pull request on GitHub or GitLab tells how the builds of its last commit went; its **Checks** tab shows them with their jobs and logs.

**Review…** approves the pull request, or asks for changes on GitHub. **Merge…** offers the ways of merging the service has. If the service refuses, for example because a check still runs, the dialog tells you why. Sign in first to comment, review or merge.

## Issues

The **Issues** tool window lists the issues of the project’s repositories on GitHub, GitLab, and Gitee. Signed in, it starts with those assigned to you; public projects can also be read without signing in. Choose an issue to read it and its conversation, or to leave a comment.

**Start a branch…** makes a branch for the issue and switches to it, from the current branch or from the newest state of the remote. When you commit there, the Commit window adds a line such as `Refs: #12` to the message, unless the message already names the issue. Clear **Name #12 in the message** to leave it out.

## Before a commit is made

When a commit adds text that looks like a password, a key, or a token, or a file that usually holds secrets such as `.env`, the places are listed first. Click one to open it, or choose **Commit Anyway** when nothing is wrong. For a line that has to stay, write `gitleaks:allow` in it and it is not asked about again.

In **Settings > Git** you can also have commit messages follow Conventional Commits or match a regular expression, and limit the length of their first line. When Git has a `commit.template`, new messages begin with that template.

## Who last changed a line

After the line the cursor is on, the editor shows who last changed it, when, and the commit's message; point at the text to see which commit it was. Lines that are not committed yet show nothing. To turn this off, clear **Show who last changed the line** in **Settings > Editor**.

## CI builds

The **CI Builds** tool window lists what GitHub Actions and GitLab CI ran for the repository, of the current branch unless you clear that. Choose a build to see its jobs and their logs: a failed job is shown first, at its first error. Click a file of the project that the log names to open it at that line. Signed in, you can run failed jobs again and stop a running build, and a running build is refreshed by itself. GitHub shows logs only to users who have signed in; Gitee offers no such interface.

## The project view

**+** in its title bar makes a file in the selected folder, and so does **New** in the menu of a folder. Every plugin offers the files it is for: classes and tests of its language, a Dockerfile, a `.gitignore` for Java or Node.js, and so on. Type in the field at the top to find one. While you write a `.gitignore`, `.dockerignore`, `.npmignore`, `.eslintignore`, or `.prettierignore`, the files and folders of the project are offered, and after `*.` the endings of its files. Each comes with the plugin of its tool. Choosing a second kind of `.gitignore` adds the rules that are missing to the file that is there. Each plugin’s kinds of files can be changed, taken away, and added to on the plugin’s own page in **Settings**, for example **Settings > Java** or **Settings > .gitignore**. **Edit Templates…** at the end of its submenu leads there. Add other kinds of files under **Settings > Templates**, or with **New > Edit File Templates…**.

The other buttons select the file you are editing, open everything below the selected folder, and close all folders. **Options** beside them has the file you are editing always selected, shows or hides folders the project leaves out, shows sizes and dates, gives packages that only hold another package one row, and changes the order.

Files and folders have an icon of their kind, and so have classes, methods, and other symbols in completion, the file structure, and search. **Settings > Appearance > Icons** chooses the set, or plain icons; plugins add more, and [you can make your own](../plugin-icons/).

Right-click in an editor to run or debug the test or program the cursor is in, unsaved changes included; elsewhere in the file it is the file itself. Every language plugin says what it can run.

## Tool windows and the editor

The project view presents directories and files as a tree. A single click opens a preview, and double-clicking the tab pins it. Enabled plugins can contribute tool windows at the left, right, or bottom. Drag the splitters to resize panels or arrange editor tabs side by side or one above another.

When the lower buttons at the left edge do not fit, scroll them with the mouse wheel. **More tool windows** (**…**) above lists what has no room and what you hid.

Select several files with Shift or Cmd/Ctrl and a click, or with Shift and the arrow keys, and drag, cut, copy or delete them together. Cut, copy and paste have their usual shortcuts there, F2 renames and Delete moves to the trash. A copy whose name is taken is called `name-copy`.

Renaming or moving a file or folder also changes what names it, so the project still builds: packages and imports in Java, import paths where the language server supports it (TypeScript does), and full class or package names in XML, YAML, properties, `META-INF/services` and strings. Dragging, and cutting and pasting, do the same. Names of artifacts in build files, such as a `groupId`, stay.

In the dialog, turn off **Update the code that uses it** to rename only the file. **Also in comments, strings and documents** changes mentions of the class and full names in documentation too. **Preview** shows every change first, and you can leave any of them out. **Undo** in the message afterwards takes everything back at once.

**Local History** keeps your files as they were each time you opened, saved or deleted them in the IDE, without version control. A file you rename or move keeps its history. Right-click a file or folder and choose **Show Local History**, or show the whole project. **Deleted files only** lists what was deleted; **Restore All Deleted Then** brings back everything that went together. Add a label before a risky change to find that moment again. How many days are kept is a setting; files over 4 MB, files that are not text, and folders such as `node_modules` or `target` are not kept.

Windows without a button at the edge are under **…** there, as are those that do not fit. Right-click a button to hide it, or choose which windows have one in **Settings → Appearance**.

## What search looks through

Search Everywhere, Find in Files and the code indexes cover the project’s own files. They leave out `node_modules` and similar folders of dependencies and caches, and build output such as `target`, `build` or `dist` when Git ignores it. Generated sources in there are still found, and so are other files that Git ignores, such as a local `.env`.

## Terminal and background tasks

The terminal plugin provides interactive sessions in the project window. Files and web addresses in a terminal's output open with a click; while a program such as an editor uses the mouse itself, hold `Cmd` or `Ctrl`. The split button beside the tabs opens another terminal to the right, and the border between them can be dragged.

In zsh, bash, and fish, a green or red bar beside a command says how it ended; rest the mouse on it to read the exit code. `Cmd+Up` and `Cmd+Down` (`Ctrl+Up` and `Ctrl+Down` on Windows and Linux) or the arrows on the right go to the command before and after. File names are found from the folder a command ran in, and a split terminal starts in the folder of the one beside it. Your own shell configuration is read as usual. To do without, turn off **Follow the shell** in the settings of the Terminal plugin and open a new terminal.

Long operations, including project imports and downloads, run as background tasks. Open the tasks panel from the status bar to see progress and task details. Tasks that can be cancelled offer a cancellation control.

The bell in the status bar lists the notifications shown since the window opened, with the newest first. A red dot means that a warning or an error was shown since you last opened the list. You can copy a notification, and use its button where that still makes sense later, such as opening a settings page.

## Appearance, language, and recovery

In Appearance settings, choose a theme, the interface language and the interface size. **Window › Zoom In**, **Zoom Out** and **Reset Zoom** change the size of everything in all windows. The bundled Simplified Chinese language pack supplies translations. Enable the hot-exit option to restore open files and their unsaved edits when reopening a project.

**Import…** beside the theme reads a color theme made for another editor: a JSON theme with `colors` and `tokenColors`, or a TextMate `.tmTheme` file. Colors the file does not name are derived from its text and background. Importing a theme of the same name again replaces it, and the bin removes the one chosen; your file is not touched.

## Shortcuts

**Settings › Keymap** lists every action with its keys and the menu it is in, such as **Project View › New › Java**: remove keys, add others by pressing them, or return to the defaults. Keys that two actions share are marked, as only one of them would run.

With the **Keymaps** plugin from the marketplace you can start from the keys of Eclipse, Sublime Text and others: choose the scheme at the top of that page. An action the scheme does not name keeps its key unless the scheme uses it for something else, and the keys you set yourself always go first. Your shortcuts also work while you type in the editor.

## Use the same settings on several computers

Open **Settings → Settings Sync**, choose **Choose Folder…**, and pick a folder that all your computers share, such as one of a cloud drive. Do the same on each computer. The settings already in the folder replace those of a computer that joins; afterwards, the latest change of each setting applies everywhere within a few seconds of the folder being updated. DevForge has no server for this and sends nothing itself.

Appearance, editor, template, and system settings, shortcuts, and the switches, numbers, and choices of plugins are synced. Network and AI settings, passwords, paths, and the list of installed plugins stay on each computer. **Stop Syncing** leaves your settings and the files in the folder as they are.

See [Editing, search, and navigation](../editing/) and [Bundled plugins](../../plugins/).

## Several Projects in One Window

A window can hold more than one project, for example a front end and a back end that live in
separate repositories. Choose **File › Add Project to This Window…**, or the arrow beside the
project's name in the title bar, which also offers the recent projects.

- Every project gets a tab in the title bar. The tabs switch between them.
- Each project keeps everything of its own: files, open editors, SDKs, Git, run configurations,
  terminals and tool windows. What runs in one goes on while another is shown.
- A project that is open already, in this or another window, is shown where it is.
- The cross on a tab, or **File › Close Project**, takes a project out of the window. The first
  project belongs to the window: it goes when the window closes, and the others with it.
- Windows reopen with all their projects when that is on in the settings.

Projects on another computer always have a window of their own.
