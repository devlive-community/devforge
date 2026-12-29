A shortcut scheme gives actions other default keys, such as those someone is used to. It needs only a manifest and a JSON file. The user chooses it under **Settings > Appearance > Shortcuts**.

## Start

```bash
cargo run -p devforge-cli -- plugin new ./my-keys --id com.example.keys
```

## Declare it

```toml
[[extensions."org.devlive.devforge.platform.keymap"]]
id = "mine"
label = "keymap.mine"
file = "keymaps/mine.json"
```

## Name the keys

```json
{
  "keybindings": {
    "platform.gotoFile": ["CmdOrCtrl+P"],
    "platform.quickDocumentation": ["CmdOrCtrl+K CmdOrCtrl+I"],
    "platform.expandSelection": { "mac": ["Ctrl+Shift+Cmd+Right"], "other": ["Alt+Shift+Right"] },
    "platform.newScratch": []
  }
}
```

- Name only the actions whose keys differ. The others keep theirs, but lose a key that your scheme uses.
- An action may have several keys. An empty list leaves it without one.
- A chord is two keys with a space between them.
- `CmdOrCtrl` is Cmd on macOS and Ctrl elsewhere. With `mac` and `other` the keys differ.
- Keys the user has set themselves count before those of the scheme.

The ids of the actions are the `platform.…` names in the bundled `keymaps` plugin, which is a complete example. Actions of other plugins have the id of the plugin's manifest. To give an action of your own plugin a key, set it where you declare the action, see [UI, settings, and messages](../plugin-ui/).

## Try it

```bash
cargo run -p devforge-cli -- plugin pack ./my-keys --output ./my-keys.dfp
```

Install the `.dfp` file from the plugin manager, see [Manage plugins](../plugins/). Raise `version` in `plugin.toml` for every change you publish: of two copies of a plugin DevForge uses the newer one. [Package, sign, and publish](../plugin-publishing/) says how others get it.
