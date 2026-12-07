import { useTranslation } from "react-i18next";

import { TitleBar } from "./chrome/TitleBar.tsx";

export function App() {
  const { t } = useTranslation();
  return (
    <div className="flex h-full flex-col">
      <TitleBar />
      <main className="flex flex-1 flex-col items-center justify-center gap-2 bg-bg p-8 text-center">
        <p className="text-base text-fg">{t("app.empty")}</p>
        <p className="max-w-md text-fg-muted">{t("app.emptyHint")}</p>
      </main>
    </div>
  );
}
