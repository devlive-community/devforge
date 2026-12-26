import { StrictMode, lazy, Suspense } from "react";
import { createRoot } from "react-dom/client";

import { App } from "./App.tsx";
import { boot } from "./boot.ts";
import { connectMenuRoles } from "./chrome/menu.ts";
import { core } from "./dfp.ts";
import { loadTranslations } from "./i18n.ts";
import { connectEditor } from "./editor/store.ts";
import { connectDecorations } from "./files/decorations.ts";
import { connectFileDialogs } from "./files/FileDialogs.tsx";
import { connectKeymap } from "./keymap/connect.ts";
import { connectLicensePage } from "./license/LicensePage.tsx";
import { connectUpdates } from "./updates/Updates.tsx";
import { connectTelemetry } from "./telemetry/Telemetry.tsx";
import { connectMovedPlugins } from "./plugins/Marketplace.tsx";
import { connectPluginsPage } from "./plugins/PluginsPage.tsx";
import { connectQuit } from "./quit/QuitDialog.tsx";
import { connectDebug } from "./debug/store.ts";
import { connectRemote } from "./remote/ConnectionLost.tsx";
import { connectRun } from "./run/store.ts";
import { connectProblems } from "./problems/store.ts";
import { connectFindInFiles } from "./search/FindInFiles.tsx";
import { connectSearch } from "./search/SearchPopup.tsx";
import { connectVisited } from "./visited/store.ts";
import { connectSettings } from "./settings/store.ts";
import { connectSettingsTransfer } from "./settings/transfer.ts";
import { connectTasks } from "./tasks/store.ts";
import { Welcome } from "./welcome/Welcome.tsx";
import { connectWorkbench } from "./workbench/store.ts";
import { connectPluginCommands } from "./workbench/pluginCommands.ts";
import "./styles.css";

/** How long the first frame waits for translations before it shows English. */
const TRANSLATIONS_WAIT_MS = 500;

// The IDE offers its own context menus where they make sense.
document.addEventListener("contextmenu", (event) => event.preventDefault());

// Development builds show the component gallery at #/ui; production builds drop it.
const Gallery = import.meta.env.DEV ? lazy(() => import("@devforge/ui/gallery")) : undefined;

async function translate(): Promise<void> {
  const client = core();
  if (!client) return;
  const loaded = client.then(loadTranslations).catch((reason: unknown) => {
    console.warn("loading translations failed", reason);
  });
  await Promise.race([loaded, new Promise((resolve) => setTimeout(resolve, TRANSLATIONS_WAIT_MS))]);
}

/** What this window shows, from the boot data the shell gave it. */
function Window() {
  const view = boot().view;
  return view.kind === "project" ? <App project={view.project} /> : <Welcome />;
}

const root = document.getElementById("root");
if (root) {
  await translate();
  void connectSettings();
  void connectSettingsTransfer();
  void connectPluginsPage();
  void connectMovedPlugins();
  void connectLicensePage();
  void connectUpdates();
  void connectTelemetry();
  void connectSearch();
  void connectKeymap();
  void connectQuit();
  void connectMenuRoles();
  if (boot().view.kind === "project") {
    void connectRemote();
    void connectWorkbench();
    void connectPluginCommands();
    void connectEditor();
    void connectFileDialogs();
    void connectDecorations();
    void connectFindInFiles();
    void connectTasks();
    void connectRun();
    void connectDebug();
    void connectVisited();
    void connectProblems();
  }
  createRoot(root).render(
    <StrictMode>
      {Gallery && window.location.hash === "#/ui" ? (
        <Suspense>
          <Gallery />
        </Suspense>
      ) : (
        <Window />
      )}
    </StrictMode>,
  );
}
