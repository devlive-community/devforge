import { Button, Checkbox, Modal, Switch, toast } from "@devforge/ui";
import { FileText } from "lucide-react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { create } from "zustand";

import { boot } from "../boot.ts";
import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";

/**
 * `held`: the question waits while the first-run wizard may show; a welcome window holds it
 * until the wizard is done or not shown.
 */
const useAsking = create<{ open: boolean; held: boolean }>()(() => ({ open: false, held: boot().view.kind !== "project" }));

/** Lets the question show (after the first-run wizard), or holds it. */
export function holdTelemetryQuestion(held: boolean): void {
  useAsking.setState({ held });
}

async function call<T>(method: string, params: unknown = null): Promise<T> {
  const client = await core();
  if (!client) throw new Error("no core");
  return client.request<T>(method, params);
}

/** Asks the user once, in the first window that claims the question, whether to share. */
export async function connectTelemetry(): Promise<void> {
  try {
    if (await call<boolean>("telemetry/claim")) useAsking.setState({ open: true });
  } catch {
    // A core without telemetry asks nothing.
  }
}

/** What is collected, in the words both the question and the settings page use. */
function Collected() {
  const { t } = useTranslation();
  return (
    <ul className="list-disc space-y-1 pl-5 text-[13px] text-fg-muted">
      <li>{t("telemetry.collected.usage")}</li>
      <li>{t("telemetry.collected.crashes")}</li>
      <li>{t("telemetry.collected.never")}</li>
    </ul>
  );
}

/** The first-start question: share usage statistics and crash reports, or not. */
export function TelemetryQuestion() {
  const { t } = useTranslation();
  const open = useAsking((state) => state.open && !state.held);
  const [usage, setUsage] = useState(true);
  const [crashes, setCrashes] = useState(true);
  const [busy, setBusy] = useState(false);
  const answer = async (share: boolean) => {
    setBusy(true);
    try {
      await call("telemetry/answer", { usage: share && usage, crashes: share && crashes });
      useAsking.setState({ open: false });
    } catch (reason) {
      toast({ title: errorText(reason), tone: "danger" });
    } finally {
      setBusy(false);
    }
  };
  return (
    <Modal
      open={open}
      onOpenChange={(next) => !next && void answer(false)}
      title={t("telemetry.question.title")}
      closeLabel={t("common.close")}
      busy={busy}
      dismissible={false}
      footer={
        <div className="flex justify-end gap-2">
          <Button variant="ghost" onClick={() => void answer(false)} disabled={busy}>
            {t("telemetry.question.no")}
          </Button>
          <Button variant="primary" onClick={() => void answer(true)} loading={busy} disabled={!usage && !crashes}>
            {t("telemetry.question.yes")}
          </Button>
        </div>
      }
    >
      <div className="flex flex-col gap-3 text-[13px] text-fg">
        <p>{t("telemetry.question.body")}</p>
        <Collected />
        <Checkbox checked={usage} onCheckedChange={setUsage} label={t("settings.telemetry.usage")} />
        <Checkbox checked={crashes} onCheckedChange={setCrashes} label={t("settings.telemetry.crashes")} />
        <p className="text-xs text-fg-subtle">{t("telemetry.question.later")}</p>
      </div>
    </Modal>
  );
}

/** The usage switch, with a way to see the report as it would be sent now. */
export function TelemetryUsage({ value, disabled, onChange }: { value: unknown; disabled: boolean; onChange: (value: boolean) => void }) {
  const { t } = useTranslation();
  const [report, setReport] = useState<string | null>(null);
  const show = async () => {
    try {
      setReport(JSON.stringify(await call("telemetry/preview"), null, 2));
    } catch (reason) {
      toast({ title: errorText(reason), tone: "danger" });
    }
  };
  return (
    <div className="flex items-center gap-2">
      <Button size="sm" variant="ghost" onClick={() => void show()}>
        <FileText size={13} /> {t("telemetry.preview")}
      </Button>
      <Switch checked={value === true} disabled={disabled} onCheckedChange={onChange} />
      <Modal open={report !== null} onOpenChange={(next) => !next && setReport(null)} title={t("telemetry.preview")} closeLabel={t("common.close")} size="lg">
        <div className="flex flex-col gap-3">
          <Collected />
          <pre className="max-h-96 overflow-auto rounded-control bg-surface-2 p-3 font-mono text-xs text-fg">{report}</pre>
        </div>
      </Modal>
    </div>
  );
}
