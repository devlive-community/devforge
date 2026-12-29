import { StrictMode, lazy, Suspense, useEffect } from "react";
import { createRoot } from "react-dom/client";

import { App } from "./App.tsx";
import { boot } from "./boot.ts";
import { connectClipboard } from "./clipboard/store.ts";
import { connectMenuRoles } from "./chrome/menu.ts";
import { core } from "./dfp.ts";
import { loadTranslations } from "./i18n.ts";
import { connectFileTexts } from "./editor/fileTexts.ts";
import { connectFileIcons } from "./files/fileIcons.ts";
import { connectEditor } from "./editor/store.ts";
import { connectPreviews } from "./preview/layouts.ts";
import { connectDecorations } from "./files/decorations.ts";
import { connectFileDialogs } from "./files/FileDialogs.tsx";
import { connectKeymap } from "./keymap/connect.ts";
import { connectLicensePage } from "./license/LicensePage.tsx";
import { connectUpdates } from "./updates/Updates.tsx";
import { connectTelemetry } from "./telemetry/Telemetry.tsx";
import { connectMovedPlugins } from "./plugins/Marketplace.tsx";
import { connectPluginsPage } from "./plugins/PluginsPage.tsx";
import { connectWindowProjects } from "./projects/store.ts";
import { dragInFrame, framed, host } from "./shell.ts";
import { connectDownloadQuestion } from "./downloads/DownloadQuestion.tsx";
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
import { followOpened } from "./workbench/FileTreeTitle.tsx";

/** How long the first frame waits for translations before it shows English. */
const TRANSLATIONS_WAIT_MS = 500;

// The IDE offers its own context menus where they make sense.
document.addEventListener("contextmenu", (event) => event.preventDefault());

/** A page in a frame takes its look from the one around it; the shell sees to the others. */
function lookAsHost(): void {
  if (!host) return;
  const { theme, colors, os } = boot();
  const root = document.documentElement;
  root.classList.toggle("dark", theme === "dark");
  root.dataset.os = os;
  for (const [name, value] of Object.entries(colors ?? {})) root.style.setProperty(`--df-${name}`, value);
}

/** Tells the page around this one that there is something to see. */
function Ready() {
  useEffect(() => {
    if (host && framed !== null) host.ready(framed);
  }, []);
  return null;
}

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
  lookAsHost();
  dragInFrame();
  await translate();
  void connectSettings();
  followOpened();
  void connectSettingsTransfer();
  void connectPluginsPage();
  void connectMovedPlugins();
  void connectLicensePage();
  void connectUpdates();
  // Asked once a window.
  if (!host) void connectTelemetry();
  void connectSearch();
  void connectKeymap();
  void connectQuit();
  void connectDownloadQuestion();
  void connectMenuRoles();
  if (boot().view.kind === "project") {
    void connectRemote();
    void connectWindowProjects();
    void connectWorkbench();
    void connectPluginCommands();
    void connectPreviews();
    void connectEditor();
    connectFileTexts();
    connectFileIcons();
    void connectFileDialogs();
    void connectDecorations();
    void connectFindInFiles();
    void connectTasks();
    void connectRun();
    void connectDebug();
    void connectVisited();
    void connectClipboard();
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
      <Ready />
    </StrictMode>,
  );
}
