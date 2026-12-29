// The workspace's MCP servers: each with where it was set up, how it is reached and what became
// of it, and a way to connect it again. Opened with its list already fetched; fixed height,
// with a cover while servers connect.

import { Badge, Button, Empty, IconButton, Modal, ScrollArea, Spinner } from "@devforge/ui";
import { LogIn, LogOut, Plug, RefreshCw, Settings } from "lucide-react";
import { useTranslation } from "react-i18next";

import { errorMessage } from "../errors.ts";
import { openSettings } from "../settings/store.ts";
import { closeMcp, restartMcp, signIn, signOut, stopSignIn, useMcp, type McpServer } from "./mcpStore.ts";

const WANTS_SIGN_IN = "mcp.sign-in-required";

function State({ server }: { server: McpServer }) {
  const { t } = useTranslation();
  switch (server.state) {
    case "connected":
      return <Badge tone="success">{t("ai.mcp.connected", { count: server.tools.length })}</Badge>;
    case "failed":
      return server.error.code === WANTS_SIGN_IN ? <Badge tone="warning">{t("ai.mcp.wantsSignIn")}</Badge> : <Badge tone="danger">{t("ai.mcp.failed")}</Badge>;
    case "disabled":
      return <Badge>{t("ai.mcp.disabled")}</Badge>;
    default:
      return <Badge>{t("ai.mcp.idle")}</Badge>;
  }
}

function Row({ server, busy }: { server: McpServer; busy: boolean }) {
  const { t } = useTranslation();
  return (
    <div className="flex flex-col gap-1 rounded-md border border-border px-3 py-2">
      <div className="flex items-center gap-2">
        <span className="min-w-0 truncate font-medium text-fg">{server.name}</span>
        {server.kind ? <Badge>{server.kind}</Badge> : null}
        <Badge tone={server.origin === "project" ? "primary" : "neutral"}>{t(`ai.mcp.origins.${server.origin}` as never)}</Badge>
        <span className="flex-1" />
        <State server={server} />
        {server.state === "failed" && server.error.code === WANTS_SIGN_IN ? (
          <Button size="sm" disabled={busy} onClick={() => void signIn(server.name)}>
            <LogIn size={13} />
            {t("ai.mcp.signIn")}
          </Button>
        ) : null}
        {server.signedIn ? (
          <IconButton size="sm" label={t("ai.mcp.signOut")} icon={<LogOut size={13} />} disabled={busy} onClick={() => void signOut(server.name)} />
        ) : null}
        {server.kind && server.state !== "disabled" ? (
          <IconButton
            size="sm"
            label={t("ai.mcp.restart")}
            icon={<RefreshCw size={13} />}
            disabled={busy}
            onClick={() => void restartMcp(server.name)}
          />
        ) : null}
      </div>
      {server.state === "connected" ? (
        <p className="truncate text-xs text-fg-muted" title={server.tools.join(", ")}>
          {[
            server.server,
            server.resources ? t("ai.mcp.resources", { count: server.resources }) : null,
            server.prompts ? t("ai.mcp.prompts", { count: server.prompts }) : null,
            server.tools.join(", ") || t("ai.mcp.noTools"),
          ]
            .filter(Boolean)
            .join(" · ")}
        </p>
      ) : null}
      {server.state === "failed" ? (
        <p className={`text-xs break-words ${server.error.code === WANTS_SIGN_IN ? "text-fg-muted" : "text-danger"}`}>{errorMessage({ code: server.error.code, params: (server.error.params ?? {}) as never })}</p>
      ) : null}
    </div>
  );
}

export function McpDialog() {
  const { t } = useTranslation();
  const { servers, busy, signing } = useMcp();
  return (
    <Modal
      open={servers !== null}
      onOpenChange={(open) => !open && closeMcp()}
      title={t("ai.mcp.title")}
      description={t("ai.mcp.description")}
      closeLabel={t("common.close")}
      size="lg"
      footer={
        <>
          <Button
            variant="secondary"
            onClick={() => {
              closeMcp();
              openSettings("ai#tools");
            }}
          >
            <Settings size={14} />
            {t("ai.mcp.settings")}
          </Button>
          <Button disabled={busy || signing !== null || !servers?.length} onClick={() => void restartMcp()}>
            <RefreshCw size={14} />
            {t("ai.mcp.connectAll")}
          </Button>
        </>
      }
    >
      <div className="relative h-[360px]">
        <ScrollArea className="h-full">
          {servers && servers.length > 0 ? (
            <div className="flex flex-col gap-2 pr-2">
              {servers.map((server) => (
                <Row key={`${server.origin}:${server.name}`} server={server} busy={busy || signing !== null} />
              ))}
            </div>
          ) : (
            <Empty icon={<Plug size={24} strokeWidth={1.5} />} title={t("ai.mcp.emptyTitle")} description={t("ai.mcp.emptyHint")} />
          )}
        </ScrollArea>
        {busy ? (
          <div className="absolute inset-0 flex items-center justify-center gap-2 bg-surface/70 text-sm text-fg-muted">
            <Spinner />
            {t("ai.mcp.connecting")}
          </div>
        ) : signing !== null ? (
          <div className="absolute inset-0 flex flex-col items-center justify-center gap-3 bg-surface/90 text-sm text-fg-muted" role="status">
            <span className="flex items-center gap-2">
              <Spinner />
              {t("ai.mcp.signingIn", { server: signing })}
            </span>
            <Button variant="secondary" onClick={stopSignIn}>
              {t("common.cancel")}
            </Button>
          </div>
        ) : null}
      </div>
    </Modal>
  );
}
