// The license page of the settings dialog: the edition the IDE runs as, and the ways the
// distribution offers to activate a license or to stop using it on this machine.

import { Badge, Button, Spinner, Tabs, toast } from "@devforge/ui";
import { Copy, ExternalLink } from "lucide-react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";

import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";
import { expired, pollStep, type PollStatus } from "../accounts/polling.ts";
import { openSettings } from "../settings/store.ts";
import { licenseCall, useLicense, type Step } from "./license.ts";

/** The settings dialog's page id for the license. */
export const LICENSE_PAGE = ":license";

interface SignIn {
  session: string;
  userCode: string;
  verificationUri: string;
  interval: number;
  expiresIn: number;
}

interface AccountLicense {
  licenseId: string;
  edition: string;
  holder: string;
  seats: number;
  used: number;
  expiresAt?: string | null;
}

type Tab = "account" | "key" | "offline";

const failed = (reason: unknown) => toast({ title: errorText(reason), tone: "danger" });

async function request<T>(method: string, params: unknown = null): Promise<T> {
  const client = await core();
  if (!client) throw new Error("no core");
  return client.request<T>(method, params);
}

const openUrl = (url: string) => void request("shell/openUrl", { url }).catch(failed);

/** A text to hand over, with a button that copies it. */
function Handover({ text }: { text: string }) {
  const { t } = useTranslation();
  return (
    <div className="space-y-1.5">
      <textarea readOnly value={text} rows={4} className="w-full resize-none rounded-control border border-border bg-surface px-2 py-1.5 font-mono text-xs text-fg outline-none" />
      <Button size="sm" variant="ghost" onClick={() => void navigator.clipboard.writeText(text)}>
        <Copy className="size-3.5" />
        {t("license.copy")}
      </Button>
    </div>
  );
}

function Pasted({ value, onChange, label }: { value: string; onChange: (value: string) => void; label: string }) {
  return (
    <textarea
      value={value}
      onChange={(event) => onChange(event.target.value)}
      aria-label={label}
      placeholder={label}
      rows={4}
      spellCheck={false}
      className="w-full resize-none rounded-control border border-border bg-surface px-2 py-1.5 font-mono text-xs text-fg outline-none focus-visible:ring-2 focus-visible:ring-ring"
    />
  );
}

