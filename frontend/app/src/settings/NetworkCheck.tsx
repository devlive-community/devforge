import { Button, Input } from "@devforge/ui";
import { CircleAlert, CircleCheck } from "lucide-react";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";

interface Probe {
  status: number;
  millis: number;
  proxy: string | null;
}

type Outcome = { ok: true; probe: Probe } | { ok: false; message: string };

/** An address and a button that checks the network settings (proxy, certificates) reach it. */
export function NetworkCheck({ value, disabled, onCommit }: { value: unknown; disabled: boolean; onCommit: (value: string) => void }) {
  const { t } = useTranslation();
  const [url, setUrl] = useState(typeof value === "string" ? value : "");
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<Outcome | null>(null);
  useEffect(() => setUrl(typeof value === "string" ? value : ""), [value]);

  const commit = () => {
    if (url.trim() && url !== value) onCommit(url.trim());
  };

  const check = async () => {
    commit();
    setBusy(true);
    setOutcome(null);
    try {
      const client = await core();
      if (!client) throw new Error("no core");
      const probe = await client.request<Probe>("network/check", { url: url.trim() });
      setOutcome({ ok: true, probe });
    } catch (reason) {
      setOutcome({ ok: false, message: errorText(reason) });
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="flex w-72 flex-col gap-1.5">
      <div className="flex gap-1.5">
        <Input
          value={url}
          onValueChange={setUrl}
          onBlur={commit}
          onKeyDown={(event) => {
            if (event.key === "Enter") void check();
          }}
          disabled={disabled}
          className="min-w-0 flex-1"
        />
        <Button onClick={() => void check()} loading={busy} disabled={busy || !url.trim()}>
          {t("settings.network.checkNow")}
        </Button>
      </div>
      {outcome && (
        <p role="status" className={`flex items-start gap-1 text-xs ${outcome.ok ? "text-success" : "text-danger"}`}>
          {outcome.ok ? <CircleCheck size={13} className="mt-px shrink-0" /> : <CircleAlert size={13} className="mt-px shrink-0" />}
          {outcome.ok
            ? outcome.probe.proxy
              ? t("settings.network.checkViaProxy", { status: outcome.probe.status, millis: outcome.probe.millis, proxy: outcome.probe.proxy })
              : t("settings.network.checkDirect", { status: outcome.probe.status, millis: outcome.probe.millis })
            : outcome.message}
        </p>
      )}
    </div>
  );
}
