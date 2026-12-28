import { Button, Empty, IconButton, Input, Tabs } from "@devforge/ui";
import { Search } from "lucide-react";
import { createContext, useContext, useState, type ReactNode } from "react";

import { ListView, TableView, TreeView } from "./collections.tsx";
import { parseMarkdown, type Block, type Inline } from "./markdown.ts";
import type { ViewHost, ViewNode } from "./types.ts";

/** Search texts by the collection they filter. */
const Searches = createContext<{ query: (target: string) => string; set: (target: string, text: string) => void }>({
  query: () => "",
  set: () => {},
});

function InlineView({ nodes }: { nodes: Inline[] }) {
  return (
    <>
      {nodes.map((node, index) => {
        switch (node.kind) {
          case "text":
            return <span key={index}>{node.text}</span>;
          case "code":
            return (
              <code key={index} className="rounded-control bg-surface-2 px-1 font-mono text-[12px]">
                {node.text}
              </code>
            );
          case "strong":
            return (
              <strong key={index} className="font-semibold">
                <InlineView nodes={node.children} />
              </strong>
            );
          case "emphasis":
            return (
              <em key={index}>
                <InlineView nodes={node.children} />
              </em>
            );
          case "link":
            return (
              <a key={index} href={node.href} target="_blank" rel="noreferrer" className="text-primary hover:underline">
                <InlineView nodes={node.children} />
              </a>
            );
        }
      })}
    </>
  );
}

function MarkdownView({ text }: { text: string }) {
  const blocks: Block[] = parseMarkdown(text);
  return (
    <div className="flex flex-col gap-2 overflow-auto p-3 text-[13px] text-fg">
      {blocks.map((block, index) => {
        switch (block.kind) {
          case "heading":
            return (
              <div key={index} role="heading" aria-level={block.level} className={block.level === 1 ? "text-base font-semibold" : "font-semibold"}>
                <InlineView nodes={block.children} />
              </div>
            );
          case "paragraph":
            return (
              <p key={index} className="text-fg-muted">
                <InlineView nodes={block.children} />
              </p>
            );
          case "list": {
            const List = block.ordered ? "ol" : "ul";
            return (
              <List key={index} className={block.ordered ? "list-decimal pl-5 text-fg-muted" : "list-disc pl-5 text-fg-muted"}>
                {block.items.map((item, i) => (
                  <li key={i}>
                    <InlineView nodes={item} />
                  </li>
                ))}
              </List>
            );
          }
          case "code":
            return (
              <pre key={index} className="overflow-auto rounded-control bg-surface-2 p-2 font-mono text-[12px]">
                {block.text}
              </pre>
            );
        }
      })}
    </div>
  );
}

function TabsView({ host, tabs }: { host: ViewHost; tabs: { title: string; content: ViewNode }[] }) {
  const [current, setCurrent] = useState("0");
  const index = Number(current);
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <Tabs
        value={current}
        onValueChange={setCurrent}
        items={tabs.map((tab, i) => ({ value: String(i), label: host.text(tab.title) }))}
        className="px-2"
      />
      {tabs[index] && <Node host={host} node={tabs[index].content} />}
    </div>
  );
}

function SearchView({ host, target, placeholder }: { host: ViewHost; target: string; placeholder: string | null | undefined }) {
  const searches = useContext(Searches);
  const label = placeholder ? host.text(placeholder) : "";
  return (
    <div className="shrink-0 px-2 py-1.5">
      <Input
        size="sm"
        type="search"
        aria-label={label}
        placeholder={label}
        leading={<Search size={12} />}
        value={searches.query(target)}
        onValueChange={(text) => searches.set(target, text)}
      />
    </div>
  );
}

/** Bumped when the view's data changed. */
const Refresh = createContext(0);

