// A page with every component in its variants and states, for checking the light and dark
// themes by eye. Development only: the app opens it at `#/ui` in dev builds. The sample text
// is fixture data, not product copy, so it is not translated.

import { FolderOpen, Moon, Play, Plus, Search, Settings, Sun, Trash2 } from "lucide-react";
import { useState, type ReactNode } from "react";

import {
  Badge,
  Banner,
  Button,
  Card,
  Checkbox,
  Combobox,
  ConfirmDialog,
  Empty,
  IconButton,
  Input,
  Kbd,
  MenuBar,
  Modal,
  ScrollArea,
  Select,
  Spinner,
  Switch,
  Tabs,
  Textarea,
  Toaster,
  Tooltip,
  toast,
} from "../index.ts";

function Section({ title, children }: { title: string; children: ReactNode }) {
  return (
    <section className="grid gap-3">
      <h2 className="text-xs font-semibold tracking-wide text-fg-muted uppercase">{title}</h2>
      <div className="flex flex-wrap items-start gap-3">{children}</div>
    </section>
  );
}

const jdks = [
  { value: "21", label: "Temurin 21.0.5" },
  { value: "17", label: "Temurin 17.0.13" },
  { value: "11", label: "Corretto 11.0.25" },
  { value: "8", label: "Zulu 8 (unsupported)", disabled: true },
] as const;

