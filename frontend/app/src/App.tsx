import { Empty, Toaster } from "@devforge/ui";
import { FolderOpen } from "lucide-react";
import { useTranslation } from "react-i18next";

import { Workbench } from "./workbench/Workbench.tsx";

export function App() {
  const { t } = useTranslation();
  return (
    <>
      <Workbench>
        <div className="flex flex-1 items-center justify-center">
          <Empty icon={<FolderOpen size={32} strokeWidth={1.5} />} title={t("app.empty")} description={t("app.emptyHint")} />
        </div>
      </Workbench>
      <Toaster closeLabel={t("common.close")} />
    </>
  );
}
