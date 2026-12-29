import { Toaster } from "@devforge/ui";
import { useTranslation } from "react-i18next";

import { boot, type ProjectInfo } from "./boot.ts";
import { ClipboardPopup } from "./clipboard/ClipboardPopup.tsx";
import { CompareDialogs } from "./compare/CompareDialogs.tsx";
import { DiffDialog } from "./diff/DiffDialog.tsx";
import { CodePictureDialog } from "./codePicture/CodePicture.tsx";
import { MacrosDialog } from "./macros/MacrosDialog.tsx";
import { ModeChips } from "./macros/ModeChips.tsx";
import { MergeDialog } from "./merge/MergeDialog.tsx";
import { EditorArea } from "./editor/EditorArea.tsx";
import { FileStructure } from "./editor/FileStructure.tsx";
import { HierarchyView } from "./editor/HierarchyView.tsx";
import { GenerateChooser } from "./editor/GenerateChooser.tsx";
import { PlacePicker } from "./editor/PlacePicker.tsx";
import { ChangePopup } from "./editor/ChangePopup.tsx";
import { ColorPopup } from "./editor/ColorPopup.tsx";
import { ContextMenuHost } from "./chrome/contextMenu.tsx";
import { FileDialogs } from "./files/FileDialogs.tsx";
import { ExtractDialog } from "./editor/ExtractDialog.tsx";
import { InlineDialog } from "./editor/InlineDialog.tsx";
import { MembersDialog } from "./editor/MembersDialog.tsx";
import { MoveDialog } from "./editor/MoveDialog.tsx";
import { QuickFixMenu } from "./editor/QuickFixMenu.tsx";
import { EditPrompt } from "./ai/EditPrompt.tsx";
import { SafeDeleteDialog } from "./editor/SafeDeleteDialog.tsx";
import { SignatureDialog } from "./editor/SignatureDialog.tsx";
import { RenameBox } from "./editor/RenameBox.tsx";
import { DownloadQuestion } from "./downloads/DownloadQuestion.tsx";
import { QuitDialog } from "./quit/QuitDialog.tsx";
import { TelemetryQuestion } from "./telemetry/Telemetry.tsx";
import { RefactorPreview } from "./refactor/RefactorPreview.tsx";
import { ConnectionLost } from "./remote/ConnectionLost.tsx";
import { ProjectFrames } from "./projects/ProjectFrames.tsx";
import { PasteDialog } from "./run/PasteDialog.tsx";
import { NoSdkDialog } from "./run/NoSdkDialog.tsx";
import { RunConfigurationsDialog } from "./run/RunConfigurationsDialog.tsx";
import { RunWidget } from "./run/RunWidget.tsx";
import { FindInFiles } from "./search/FindInFiles.tsx";
import { SearchPopup } from "./search/SearchPopup.tsx";
import { OpenWithDialog } from "./editor/OpenWith.tsx";
import { ScratchPopup } from "./scratches/ScratchPopup.tsx";
import { VisitedPopup } from "./visited/VisitedPopup.tsx";
import { SettingsDialog } from "./settings/SettingsDialog.tsx";
import { Workbench } from "./workbench/Workbench.tsx";

/** A project's window. */
export function App({ project }: { project: ProjectInfo }) {
  const { t } = useTranslation();
  return (
    <>
      <Workbench title={project.name} host={boot().remote} actions={<><ModeChips /><RunWidget /></>}>
        <EditorArea />
      </Workbench>
      <SettingsDialog />
      <NoSdkDialog />
      <CompareDialogs />
      <DiffDialog />
      <OpenWithDialog />
      <ScratchPopup />
      <MergeDialog />
      <RefactorPreview />
      <RenameBox />
      <MoveDialog />
      <ExtractDialog />
      <InlineDialog />
      <SignatureDialog />
      <SafeDeleteDialog />
      <QuickFixMenu />
      <EditPrompt />
      <MembersDialog />
      <ContextMenuHost />
      <FileDialogs />
      <SearchPopup />
      <VisitedPopup />
      <ClipboardPopup />
      <FindInFiles />
      <FileStructure />
      <PlacePicker />
      <ChangePopup />
      <ColorPopup />
      <GenerateChooser />
      <HierarchyView />
      <RunConfigurationsDialog />
      <PasteDialog />
      <MacrosDialog />
      <CodePictureDialog />
      <QuitDialog />
      <DownloadQuestion />
      <TelemetryQuestion />
      <ConnectionLost />
      <ProjectFrames />
      <Toaster closeLabel={t("common.close")} />
    </>
  );
}