export default function Gallery() {
  const [dark, setDark] = useState(() => document.documentElement.classList.contains("dark"));
  const [jdk, setJdk] = useState<string | null>("21");
  const [text, setText] = useState("");
  const [mainClass, setMainClass] = useState("com.example.App");
  const [checked, setChecked] = useState<boolean | "mixed">(true);
  const [on, setOn] = useState(true);
  const [tab, setTab] = useState("build");
  const [modal, setModal] = useState(false);
  const [confirm, setConfirm] = useState(false);
  const [busy, setBusy] = useState(false);

  const toggleTheme = () => {
    document.documentElement.classList.toggle("dark", !dark);
    setDark(!dark);
  };

  return (
    <ScrollArea className="h-full bg-bg">
      <div className="mx-auto grid max-w-4xl gap-8 p-8">
        <header className="flex items-center justify-between">
          <h1 className="text-base font-semibold text-fg">Components</h1>
          <IconButton
            label={dark ? "Light theme" : "Dark theme"}
            icon={dark ? <Sun size={16} /> : <Moon size={16} />}
            onClick={toggleTheme}
          />
        </header>

        <Section title="MenuBar">
          <MenuBar
            label="Main menu"
            menus={[
              {
                id: "file",
                label: "File",
                children: [
                  { kind: "item", id: "open", label: "Open…", shortcut: "Ctrl+O", onSelect: () => toast({ title: "Open" }) },
                  {
                    kind: "submenu",
                    id: "recent",
                    label: "Open Recent",
                    children: [
                      { kind: "item", id: "shop", label: "shop", onSelect: () => toast({ title: "shop" }) },
                      { kind: "item", id: "blog", label: "blog", onSelect: () => toast({ title: "blog" }) },
                    ],
                  },
                  { kind: "separator" },
                  { kind: "item", id: "close", label: "Close Project", disabled: true, onSelect: () => {} },
                ],
              },
              {
                id: "edit",
                label: "Edit",
                children: [
                  { kind: "item", id: "undo", label: "Undo", shortcut: "Ctrl+Z", onSelect: () => {} },
                  { kind: "item", id: "redo", label: "Redo", shortcut: "Ctrl+Y", onSelect: () => {} },
                ],
              },
            ]}
          />
        </Section>

        <Section title="Button">
          {(["primary", "secondary", "outline", "ghost", "danger"] as const).map((variant) => (
            <Button key={variant} variant={variant}>
              {variant}
            </Button>
          ))}
          <Button variant="primary" size="sm">
            <Play size={12} /> Run
          </Button>
          <Button size="lg">
            <Plus size={14} /> New project
          </Button>
          <Button variant="primary" loading>
            Building
          </Button>
          <Button disabled>Disabled</Button>
        </Section>

        <Section title="IconButton">
          <IconButton label="Open folder" icon={<FolderOpen size={16} />} />
          <IconButton label="Settings" icon={<Settings size={16} />} active />
          <IconButton label="Delete" size="sm" icon={<Trash2 size={14} />} />
          <IconButton label="Disabled" icon={<Search size={16} />} disabled />
        </Section>

        <Section title="Input">
          <Input className="w-56" placeholder="Search classes" leading={<Search size={14} />} value={text} onValueChange={setText} />
          <Input className="w-40" size="sm" placeholder="Small" />
          <Input className="w-40" invalid defaultValue="not a version" />
          <Input className="w-40" disabled defaultValue="Disabled" />
          <Textarea className="w-96" mono placeholder="-Xmx2g -XX:+UseG1GC" />
        </Section>

        <Section title="Select">
          <div className="w-56">
            <Select aria-label="JDK" value={jdk} onValueChange={setJdk} options={jdks} />
          </div>
          <div className="w-56">
            <Select aria-label="Empty" value={null} onValueChange={() => {}} options={jdks} placeholder="Choose a JDK" />
          </div>
          <div className="w-40">
            <Select aria-label="Small" size="sm" value="17" onValueChange={() => {}} options={jdks} />
          </div>
          <div className="w-40">
            <Select aria-label="Disabled" disabled value="11" onValueChange={() => {}} options={jdks} />
          </div>
        </Section>

        <Section title="Combobox">
          <div className="w-80">
            <Combobox
              aria-label="Main class"
              value={mainClass}
              onValueChange={setMainClass}
              options={[
                { value: "com.example.App", detail: "app" },
                { value: "com.example.tools.Migrate", detail: "tools" },
                { value: "org.demo.Main", detail: "demo" },
              ]}
              emptyText="Nothing to choose from"
            />
          </div>
        </Section>

        <Section title="Checkbox and Switch">
          <Checkbox checked={checked} onCheckedChange={setChecked} label="Build automatically" description="Compile on every save" />
          <Checkbox checked="mixed" onCheckedChange={() => setChecked(true)} label="Some modules" />
          <Checkbox checked={false} onCheckedChange={() => {}} label="Disabled" disabled />
          <Switch checked={on} onCheckedChange={setOn} label="Power save mode" />
          <Switch checked={!on} onCheckedChange={(value) => setOn(!value)} size="sm" label="Small" />
          <Switch checked onCheckedChange={() => {}} disabled label="Disabled" />
        </Section>

        <Section title="Tabs">
          <Card className="w-full">
            <Tabs
              aria-label="Tool windows"
              value={tab}
              onValueChange={setTab}
              items={[
                { value: "build", label: "Build" },
                { value: "run", label: "Run", icon: <Play size={12} /> },
                { value: "problems", label: <>Problems <Badge tone="danger">3</Badge></> },
                { value: "git", label: "Git", disabled: true },
              ]}
            >
              <div className="p-3 text-[13px] text-fg-muted">Panel: {tab}</div>
            </Tabs>
          </Card>
        </Section>

        <Section title="Card, Badge, Kbd, Spinner">
          <Card
            className="w-80"
            title="demo-service"
            description="Maven · Java 21"
            actions={<IconButton size="sm" label="Settings" icon={<Settings size={14} />} />}
          >
            <div className="flex flex-wrap gap-1.5">
              <Badge>neutral</Badge>
              <Badge tone="primary">primary</Badge>
              <Badge tone="success">indexed</Badge>
              <Badge tone="warning">outdated</Badge>
              <Badge tone="danger">failed</Badge>
            </div>
          </Card>
          <div className="grid gap-2 text-[13px] text-fg-muted">
            <span className="flex items-center gap-2">
              Search everywhere <Kbd keys={["⇧", "⇧"]} />
            </span>
            <span className="flex items-center gap-2">
              Find action <Kbd keys={["⌘", "⇧", "A"]} />
            </span>
            <span className="flex items-center gap-2">
              <Spinner /> Indexing…
            </span>
          </div>
        </Section>

        <Section title="Banner">
        <div className="overflow-hidden rounded-card border border-border">
          <Banner
            tone="warning"
            closeLabel="Close"
            onClose={() => undefined}
            actions={
              <>
                <Button size="sm" variant="primary">Download Temurin 21</Button>
                <Button size="sm">Choose…</Button>
              </>
            }
          >
            This project needs JDK 21, which is not installed.
          </Banner>
          <Banner tone="info">Indexing is paused while the project imports.</Banner>
          <Banner tone="danger" closeLabel="Close" onClose={() => undefined}>The build server stopped.</Banner>
        </div>
      </Section>

      <Section title="Tooltip">
          <Tooltip content="Builds the project incrementally">
            <Button>Hover me</Button>
          </Tooltip>
        </Section>

        <Section title="Empty">
          <Card className="w-full">
            <Empty
              icon={<FolderOpen size={28} />}
              title="No project is open"
              description="Open a folder to start, or create a new project from a template."
              action={<Button variant="primary">Open folder</Button>}
            />
          </Card>
        </Section>

        <Section title="Modal, ConfirmDialog, Toast">
          <Button onClick={() => setModal(true)}>Open modal</Button>
          <Button variant="danger" onClick={() => setConfirm(true)}>
            Delete…
          </Button>
          {(["info", "success", "warning", "danger"] as const).map((tone) => (
            <Button
              key={tone}
              variant="ghost"
              onClick={() =>
                toast({
                  tone,
                  title: `A ${tone} toast`,
                  description: "Details go here.",
                  ...(tone === "danger" ? { action: { label: "Show log", onClick: () => {} } } : {}),
                })
              }
            >
              {tone}
            </Button>
          ))}
        </Section>
      </div>

      <Modal
        open={modal}
        onOpenChange={setModal}
        title="Project structure"
        description="Settings of the open project."
        closeLabel="Close"
        footer={
          <>
            <Button onClick={() => setModal(false)}>Cancel</Button>
            <Button variant="primary" onClick={() => setModal(false)}>
              Apply
            </Button>
          </>
        }
      >
        <div className="grid gap-3">
          <Input placeholder="Project name" defaultValue="demo-service" />
          <Select aria-label="JDK" value={jdk} onValueChange={setJdk} options={jdks} />
        </div>
      </Modal>
      <ConfirmDialog
        open={confirm}
        onOpenChange={setConfirm}
        danger
        busy={busy}
        title="Delete demo-service?"
        message="The folder and everything in it move to the trash."
        confirmLabel="Delete"
        cancelLabel="Cancel"
        closeLabel="Close"
        onConfirm={() => {
          setBusy(true);
          setTimeout(() => {
            setBusy(false);
            setConfirm(false);
          }, 1200);
        }}
      />
      <Toaster closeLabel="Close" />
    </ScrollArea>
  );
}
