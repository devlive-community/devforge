// Keybindings as each system writes them; kept free of page APIs so it can be tested.

/** `CmdOrCtrl+Shift+O` as this system writes it. */
export function formatKeybinding(keys: string, mac: boolean): string {
  return keys
    .split("+")
    .map((key) => {
      switch (key) {
        case "CmdOrCtrl":
        case "CommandOrControl":
          return mac ? "⌘" : "Ctrl";
        case "Shift":
          return mac ? "⇧" : "Shift";
        case "Alt":
        case "Option":
          return mac ? "⌥" : "Alt";
        default:
          return key;
      }
    })
    .join(mac ? "" : "+");
}
