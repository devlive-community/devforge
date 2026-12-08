import { Button, Checkbox, Modal, ScrollArea, toast } from "@devforge/ui";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

import { core } from "../dfp.ts";
import { errorText } from "../errors.ts";

interface CatalogPack {
  file: string;
  id: string;
  version: string;
  label: string;
  description: string | null;
  members: number;
}

interface PackageInfo {
  token: string;
  pack: { missing: string[] } | null;
}

async function call<T>(method: string, params: unknown): Promise<T> {
  const client = await core();
  if (!client) throw new Error("no core");
  return client.request<T>(method, params);
}

/** The first run: offers the packs of the catalog so the user starts with the stacks they work in. */
export function StackPicker() {
  const { t } = useTranslation();
  const [packs, setPacks] = useState<CatalogPack[] | null>(null);
  const [chosen, setChosen] = useState<Set<string>>(new Set());
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let live = true;
    void (async () => {
      try {
        const { offerStacks } = await call<{ offerStacks: boolean }>("onboarding/state", null);
        if (!offerStacks) return;
        const found = await call<{ packs: CatalogPack[] }>("plugins/catalog", null);
        if (live && found.packs.length > 0) setPacks(found.packs);
      } catch {
        // Nothing to offer: the welcome window works without it.
      }
    })();
    return () => {
      live = false;
    };
  }, []);

  const finish = async () => {
    await call("onboarding/finish", null).catch(() => {});
    setPacks(null);
  };

  const install = async () => {
    setBusy(true);
    let installed = 0;
    for (const pack of packs?.filter((p) => chosen.has(p.id)) ?? []) {
      try {
        const info = await call<PackageInfo>("plugins/inspect", { path: pack.file });
        if (info.pack && info.pack.missing.length > 0) {
          await call("plugins/discard", { token: info.token }).catch(() => {});
          toast({ title: t("onboarding.incomplete", { name: pack.label, plugins: info.pack.missing.join(", ") }), tone: "warning" });
          continue;
        }
        await call("plugins/install", { token: info.token });
        installed += 1;
      } catch (reason) {
        toast({ title: errorText(reason), tone: "danger" });
      }
    }
    if (installed > 0) toast({ title: t("onboarding.installed", { count: installed }), tone: "success" });
    setBusy(false);
    await finish();
  };

  if (!packs) return null;
  return (
    <Modal
      open
      onOpenChange={(next) => !next && !busy && void finish()}
      title={t("onboarding.title")}
      description={t("onboarding.description")}
      closeLabel={t("common.close")}
      size="md"
      busy={busy}
      footer={
        <>
          <Button variant="ghost" onClick={() => void finish()} disabled={busy}>
            {t("onboarding.skip")}
          </Button>
          <Button variant="primary" onClick={() => void install()} loading={busy} disabled={chosen.size === 0}>
            {t("onboarding.install", { count: chosen.size })}
          </Button>
        </>
      }
    >
      <ScrollArea className="max-h-[360px]">
        <ul className="flex flex-col gap-1 py-1">
          {packs.map((pack) => (
            <li key={pack.id} className="rounded-control px-2 py-2">
              <Checkbox
                checked={chosen.has(pack.id)}
                disabled={busy}
                onCheckedChange={(on) =>
                  setChosen((current) => {
                    const next = new Set(current);
                    if (on) next.add(pack.id);
                    else next.delete(pack.id);
                    return next;
                  })
                }
                label={pack.label}
                description={[pack.description, t("onboarding.members", { count: pack.members })].filter(Boolean).join(" · ")}
              />
            </li>
          ))}
        </ul>
      </ScrollArea>
    </Modal>
  );
}