/** Signing in to the account, then leasing one of its licenses (or starting the trial). */
function AccountTab({ trial, busy, run }: { trial: boolean; busy: boolean; run: (work: () => Promise<unknown>) => Promise<void> }) {
  const { t } = useTranslation();
  const [signIn, setSignIn] = useState<SignIn | null>(null);
  const [licenses, setLicenses] = useState<AccountLicense[] | null>(null);
  const polling = useRef(0);
  useEffect(() => () => void polling.current++, []);

  const list = async () => setLicenses((await licenseCall<{ licenses: AccountLicense[] }>("licenses")).licenses);

  const start = () =>
    run(async () => {
      const started = await licenseCall<SignIn>("signIn.start");
      setSignIn(started);
      openUrl(started.verificationUri);
      const at = ++polling.current;
      const begun = Date.now();
      let wait = started.interval;
      try {
        for (;;) {
          await new Promise((resolve) => setTimeout(resolve, wait * 1000));
          if (at !== polling.current) return;
          if (expired(begun, started.expiresIn, Date.now())) {
            toast({ title: t("license.signInExpired"), tone: "warning" });
            return;
          }
          const answer = await licenseCall<{ status: PollStatus }>("signIn.poll", { session: started.session });
          if (at !== polling.current) return;
          const step = pollStep(answer.status, wait);
          if ("wait" in step) {
            wait = step.wait;
            continue;
          }
          if (step.outcome === "done") await list();
          else toast({ title: t(step.outcome === "denied" ? "license.signInDenied" : "license.signInExpired"), tone: "warning" });
          return;
        }
      } finally {
        setSignIn(null);
      }
    });

  if (signIn) {
    return (
      <div className="space-y-2">
        <p className="text-fg-muted">{t("license.enterCode")}</p>
        <div className="flex items-center gap-2">
          <code className="rounded-control bg-surface px-3 py-1.5 font-mono text-lg tracking-widest text-fg">{signIn.userCode}</code>
          <Button size="sm" variant="ghost" onClick={() => void navigator.clipboard.writeText(signIn.userCode)}>
            <Copy className="size-3.5" />
            {t("license.copy")}
          </Button>
          <Button size="sm" variant="ghost" onClick={() => openUrl(signIn.verificationUri)}>
            <ExternalLink className="size-3.5" />
            {t("license.openPage")}
          </Button>
        </div>
        <div className="flex items-center gap-2 text-fg-subtle">
          <Spinner className="size-3.5" />
          {t("license.waiting")}
        </div>
      </div>
    );
  }
  if (!licenses) {
    return (
      <div className="space-y-2">
        <p className="text-fg-muted">{t("license.accountHint")}</p>
        <Button variant="primary" disabled={busy} onClick={() => void start()}>
          {t("license.signIn")}
        </Button>
      </div>
    );
  }
  return (
    <div className="space-y-3">
      {licenses.length === 0 ? (
        <p className="text-fg-muted">{t("license.noLicenses")}</p>
      ) : (
        <ul className="divide-y divide-border rounded-card border border-border">
          {licenses.map((license) => (
            <li key={license.licenseId} className="flex items-center gap-3 px-3 py-2">
              <div className="min-w-0 flex-1">
                <div className="truncate font-medium text-fg">{license.holder}</div>
                <div className="truncate text-xs text-fg-muted">
                  {t("license.seats", { id: license.licenseId, used: license.used, seats: license.seats })}
                </div>
              </div>
              {/* Also with every seat taken: one may be this machine's, and the service says when none is. */}
              <Button size="sm" disabled={busy} onClick={() => void run(async () => (await licenseCall("lease", { licenseId: license.licenseId }), await list()))}>
                {t("license.activateHere")}
              </Button>
            </li>
          ))}
        </ul>
      )}
      <div className="flex gap-2">
        {trial && (
          <Button variant="ghost" disabled={busy} onClick={() => void run(() => licenseCall("trial"))}>
            {t("license.startTrial")}
          </Button>
        )}
        <Button variant="ghost" disabled={busy} onClick={() => void run(async () => (await licenseCall("signOut"), setLicenses(null)))}>
          {t("license.signOut")}
        </Button>
      </div>
    </div>
  );
}

/** A pasted key, or a license file. */
function KeyTab({ file, busy, run }: { file: boolean; busy: boolean; run: (work: () => Promise<unknown>) => Promise<void> }) {
  const { t } = useTranslation();
  const [key, setKey] = useState("");
  const choose = () =>
    run(async () => {
      const picked = await request<{ path: string } | null>("license/pickFile");
      if (picked) await licenseCall("file", { path: picked.path });
    });
  return (
    <div className="space-y-2">
      <Pasted value={key} onChange={setKey} label={t("license.keyHint")} />
      <div className="flex gap-2">
        <Button variant="primary" disabled={busy || !key.trim()} onClick={() => void run(async () => (await licenseCall("key", { key: key.trim() }), setKey("")))}>
          {t("license.activate")}
        </Button>
        {file && (
          <Button variant="ghost" disabled={busy} onClick={() => void choose()}>
            {t("license.chooseFile")}
          </Button>
        )}
      </div>
    </div>
  );
}

