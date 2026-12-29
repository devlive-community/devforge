// Asks before a third-party program is downloaded (download_consent.rs): what for, how large,
// and, folded away, its version, source and licence. The window in use shows the question.
import { Button, Checkbox, Modal, toast } from "@devforge/ui";
import { ChevronDown, ChevronRight } from "lucide-react";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { create } from "zustand";

import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";
import { loadNamespaces, pluginText } from "../i18n.ts";
import { openSettings } from "../settings/store.ts";
import { sizeText } from "../sizes.ts";

interface Component {
  name: string;
  version: string | null;
  license: string | null;
  /** A text of the plugin. */
  why: string | null;
  size: number | null;
  /** The setting that names one of the user's own instead. */
  setting: string | null;
  from: string[];
}

interface Question {
  id: number;
  plugin: string;
  /** Its name, a text of the plugin. */
  name: string;
  components: Component[];
}

const useQuestions = create<{ waiting: Question[] }>()(() => ({ waiting: [] }));

export async function connectDownloadQuestion(): Promise<void> {
  const client = await core();
  if (!client) return;
  // The texts are there before the question shows.
  const show = async (waiting: Question[]) => {
    if (waiting.length > 0) {
      await loadNamespaces(client, [...new Set(waiting.map((one) => one.plugin))]).catch(() => undefined);
    }
    useQuestions.setState({ waiting });
  };
  client.subscribe("downloads/asked", (params) => void show(params as Question[]));
  // Those asked before this window opened; a core that never asks has none.
  await client.request<Question[]>("downloads/pending").then(show, () => undefined);
}

/** Whether this window was in use since `question` came up. */
function useInUse(question: number | undefined): boolean {
  const [seen, setSeen] = useState<number | null>(null);
  useEffect(() => {
    if (question === undefined) return;
    const look = () => document.hasFocus() && setSeen(question);
    look();
    window.addEventListener("focus", look);
    return () => window.removeEventListener("focus", look);
  }, [question]);
  return question !== undefined && seen === question;
}

function Details({ component }: { component: Component }) {
  const { t } = useTranslation();
  const rows = [
    ["version", component.version],
    ["from", component.from.join(", ")],
    ["license", component.license],
  ] as const;
  return (
    <dl data-selectable className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-xs">
      {rows.map(([key, value]) => (
        <div key={key} className="contents">
          <dt className="text-fg-subtle">{t(`downloads.${key}`)}</dt>
          <dd className="text-fg-muted [overflow-wrap:anywhere]">{value || t("downloads.unknown")}</dd>
        </div>
      ))}
    </dl>
  );
}

function Asking({ question }: { question: Question }) {
  const { t } = useTranslation();
  const { components, plugin } = question;
  const [chosen, setChosen] = useState(() => components.map(() => true));
  const [details, setDetails] = useState(false);
  const [always, setAlways] = useState(false);
  const [busy, setBusy] = useState(false);
  const several = components.length > 1;
  const setting = components.find((one) => one.setting)?.setting;
  const answer = async (allowed: boolean[], more = false) => {
    setBusy(true);
    try {
      await (await core())?.request("downloads/answer", { id: question.id, allowed, always: more });
      return true;
    } catch (reason) {
      toast({ title: errorText(reason), tone: "danger" });
      return false;
    } finally {
      setBusy(false);
    }
  };
  const none = components.map(() => false);
  const own = async () => {
    const pages = await (await core())?.request<{ id: string; plugin: string }[]>("settings/pages").catch(() => []);
    if (await answer(none)) openSettings(pages?.find((page) => page.plugin === plugin)?.id ?? null);
  };
  const Fold = details ? ChevronDown : ChevronRight;
  return (
    <Modal
      open
      onOpenChange={(open) => !open && void answer(none)}
      title={t("downloads.title", { count: components.length })}
      description={t("downloads.by", { plugin: pluginText(plugin, question.name), count: components.length })}
      closeLabel={t("common.close")}
      busy={busy}
      // A stray click or key is no answer.
      dismissible={false}
      footer={
        <>
          {setting && (
            <Button variant="ghost" disabled={busy} onClick={() => void own()}>
              {t("downloads.own")}
            </Button>
          )}
          <Button variant="outline" disabled={busy} onClick={() => void answer(none)}>
            {t("downloads.no")}
          </Button>
          <Button variant="primary" loading={busy} disabled={!chosen.includes(true)} onClick={() => void answer(chosen, always)}>
            {t("downloads.yes")}
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-3">
        <ul className="flex flex-col gap-3">
          {components.map((component, at) => {
            const size = component.size === null ? t("downloads.sizeUnknown") : sizeText(component.size);
            const why = component.why ? pluginText(plugin, component.why) : undefined;
            return (
              <li key={component.name} className="flex flex-col gap-2">
                {several ? (
                  <Checkbox
                    checked={chosen[at] ?? false}
                    onCheckedChange={(on) => setChosen(chosen.map((one, i) => (i === at ? on : one)))}
                    label={`${component.name} · ${size}`}
                    description={why}
                    disabled={busy}
                  />
                ) : (
                  <div>
                    <div className="text-[13px] text-fg">{`${component.name} · ${size}`}</div>
                    {why && <div className="mt-0.5 text-xs text-fg-muted">{why}</div>}
                  </div>
                )}
              </li>
            );
          })}
        </ul>
        <button type="button" aria-expanded={details} onClick={() => setDetails(!details)} className="flex items-center gap-1 self-start text-xs text-fg-muted hover:text-fg">
          <Fold size={12} />
          {t("downloads.more")}
        </button>
        {details &&
          components.map((component) => (
            <div key={component.name} className="rounded-control bg-hover p-2">
              {several && <div className="mb-1 text-xs text-fg">{component.name}</div>}
              <Details component={component} />
            </div>
          ))}
        <Checkbox checked={always} onCheckedChange={setAlways} label={t("downloads.always")} disabled={busy} />
      </div>
    </Modal>
  );
}

export function DownloadQuestion() {
  const question = useQuestions((state) => state.waiting[0]);
  const inUse = useInUse(question?.id);
  return question && inUse ? <Asking key={question.id} question={question} /> : null;
}
