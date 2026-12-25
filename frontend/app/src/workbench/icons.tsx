import {
  Activity,
  Bell,
  Bot,
  Bug,
  CircleDot,
  Cable,
  Container,
  Database,
  Folder,
  GitBranch,
  GitPullRequest,
  Globe,
  History,
  KeyRound,
  Languages,
  Leaf,
  ListTodo,
  ListTree,
  Package,
  Play,
  Search,
  ShieldAlert,
  Sparkles,
  SquareTerminal,
  TriangleAlert,
  Waypoints,
  Workflow,
  Wrench,
  type LucideIcon,
} from "lucide-react";

/** Icons a contribution may name. Plugin-supplied images arrive with plugin UI resources. */
const ICONS: Record<string, LucideIcon> = {
  activity: Activity,
  bell: Bell,
  bot: Bot,
  bug: Bug,
  cable: Cable,
  container: Container,
  database: Database,
  folder: Folder,
  "git-branch": GitBranch,
  "git-pull-request": GitPullRequest,
  globe: Globe,
  history: History,
  key: KeyRound,
  languages: Languages,
  leaf: Leaf,
  "circle-dot": CircleDot,
  "list-todo": ListTodo,
  "list-tree": ListTree,
  package: Package,
  play: Play,
  search: Search,
  "shield-alert": ShieldAlert,
  sparkles: Sparkles,
  terminal: SquareTerminal,
  "triangle-alert": TriangleAlert,
  waypoints: Waypoints,
  workflow: Workflow,
  wrench: Wrench,
};

/** The named icon, or the title's first letter. */
export function ToolWindowIcon({ name, title }: { name: string | null; title: string }) {
  const Icon = name ? ICONS[name] : undefined;
  if (Icon) return <Icon size={16} strokeWidth={1.75} />;
  return (
    <span aria-hidden className="text-xs font-semibold leading-none">
      {title.trim().charAt(0).toUpperCase() || "?"}
    </span>
  );
}
