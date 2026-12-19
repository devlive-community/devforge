// The accounts page of the settings dialog: the user's sign-ins to services such as GitHub, kept
// by the plugins that know them; added with a code approved in the browser or with a token.

import { Button, Input, Spinner, toast } from "@devforge/ui";
import { Copy, ExternalLink } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";

import { core } from "../dfp.ts";
import { errorText, pluginErrorMessage } from "../errors.ts";
import { RequestFailed } from "@devforge/protocol";
import { loadNamespaces, pluginText } from "../i18n.ts";
import { expired, pollStep, type PollStatus } from "./polling.ts";

/** The settings dialog's page id for accounts; settings pages never take this form. */
export const ACCOUNTS_PAGE = ":accounts";

interface Provider {
  id: string;
  plugin: string;
  title: string;
  /** The service's address; the user gives one when there is none. */
  host: string | null;
}

interface Account {
  provider: string;
  id: string;
  host: string;
  login: string;
}

interface Methods {
  device: boolean;
  tokenPage: string | null;
}

interface DeviceStart {
  session: string;
  userCode: string;
  verificationUri: string;
  interval: number;
  expiresIn: number;
}

async function call<T>(method: string, params: unknown = null): Promise<T> {
  const client = await core();
  if (!client) throw new Error("no core");
  return client.request<T>(method, params);
}

function providerCall<T>(provider: string, method: string, params: Record<string, unknown> = {}): Promise<T> {
  return call<T>("accounts/call", { provider, method, params });
}

/** What went wrong, in the words of `plugin` (the provider's) when it has them. */
function failureText(plugin: string, reason: unknown): string {
  return reason instanceof RequestFailed ? pluginErrorMessage(plugin, reason.error) : errorText(reason);
}

const openUrl = (url: string) => void call("shell/openUrl", { url }).catch((reason: unknown) => toast({ title: errorText(reason), tone: "danger" }));

/** Adding an account of `provider`: its address when it has none, then a code or a token. */
function AddAccount({ provider, onDone, onCancel }: { provider: Provider; onDone: () => void; onCancel: () => void }) {
  const { t } = useTranslation();
  const [host, setHost] = useState(provider.host ?? "");
  const [methods, setMethods] = useState<Methods | null>(null);
  const [device, setDevice] = useState<DeviceStart | null>(null);
  const [token, setToken] = useState("");
  const [busy, setBusy] = useState(false);
  // Polling stops when the panel goes or the user cancels.
  const polling = useRef(0);

  useEffect(() => () => void polling.current++, []);

  const ask = useCallback(
    async (at: string) => {
      setBusy(true);
      try {
        setMethods(await providerCall<Methods>(provider.id, "signInMethods", { host: at }));
      } catch (reason) {
        toast({ title: failureText(provider.plugin, reason), tone: "danger" });
      } finally {
        setBusy(false);
      }
    },
    [provider.id],
  );

  useEffect(() => {
    if (provider.host) void ask(provider.host);
  }, [provider.host, ask]);

  const startDevice = async () => {
    setBusy(true);
    try {
      const started = await providerCall<DeviceStart>(provider.id, "deviceStart", { host });
      setDevice(started);
      openUrl(started.verificationUri);
      const run = ++polling.current;
      const begun = Date.now();
      let wait = started.interval;
      for (;;) {
        await new Promise((resolve) => setTimeout(resolve, wait * 1000));
        if (run !== polling.current) return;
        if (expired(begun, started.expiresIn, Date.now())) {
          toast({ title: t("accounts.expired"), tone: "warning" });
          break;
        }
        const answer = await providerCall<{ status: PollStatus }>(provider.id, "devicePoll", { session: started.session });
        if (run !== polling.current) return;
        const step = pollStep(answer.status, wait);
        if ("wait" in step) {
          wait = step.wait;
          continue;
        }
        if (step.outcome === "done") onDone();
        else toast({ title: t(step.outcome === "denied" ? "accounts.denied" : "accounts.expired"), tone: "warning" });
        break;
      }
      setDevice(null);
    } catch (reason) {
      setDevice(null);
      toast({ title: failureText(provider.plugin, reason), tone: "danger" });
    } finally {
      setBusy(false);
    }
  };

  const signInWithToken = async () => {
    setBusy(true);
    try {
      await providerCall(provider.id, "tokenSignIn", { host, token: token.trim() });
      onDone();
    } catch (reason) {
      toast({ title: failureText(provider.plugin, reason), tone: "danger" });
    } finally {
      setBusy(false);
    }
  };

  const title = pluginText(provider.plugin, provider.title);
  return (
    <div className="my-2 space-y-3 rounded-card border border-border bg-surface-2 p-3 text-[13px]">
      <div className="font-medium text-fg">{t("accounts.addTitle", { service: title })}</div>
      {!provider.host && (
        <div className="flex items-center gap-2">
          <Input
            value={host}
            onValueChange={setHost}
            placeholder={t("accounts.serverHint")}
            aria-label={t("accounts.server")}
            className="flex-1"
            onKeyDown={(event) => event.key === "Enter" && host.trim() && void ask(host)}
          />
          <Button disabled={!host.trim() || busy} onClick={() => void ask(host)}>
            {t("accounts.next")}
          </Button>
        </div>
      )}
      {busy && !methods && <Spinner className="size-4" />}
      {methods && device && (
        <div className="space-y-2">
          <p className="text-fg-muted">{t("accounts.enterCode")}</p>
          <div className="flex items-center gap-2">
            <code className="rounded-control bg-surface px-3 py-1.5 font-mono text-lg tracking-widest text-fg">{device.userCode}</code>
            <Button size="sm" variant="ghost" onClick={() => void navigator.clipboard.writeText(device.userCode)}>
              <Copy className="size-3.5" />
              {t("accounts.copy")}
            </Button>
            <Button size="sm" variant="ghost" onClick={() => openUrl(device.verificationUri)}>
              <ExternalLink className="size-3.5" />
              {t("accounts.openPage")}
            </Button>
          </div>
          <div className="flex items-center gap-2 text-fg-subtle">
            <Spinner className="size-3.5" />
            {t("accounts.waiting")}
          </div>
        </div>
      )}
      {methods && !device && (
        <div className="space-y-3">
          {methods.device && (
            <Button variant="primary" disabled={busy} onClick={() => void startDevice()}>
              {t("accounts.signInBrowser")}
            </Button>
          )}
          <div className="space-y-1.5">
            <div className="text-fg-muted">{methods.device ? t("accounts.orToken") : t("accounts.token")}</div>
            <div className="flex items-center gap-2">
              <Input
                type="password"
                value={token}
                onValueChange={setToken}
                aria-label={t("accounts.token")}
                className="flex-1"
                onKeyDown={(event) => event.key === "Enter" && token.trim() && void signInWithToken()}
              />
              <Button disabled={!token.trim() || busy} onClick={() => void signInWithToken()}>
                {t("accounts.signIn")}
              </Button>
            </div>
            {methods.tokenPage && (
              <Button size="sm" variant="ghost" onClick={() => openUrl(methods.tokenPage!)}>
                <ExternalLink className="size-3.5" />
                {t("accounts.makeToken")}
              </Button>
            )}
          </div>
        </div>
      )}
      <div className="flex justify-end">
        <Button
          size="sm"
          variant="ghost"
          onClick={() => {
            polling.current++;
            onCancel();
          }}
        >
          {t("common.cancel")}
        </Button>
      </div>
    </div>
  );
}

