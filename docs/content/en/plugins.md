## Manage installed plugins

Open Plugins in Settings to review plugin states and dependencies. Enable, disable, or uninstall a plugin. The application presents affected dependencies for confirmation when needed. Uninstalling removes the plugin’s files and keeps its settings. Some changes require a restart.

The [bundled catalog](../../plugins/) comes from the desktop bundle list and plugin manifests. It shows each plugin’s runtime, platform range, dependencies, contributions, and pack members.

## Install from the marketplace

DevForge comes with a small set of plugins. The first run offers the languages and tools you work with; everything else is on the **Marketplace** page of the plugin window. Downloads continue where they stopped, and every package is checked against the marketplace’s signature before it is installed.

## Third-party components

Language servers, debuggers, database drivers, and similar programs made by others are not part of the installer. When one is needed for the first time, DevForge asks before it downloads it: what it is for and how large it is, and under **Details** its version, source, and licence. When several are needed together, choose which of them to download.

- **Not Now** leaves out only what needs the component. You are asked again when you start such an action again, or when you start the failed task again from the background tasks.
- **Use My Own…**, where a plugin supports it, opens its settings, to name a program you have already. Programs found on the computer are used without a question.
- **Settings → Network → Third-party components** can also download without asking, or never.

Nothing is asked about what you choose to download yourself, such as a JDK, nor about the libraries of your project, which its build tool downloads.

Plugins marked **Ultimate** can only be downloaded once a license is active on this computer. Without one, DevForge says so and leads to the license page.

When you open a file no installed plugin knows and the marketplace has one for it, the plugin is offered above the editor and can be installed from there. **Don’t suggest for …** turns this off for such files; to turn it on again, remove them from the list in **Settings › Marketplace**.

## Install a local package

Choose installation from a local file and select a `.dfp` package. Read the trust information, permissions, and dependencies in the installation review. Continue when you trust the package’s origin. A license declaration and the application’s trust check describe different aspects of a package.

## Packs and language packs

A pack groups member plugins into one installation plan. Members can be optional or transitional. Review the plan for installed versions and dependency requirements.

Language packs supply additional interface translations. Choose the bundled Simplified Chinese pack from Settings → Appearance → Language. For untranslated messages, the application uses the plugin’s English text.

See [Build a plugin](../plugin-development/) to create a package.
