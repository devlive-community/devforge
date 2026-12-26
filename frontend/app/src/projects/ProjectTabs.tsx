import { ContextMenu, Tooltip, cn, type MenuEntry } from "@devforge/ui";
import { ChevronDown, X } from "lucide-react";
import { useState } from "react";
import { useTranslation } from "react-i18next";

import { boot } from "../boot.ts";
import { core } from "../dfp.ts";
import { pageLabel } from "../shell.ts";
import { addProject, removeProject, selectProject, useWindowProjects } from "./store.ts";

/** How many of the recent projects the menu offers. */
const RECENT = 8;

interface Recent {
  path: string;
  name: string;
}

/**
 * The projects of the window in its title bar: the name of the one there is, or a tab for each,
 * and a menu to add others.
 */
export function ProjectTabs({ title }: { title: string }) {
  const { t } = useTranslation();
  const { pages } = useWindowProjects();
  const [menu, setMenu] = useState<{ x: number; y: number; entries: MenuEntry[] } | null>(null);
  const own = pageLabel();
  if (boot().remote || boot().view.kind !== "project") {
    return (
      <span data-tauri-drag-region className="truncate px-1 font-medium text-fg">
        {title}
      </span>
    );
  }
  const open = async (button: HTMLElement) => {
    const { left, bottom } = button.getBoundingClientRect();
    const known = new Set(pages.map((page) => page.project.path));
    // The menu opens with all it has: the recent ones are asked for first.
    const recent = (await (await core())?.request<Recent[]>("recentProjects/list").catch(() => [])) ?? [];
    const offered = recent.filter((one) => !known.has(one.path)).slice(0, RECENT);
    const entries: MenuEntry[] = [{ kind: "item", id: "add", label: t("projects.add"), onSelect: () => void addProject() }];
    if (offered.length > 0) {
      entries.push({
        kind: "submenu", id: "recent", label: t("projects.addRecent"),
        children: offered.map((one) => ({ kind: "item", id: one.path, label: one.name, onSelect: () => void addProject(one.path) })),
      });
    }
    setMenu({ x: left, y: bottom + 4, entries });
  };
  const chevron = (
    <button
      type="button"
      aria-label={t("projects.menu")}
      aria-haspopup="menu"
      className="grid h-6 w-5 shrink-0 cursor-default place-items-center rounded-control text-fg-muted outline-none hover:bg-hover hover:text-fg focus-visible:ring-2 focus-visible:ring-ring"
      onClick={(event) => void open(event.currentTarget)}
    >
      <ChevronDown size={14} />
    </button>
  );
  return (
    <>
      {pages.length < 2 ? (
        <span data-tauri-drag-region className="truncate px-1 font-medium text-fg">
          {title}
        </span>
      ) : (
        <div role="tablist" aria-label={t("projects.label")} className="flex min-w-0 items-center gap-0.5">
          {pages.map((page) => {
            const active = page.label === own;
            return (
              <div key={page.label} className={cn("group flex h-7 min-w-0 items-center rounded-control", active ? "bg-active" : "hover:bg-hover")}>
                <Tooltip content={page.project.path}>
                  <button
                    type="button"
                    role="tab"
                    aria-selected={active}
                    className={cn("max-w-48 truncate rounded-control px-2 outline-none focus-visible:ring-2 focus-visible:ring-ring", active ? "font-medium text-fg" : "text-fg-muted")}
                    onClick={() => void selectProject(page.label)}
                  >
                    {page.project.name}
                  </button>
                </Tooltip>
                {!page.main && (
                  <button
                    type="button"
                    aria-label={t("projects.remove", { name: page.project.name })}
                    className="mr-1 grid size-4 shrink-0 place-items-center rounded-control text-fg-subtle outline-none hover:bg-hover hover:text-fg focus-visible:ring-2 focus-visible:ring-ring"
                    onClick={() => void removeProject(page.label)}
                  >
                    <X size={12} />
                  </button>
                )}
              </div>
            );
          })}
        </div>
      )}
      {chevron}
      {menu && <ContextMenu entries={menu.entries} at={{ x: menu.x, y: menu.y }} onClose={() => setMenu(null)} />}
    </>
  );
}