/** The accounts of every provider, each signed out from here, and a way to add more. */
export function AccountsPage() {
  const { t } = useTranslation();
  const [providers, setProviders] = useState<Provider[] | null>(null);
  const [accounts, setAccounts] = useState<Account[]>([]);
  const [adding, setAdding] = useState<Provider | null>(null);

  const load = useCallback(async () => {
    try {
      const [found, listed] = await Promise.all([call<Provider[]>("accounts/providers"), call<Account[]>("accounts/list")]);
      const client = await core();
      if (client) await loadNamespaces(client, [...new Set(found.map((p) => p.plugin))]);
      setProviders(found);
      setAccounts(listed);
    } catch (reason) {
      toast({ title: errorText(reason), tone: "danger" });
    }
  }, []);

  useEffect(() => void load(), [load]);

  const signOut = async (account: Account) => {
    try {
      await providerCall(account.provider, "signOut", { id: account.id });
    } catch (reason) {
      const plugin = providers?.find((p) => p.id === account.provider)?.plugin ?? "";
      toast({ title: failureText(plugin, reason), tone: "danger" });
    }
    await load();
  };

  if (!providers) {
    return (
      <div className="flex h-full items-center justify-center py-6">
        <Spinner className="size-4" />
      </div>
    );
  }
  const titleOf = (id: string) => {
    const provider = providers.find((p) => p.id === id);
    return provider ? pluginText(provider.plugin, provider.title) : id;
  };
  return (
    <div className="py-2 text-[13px]">
      <h3 className="py-2 text-sm font-semibold text-fg">{t("accounts.title")}</h3>
      {providers.length === 0 ? (
        <p className="py-4 text-fg-muted">{t("accounts.noProviders")}</p>
      ) : (
        <>
          {accounts.length === 0 ? (
            <p className="py-2 text-fg-muted">{t("accounts.none")}</p>
          ) : (
            <ul className="divide-y divide-border rounded-card border border-border">
              {accounts.map((account) => (
                <li key={`${account.provider}:${account.id}`} className="flex items-center gap-3 px-3 py-2">
                  <div className="min-w-0 flex-1">
                    <div className="truncate font-medium text-fg">{account.login}</div>
                    <div className="truncate text-xs text-fg-subtle">
                      {titleOf(account.provider)} · {account.host}
                    </div>
                  </div>
                  <Button size="sm" variant="ghost" onClick={() => void signOut(account)}>
                    {t("accounts.signOut")}
                  </Button>
                </li>
              ))}
            </ul>
          )}
          {adding ? (
            <AddAccount
              key={adding.id}
              provider={adding}
              onDone={() => {
                setAdding(null);
                void load();
              }}
              onCancel={() => setAdding(null)}
            />
          ) : (
            <div className="flex flex-wrap gap-2 pt-3">
              {providers.map((provider) => (
                <Button key={provider.id} size="sm" onClick={() => setAdding(provider)}>
                  {t("accounts.add", { service: pluginText(provider.plugin, provider.title) })}
                </Button>
              ))}
            </div>
          )}
        </>
      )}
    </div>
  );
}