/** For machines that never reach the service: a request to carry out, a response to bring back. */
function OfflineTab({ busy, run }: { busy: boolean; run: (work: () => Promise<unknown>) => Promise<void> }) {
  const { t } = useTranslation();
  const [request, setRequest] = useState<string | null>(null);
  const [response, setResponse] = useState("");
  return (
    <div className="space-y-3">
      <p className="text-fg-muted">{t("license.offlineHint")}</p>
      {request ? (
        <Handover text={request} />
      ) : (
        <Button disabled={busy} onClick={() => void run(async () => setRequest((await licenseCall<{ request: string }>("offline.request")).request))}>
          {t("license.makeRequest")}
        </Button>
      )}
      <Pasted value={response} onChange={setResponse} label={t("license.responseHint")} />
      <Button variant="primary" disabled={busy || !response.trim()} onClick={() => void run(async () => (await licenseCall("offline.response", { response: response.trim() }), setResponse("")))}>
        {t("license.activate")}
      </Button>
    </div>
  );
}

export function LicensePage() {
  const { t, i18n } = useTranslation();
  const license = useLicense();
  const [busy, setBusy] = useState(false);
  const [tab, setTab] = useState<Tab>("account");
  const [notice, setNotice] = useState<string | null>(null);

  const run = async (work: () => Promise<unknown>) => {
    setBusy(true);
    try {
      await work();
    } catch (reason) {
      failed(reason);
    } finally {
      setBusy(false);
    }
  };

  if (!license) {
    return (
      <div className="flex h-40 items-center justify-center">
        <Spinner className="size-4" />
      </div>
    );
  }
  const offers = (step: Step) => license.steps.includes(step);
  const tabs: { value: Tab; label: ReactNode }[] = [];
  if (offers("account")) tabs.push({ value: "account", label: t("license.tabAccount") });
  if (offers("key") || offers("file")) tabs.push({ value: "key", label: t("license.tabKey") });
  if (offers("offline")) tabs.push({ value: "offline", label: t("license.tabOffline") });
  const shown = tabs.some((item) => item.value === tab) ? tab : tabs[0]?.value;
  const expires = license.expiresMs === null ? null : new Intl.DateTimeFormat(i18n.language, { dateStyle: "medium" }).format(license.expiresMs);
  const deactivate = () =>
    run(async () => {
      const answer = await licenseCall<{ notice?: string | null } | null>("deactivate");
      setNotice(answer?.notice ?? null);
    });

  return (
    <div className="space-y-4 py-4 text-[13px]">
      <h3 className="text-sm font-semibold text-fg">{t("license.title")}</h3>
      <div className="flex items-center gap-3 rounded-card border border-border bg-surface-2 p-3">
        <div className="min-w-0 flex-1 space-y-0.5">
          <div className="flex items-center gap-2 font-medium text-fg">
            {t(`license.edition.${license.edition}`)}
            {busy && <Spinner className="size-3.5" />}
          </div>
          {license.licensee && <div className="text-fg-muted">{t("license.licensedTo", { name: license.licensee })}</div>}
          {expires && <div className="text-fg-muted">{t("license.expires", { date: expires })}</div>}
        </div>
        {license.edition !== "community" && offers("deactivate") && (
          <Button variant="ghost" disabled={busy} onClick={() => void deactivate()}>
            {t("license.deactivate")}
          </Button>
        )}
      </div>
      {notice && (
        <div className="space-y-1.5">
          <Badge tone="warning">{t("license.noticeTitle")}</Badge>
          <p className="text-fg-muted">{t("license.noticeHint")}</p>
          <Handover text={notice} />
        </div>
      )}
      {license.steps.length === 0 ? (
        <p className="text-fg-muted">{t("license.communityOnly")}</p>
      ) : (
        shown && (
          <Tabs value={shown} onValueChange={setTab} items={tabs} aria-label={t("license.ways")}>
            <div className="pt-3">
              {shown === "account" && <AccountTab trial={offers("trial")} busy={busy} run={run} />}
              {shown === "key" && <KeyTab file={offers("file")} busy={busy} run={run} />}
              {shown === "offline" && <OfflineTab busy={busy} run={run} />}
            </div>
          </Tabs>
        )
      )}
    </div>
  );
}

/** Opens the settings dialog on the license page when the core asks (the License menu entry). */
export async function connectLicensePage(): Promise<void> {
  const client = await core();
  client?.subscribe("license/open", () => openSettings(LICENSE_PAGE));
}
