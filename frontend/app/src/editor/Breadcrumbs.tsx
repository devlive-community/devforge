import type { OutlineNode } from "@devforge/editor";
import { ChevronRight } from "lucide-react";
import { Fragment } from "react";
import { useTranslation } from "react-i18next";

import { OutlineIcon } from "./OutlineIcon.tsx";

/** The declarations the cursor lies in, outermost first; choosing one goes to it. */
export function Breadcrumbs({ path, onGo }: { path: OutlineNode[]; onGo: (node: OutlineNode) => void }) {
  const { t } = useTranslation();
  return (
    <nav aria-label={t("editor.breadcrumbs")} className="flex h-6 shrink-0 items-center overflow-hidden border-t border-border bg-surface px-2 text-[12px] text-fg-muted">
      {path.map((node, index) => (
        <Fragment key={`${node.from}-${index}`}>
          {index > 0 && <ChevronRight size={12} className="mx-0.5 shrink-0 text-fg-subtle" aria-hidden="true" />}
          <button
            type="button"
            onClick={() => onGo(node)}
            title={node.detail ? `${node.name} ${node.detail}` : node.name}
            className="flex min-w-0 shrink items-center gap-1 rounded-control px-1 outline-none transition-colors duration-150 hover:text-fg focus-visible:text-fg"
          >
            <span className="shrink-0">
              <OutlineIcon kind={node.kind} size={12} />
            </span>
            <span className="truncate">{node.name}</span>
          </button>
        </Fragment>
      ))}
    </nav>
  );
}
