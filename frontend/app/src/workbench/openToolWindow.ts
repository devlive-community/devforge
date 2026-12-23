import { useWorkbench } from "./store.ts";

type ToolWindow = ReturnType<typeof useWorkbench.getState>["toolWindows"][number];

/** Opens the tool window `wanted` picks, if there is one and it is not open. */
export function openToolWindow(wanted: (window: ToolWindow) => boolean): void {
  const { toolWindows, layout, setLayout } = useWorkbench.getState();
  const window = toolWindows.find(wanted);
  if (window && layout[window.anchor].open !== window.id) {
    setLayout({ ...layout, [window.anchor]: { ...layout[window.anchor], open: window.id } });
  }
}
