import { MenuBar } from "@devforge/ui";
import { useEffect } from "react";
import { useTranslation } from "react-i18next";

import { connectMenu, topMenus, useMainMenu } from "./menu.ts";

/** The main menu in the title bar, where the system has no menu bar of its own. */
export function AppMenu() {
  const { t } = useTranslation();
  const nodes = useMainMenu((state) => state.nodes);
  useEffect(() => {
    void connectMenu();
  }, []);
  if (nodes.length === 0) return null;
  return <MenuBar label={t("menu.main")} menus={topMenus(nodes, false)} className="ml-1" />;
}
