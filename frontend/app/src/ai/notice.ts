// Telling a user who looks at something else that the agent ended or waits for an answer.

import i18next from "i18next";

import { core } from "../dfp.ts";
import { useSettings } from "../settings/store.ts";
import type { NoticeKind } from "./agentModel.ts";

/** Sends the system's notice about the session `title`, unless this window is looked at. */
export async function tell(kind: NoticeKind, title: string | undefined): Promise<void> {
  if (document.hasFocus() || useSettings.getState().values["ai.notify"] === false) return;
  const client = await core();
  // Only a sign: without it all is as it was.
  await client?.request("shell/notify", { title: i18next.t(`ai.agent.notice.${kind}`), body: title ?? "" }).catch(() => undefined);
}
