import { Empty, Toaster } from "@devforge/ui";
import { FolderOpen } from "lucide-react";
import { useTranslation } from "react-i18next";

import { TitleBar } from "./chrome/TitleBar.tsx";

export function App() {
  const { t } = useTranslation();
  return (
    <div className="flex h-full flex-col">
      <TitleBar />
      <main className="flex flex-1 items-center justify-center bg-bg">
        <Empty icon={<FolderOpen size={32} strokeWidth={1.5} />} title={t("app.empty")} description={t("app.emptyHint")} />
      </main>
      <Toaster closeLabel={t("common.close")} />
    </div>
  );
}
