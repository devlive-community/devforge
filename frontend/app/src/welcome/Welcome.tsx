import { Badge, Button, Empty, IconButton, Input, ScrollArea, Toaster, cn } from "@devforge/ui";
import { FolderOpen, Pin, PinOff, Search, X } from "lucide-react";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

import { TitleBar } from "../chrome/TitleBar.tsx";
import { DownloadQuestion } from "../downloads/DownloadQuestion.tsx";
import { QuitDialog } from "../quit/QuitDialog.tsx";
import { TelemetryQuestion } from "../telemetry/Telemetry.tsx";
import { SearchPopup } from "../search/SearchPopup.tsx";
import { SettingsDialog } from "../settings/SettingsDialog.tsx";
import { VersionBadge } from "../chrome/VersionBadge.tsx";
import { NewProjectDialog } from "./NewProjectDialog.tsx";
import { Onboarding } from "./Onboarding.tsx";
import {
  connectRecent,
  openProject,
  pickAndOpenProject,
  removeRecent,
  setPinned,
  useRecent,
  type RecentProject,
} from "./recent.ts";

/** Up to two letters standing for a project. */
function initials(name: string): string {
  const words = name.split(/[\s._-]+/).filter(Boolean);
  const letters = words.length > 1 ? `${words[0]?.[0] ?? ""}${words[1]?.[0] ?? ""}` : name.slice(0, 2);
  return letters.toUpperCase() || "?";
}

function ProjectRow({ project }: { project: RecentProject }) {
  const { t } = useTranslation();
  return (
    <li className="group relative">
      <button
        type="button"
        onClick={() => void openProject(project.path)}
        className="flex w-full cursor-default items-center gap-3 rounded-card py-2 pr-20 pl-3 text-left outline-none transition-colors duration-150 hover:bg-hover focus-visible:ring-2 focus-visible:ring-ring"
      >
        <span
          aria-hidden
          className={cn(
            "flex size-8 shrink-0 items-center justify-center rounded-control text-xs font-semibold",
            project.exists ? "bg-primary-soft text-primary" : "bg-active text-fg-subtle",
          )}
        >
          {initials(project.name)}
        </span>
        <span className="min-w-0 flex-1">
          <span className="flex items-center gap-1.5">
            <span className={cn("truncate text-[13px] font-medium", project.exists ? "text-fg" : "text-fg-muted")}>
              {project.name}
            </span>
            {project.pinned && <Pin aria-hidden size={12} className="shrink-0 text-fg-subtle" />}
            {!project.exists && <Badge tone="warning">{t("welcome.missing")}</Badge>}
          </span>
          <span className="block truncate text-xs text-fg-muted">{project.displayPath}</span>
        </span>
      </button>
      <div className="absolute top-1/2 right-2 flex -translate-y-1/2 gap-0.5 opacity-0 transition-opacity duration-150 group-focus-within:opacity-100 group-hover:opacity-100">
        <IconButton
          size="sm"
          label={project.pinned ? t("welcome.unpin") : t("welcome.pin")}
          icon={project.pinned ? <PinOff size={14} /> : <Pin size={14} />}
          onClick={() => void setPinned(project.path, !project.pinned)}
        />
        <IconButton
          size="sm"
          label={t("welcome.remove")}
          icon={<X size={14} />}
          onClick={() => void removeRecent(project.path)}
        />
      </div>
    </li>
  );
}

/** The window shown while no project is open: recent projects and ways to open one. */
export function Welcome() {
  const { t } = useTranslation();
  const { query, projects, loaded, setQuery } = useRecent();
  const [picking, setPicking] = useState(false);
  const [creating, setCreating] = useState(false);

  useEffect(() => {
    void connectRecent();
  }, []);

  const pick = async () => {
    setPicking(true);
    try {
      await pickAndOpenProject();
    } finally {
      setPicking(false);
    }
  };

  let content;
  if (!loaded) {
    content = null;
  } else if (projects.length > 0) {
    content = (
      <ul aria-label={t("welcome.recent")} className="flex flex-col gap-0.5 px-2 pb-4">
        {projects.map((project) => (
          <ProjectRow key={project.path} project={project} />
        ))}
      </ul>
    );
  } else if (query.trim()) {
    content = <Empty icon={<Search size={28} strokeWidth={1.5} />} title={t("welcome.noMatch", { query: query.trim() })} />;
  } else {
    content = (
      <Empty
        icon={<FolderOpen size={32} strokeWidth={1.5} />}
        title={t("welcome.empty")}
        description={t("welcome.emptyHint")}
        action={
          <Button variant="primary" loading={picking} onClick={() => void pick()}>
            {t("welcome.open")}
          </Button>
        }
      />
    );
  }

  return (
    <div className="flex h-full flex-col">
      <TitleBar title={t("welcome.title")} />
      <div className="flex min-h-0 flex-1">
        <aside className="flex w-52 shrink-0 flex-col gap-4 border-r border-border bg-chrome p-3">
          <div className="px-2 pt-2">
            <div className="flex items-center gap-2">
              <img src="/devforge-mark.png" alt="" width={32} height={32} className="shrink-0" />
              <span className="text-base font-semibold text-fg">{t("app.name")}</span>
            </div>
            <VersionBadge className="ml-0" />
          </div>
          <nav className="flex flex-col gap-0.5">
            <span
              aria-current="page"
              className="flex h-control-md items-center rounded-control bg-active px-2 text-[13px] font-medium text-fg"
            >
              {t("welcome.projects")}
            </span>
          </nav>
        </aside>
        <section className="flex min-w-0 flex-1 flex-col bg-surface">
          <div className="flex items-center gap-2 p-4 pb-3">
            <Input
              type="search"
              aria-label={t("welcome.search")}
              placeholder={t("welcome.search")}
              leading={<Search size={14} />}
              value={query}
              onValueChange={setQuery}
              className="flex-1"
            />
            <Button onClick={() => setCreating(true)}>{t("welcome.new")}</Button>
            <Button variant="primary" loading={picking} onClick={() => void pick()} aria-describedby="welcome-open-hint">
              {t("welcome.open")}
            </Button>
            <span id="welcome-open-hint" className="sr-only">
              {t("welcome.openHint")}
            </span>
          </div>
          <ScrollArea className="flex flex-1 flex-col">{content}</ScrollArea>
        </section>
      </div>
      <SettingsDialog />
      <SearchPopup />
      <QuitDialog />
      <DownloadQuestion />
      <TelemetryQuestion />
      <Onboarding />
      <NewProjectDialog open={creating} onOpenChange={setCreating} />
      <Toaster closeLabel={t("common.close")} />
    </div>
  );
}