function Node({ host, node }: { host: ViewHost; node: ViewNode }): ReactNode {
  const searches = useContext(Searches);
  const refresh = useContext(Refresh);
  switch (node.type) {
    case "column":
    case "row":
      return (
        <div className={node.type === "row" ? "flex min-h-0 min-w-0 flex-1 flex-row" : "flex min-h-0 min-w-0 flex-1 flex-col"}>
          {node.children.map((child, index) => (
            <Node key={index} host={host} node={child} />
          ))}
        </div>
      );
    case "tabs":
      return <TabsView host={host} tabs={node.tabs} />;
    case "toolbar":
      return (
        <div role="toolbar" className="flex h-8 shrink-0 items-center gap-0.5 border-b border-border px-1">
          {node.items.map((item, index) =>
            "action" in item ? (
              <IconButton
                key={index}
                size="sm"
                label={host.actionText(item.action)}
                icon={<span className="text-[11px] font-semibold">{host.actionText(item.action).charAt(0)}</span>}
                onClick={() => host.runAction(item.action)}
              />
            ) : (
              <span key={index} role="separator" className="mx-1 h-4 w-px bg-border" />
            ),
          )}
        </div>
      );
    case "search":
      return <SearchView host={host} target={node.target} placeholder={node.placeholder} />;
    case "list":
      return <ListView host={host} id={node.id} query={searches.query(node.id)} refresh={refresh} item={node.item} onSelect={node.onSelect} onActivate={node.onActivate} contextMenu={node.contextMenu} empty={node.empty} />;
    case "tree":
      return <TreeView host={host} id={node.id} query={searches.query(node.id)} refresh={refresh} item={node.item} onSelect={node.onSelect} onActivate={node.onActivate} onDrop={node.onDrop} multiple={node.multiple} keys={node.keys} reveal={node.reveal} contextMenu={node.contextMenu} empty={node.empty} />;
    case "table":
      return <TableView host={host} id={node.id} query={searches.query(node.id)} refresh={refresh} columns={node.columns} onSelect={node.onSelect} onActivate={node.onActivate} contextMenu={node.contextMenu} empty={node.empty} />;
    case "empty":
      return (
        <Empty
          className="flex-1"
          title={host.text(node.title)}
          description={node.description ? host.text(node.description) : undefined}
          action={
            node.action ? (
              <Button size="sm" variant="primary" onClick={() => host.runAction(node.action as string)}>
                {host.actionText(node.action)}
              </Button>
            ) : undefined
          }
        />
      );
    case "markdown":
      return <MarkdownView text={host.text(node.text)} />;
    case "progress": {
      const value = node.value ?? null;
      return (
        <div className="flex shrink-0 flex-col gap-1 px-3 py-2">
          {node.label && <span className="text-xs text-fg-muted">{host.text(node.label)}</span>}
          <div
            role="progressbar"
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={value === null ? undefined : Math.round(value * 100)}
            className="h-1 overflow-hidden rounded-full bg-active"
          >
            <div
              className={value === null ? "h-full w-1/3 animate-pulse bg-primary" : "h-full bg-primary transition-[width] duration-200"}
              style={value === null ? undefined : { width: `${Math.max(0, Math.min(1, value)) * 100}%` }}
            />
          </div>
        </div>
      );
    }
  }
}

/**
 * Draws a plugin's declarative view with the host's components. A new `refresh` value loads
 * the data of every collection again.
 */
export function ViewRenderer({ host, view, refresh = 0 }: { host: ViewHost; view: ViewNode; refresh?: number }) {
  const [queries, setQueries] = useState<ReadonlyMap<string, string>>(new Map());
  const searches = {
    query: (target: string) => queries.get(target) ?? "",
    set: (target: string, text: string) => setQueries((m) => new Map(m).set(target, text)),
  };
  return (
    <Searches.Provider value={searches}>
      <Refresh.Provider value={refresh}>
        <div className="flex h-full min-h-0 flex-col">
          <Node host={host} node={view} />
        </div>
      </Refresh.Provider>
    </Searches.Provider>
  );
}
