import { useQuery } from "@tanstack/react-query";
import { Link, useParams, useRouterState } from "@tanstack/react-router";
import { Activity, ArrowUpCircle, ChevronRight, Loader, Monitor, Moon, PanelLeft, Search, Sun } from "lucide-react";
import { type ReactNode, useEffect } from "react";
import { cycleAppearance } from "@/hooks/use-theme";
import { api } from "@/lib/api";
import { isTauri } from "@/lib/bridge";
import { useMachine } from "@/lib/machine";
import { useOps } from "@/lib/ops";
import { isMac } from "@/lib/platform";
import { setPrefs, usePrefs } from "@/lib/prefs";
import { useClones, useRepo, useService, useUpgrade } from "@/lib/queries";
import { toast } from "@/lib/toast";
import { getUi, setUi } from "@/lib/ui";
import { cn } from "@/lib/utils";
import { AppPicker } from "./app-picker";
import { Glyph } from "./glyph";
import { machineColor, machineIcon } from "./machine-switcher";
import { Shortcut } from "./shortcut";
import { Tooltip, TooltipContent, TooltipTrigger } from "./ui/tooltip";
import { skew } from "./upgrade-dialog";

/**
 * The macOS traffic lights sit centred 20px from the window top, x 18 to 70,
 * so the bar is 40px and everything in it shares their line.
 */
export const BAR = 40;
const LIGHTS = isMac ? 80 : 12;

const PAGES: Record<string, string> = {
  "/doctor": "Doctor",
  "/cleanup": "Cleanup",
  "/history": "History",
  "/trash": "Trash",
  "/disk": "Disk usage",
  "/settings": "Settings",
};

/**
 * The window's title bar, always there: where you are on the left, search in
 * the middle, what clove is doing on the right. All of it drags the window.
 */
/** Words beside a title-bar icon: shown only when the bar has room for them. */
const WIDE = "hidden @min-[1400px]:inline";

export function TitleBar() {
  const collapsed = usePrefs().sidebarCollapsed;
  return (
    <div
      data-tauri-drag-region
      // A container: in a narrow window the status items fall back to their icons.
      className="@container relative grid shrink-0 grid-cols-[1fr_auto_1fr] items-center gap-3 pr-3"
      style={{ height: BAR, paddingLeft: LIGHTS }}
    >
      {/* Stand-ins for the traffic lights when the UI runs in a browser. */}
      {!isTauri && isMac && (
        <span className="pointer-events-none absolute top-1/2 left-[18px] flex -translate-y-1/2 gap-2">
          {["#ff5f57", "#febc2e", "#28c840"].map((c) => (
            <span key={c} className="size-3 rounded-full" style={{ background: c }} />
          ))}
        </span>
      )}
      <div data-tauri-drag-region className="flex min-w-0 items-center gap-1.5">
        <BarButton
          label={collapsed ? "Expand sidebar" : "Collapse sidebar"}
          keys="mod+b"
          onClick={() => setPrefs({ sidebarCollapsed: !collapsed })}
        >
          <PanelLeft />
        </BarButton>
        <Crumbs />
      </div>
      <div data-tauri-drag-region className="flex min-w-0 items-center gap-1.5">
        <button
          type="button"
          onClick={() => setUi({ palette: true })}
          className="flex h-[26px] w-[clamp(180px,24vw,420px)] @min-[1000px]:w-[clamp(220px,32vw,420px)] items-center gap-2 rounded-md border border-sidebar-line bg-background/50 px-2.5 text-[12.5px] text-muted-foreground transition-colors hover:bg-background/80 hover:text-foreground"
        >
          <Search className="size-3.5 shrink-0" />
          <span className="flex-1 truncate text-left">Search or run a command</span>
          <Shortcut keys="mod+k" className="[&_kbd]:h-4 [&_kbd]:min-w-4 [&_kbd]:text-[10px]" />
        </button>
        <OpenHere />
      </div>
      <div data-tauri-drag-region className="flex min-w-0 items-center justify-end gap-3 whitespace-nowrap">
        <Upgrade />
        <Running />
        <Service />
        <AppearanceButton />
        <Version />
      </div>
    </div>
  );
}

/** Where you are: clove › repo › clone › page, each step a link back up. */
function Crumbs() {
  const path = useRouterState({ select: (s) => s.location.pathname });
  const params = useParams({ strict: false }) as { repoId?: string; clone?: string };
  const { repo } = useRepo(params.repoId);
  const machine = useMachine();
  const parts: ReactNode[] = [];
  if (repo) {
    parts.push(
      <Link key="r" to="/repo/$repoId" params={{ repoId: repo.id }} className={cn(CRUMB, "shrink-0")}>
        {repo.name}
      </Link>,
    );
  }
  if (params.clone) {
    parts.push(
      <span key="c" className="truncate font-mono text-[12px] text-foreground/80">
        {params.clone}
      </span>,
      <span key="p" className="shrink-0 text-foreground/80">
        {path.includes("/sessions/") ? "Agent sessions" : "Changes"}
      </span>,
    );
  }
  if (PAGES[path]) parts.push(<span key="p">{PAGES[path]}</span>);
  return (
    <nav aria-label="Location" className="flex min-w-0 items-center gap-1 text-[12.5px] text-muted-foreground">
      <Link to="/" className={cn(CRUMB, "flex shrink-0 items-center gap-1.5 font-medium text-foreground/90")}>
        <Glyph className="size-[15px]" />
        clove
      </Link>
      {machine && (
        <span className="flex shrink-0 items-center gap-1">
          <ChevronRight className="size-3 shrink-0 text-faint" />
          <MachineCrumb name={machine} />
        </span>
      )}
      {parts.map((p, i) => (
        <span
          key={(p as { key: string }).key ?? i}
          className={cn("flex items-center gap-1", (p as { key: string }).key === "c" ? "min-w-0" : "shrink-0")}
        >
          <ChevronRight className="size-3 shrink-0 text-faint" />
          {p}
        </span>
      ))}
    </nav>
  );
}

const CRUMB = "truncate rounded px-1 py-0.5 transition-colors hover:bg-foreground/[0.06] hover:text-foreground";

/** "Open in" for what's on screen: the open clone, else the repo's root. */
function OpenHere() {
  const params = useParams({ strict: false }) as { repoId?: string; clone?: string };
  const { repo } = useRepo(params.repoId);
  const clone = useClones(params.clone ? repo?.root : undefined).data?.find((c) => c.name === params.clone);
  const target = params.clone
    ? clone && { path: clone.path, name: clone.name }
    : repo && { path: repo.root, name: repo.name };
  return (
    <div className="flex shrink-0 items-center gap-1">
      <AppPicker kind="editor" target={target ?? null} />
      <AppPicker kind="terminal" target={target ?? null} />
    </div>
  );
}

/** Operations in flight, or once they're done, a way back to them; opens the activity panel. */
function Running() {
  const ops = useOps();
  const running = ops.filter((o) => o.status === "running");
  const failed = ops.some((o) => o.status === "error");
  if (running.length === 0) {
    if (ops.length === 0) return null;
    return (
      <span className="relative flex">
        <BarButton label="Recent activity" onClick={() => setUi({ activity: !getUi().activity })}>
          <Activity />
        </BarButton>
        {failed && (
          <span className="pointer-events-none absolute top-1 right-1 size-1.5 rounded-full bg-destructive ring-[1.5px] ring-sidebar" />
        )}
      </span>
    );
  }
  return (
    <button
      type="button"
      aria-label={`${running.length} running`}
      onClick={() => setUi({ activity: !getUi().activity })}
      className="flex shrink-0 items-center gap-1.5 rounded-md px-1.5 py-0.5 text-[12px] text-bottle transition-colors hover:bg-bottle-soft"
    >
      <Loader className="size-3 animate-spin [animation-duration:1.4s]" />
      {running.length}
      <span className={WIDE}>running</span>
    </button>
  );
}

/** A newer clove, one installed but not running, or a CLI on another version. */
function Upgrade() {
  const { data: s } = useUpgrade();
  const latest = s?.available && !s.restart_to ? s.latest?.version : undefined;
  useAnnounce(latest);
  if (!s) return null;
  const cli = skew(s);
  if (latest) {
    return (
      <Tooltip>
        <TooltipTrigger asChild>
          <button
            type="button"
            aria-label={`Update to v${latest}`}
            onClick={() => setUi({ upgrade: true })}
            className="update-pill flex shrink-0 items-center gap-1.5 rounded-full bg-bottle px-2.5 py-0.5 font-medium text-[12px] text-background shadow-sm transition-opacity hover:opacity-90"
          >
            <ArrowUpCircle className="size-3.5" />
            Update<span className={WIDE}> to v{latest}</span>
          </button>
        </TooltipTrigger>
        <TooltipContent side="bottom">clove v{latest} is out. See what's new and update.</TooltipContent>
      </Tooltip>
    );
  }
  const [label, tip] = s.restart_to
    ? [`restart for ${s.restart_to}`, `clove ${s.restart_to} is installed; this window still runs ${s.current}.`]
    : cli
      ? [`CLI ${cli}`, `The clove CLI is ${cli}, this app ${s.current}.`]
      : [null, null];
  if (!label) return null;
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <button
          type="button"
          aria-label={label}
          onClick={() => setUi({ upgrade: true })}
          className="flex shrink-0 items-center gap-1.5 rounded-md px-1.5 py-0.5 text-[12px] text-amber transition-colors hover:bg-amber/10"
        >
          <ArrowUpCircle className="size-3.5" />
          <span className={WIDE}>{label}</span>
        </button>
      </TooltipTrigger>
      <TooltipContent side="bottom">{tip}</TooltipContent>
    </Tooltip>
  );
}

let announced = false;

/** One toast per app launch while an update waits. */
function useAnnounce(version: string | undefined) {
  useEffect(() => {
    if (!version || announced) return;
    announced = true;
    toast(`clove v${version} is out`, {
      id: "update-available",
      duration: 15_000,
      action: { label: "See what's new", onClick: () => setUi({ upgrade: true }) },
    });
  }, [version]);
}

function Service() {
  const { data: on } = useService();
  if (on === undefined) return null;
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <Link
          to="/settings"
          aria-label={on ? "Service on" : "Service off"}
          className={cn(
            "flex shrink-0 items-center gap-1.5 rounded-md px-1.5 py-0.5 text-[12px] transition-colors hover:bg-foreground/[0.06]",
            on ? "text-muted-foreground" : "text-amber",
          )}
        >
          <span className={cn("size-1.5 rounded-full", on ? "bg-sage" : "bg-amber")} />
          <span className={WIDE}>{on ? "service on" : "service off"}</span>
        </Link>
      </TooltipTrigger>
      <TooltipContent side="bottom">
        {on
          ? "The background service keeps golden images fresh and prunes merged clones."
          : "The background service is off: golden images go stale until you refresh them."}
      </TooltipContent>
    </Tooltip>
  );
}

const APPEARANCE = {
  system: { icon: <Monitor />, label: "Appearance: system" },
  light: { icon: <Sun />, label: "Appearance: light" },
  dark: { icon: <Moon />, label: "Appearance: dark" },
} as const;

/** Cycles system, light, dark; the icon shows the current choice. */
function AppearanceButton() {
  const a = APPEARANCE[usePrefs().appearance];
  return (
    <BarButton label={a.label} keys="mod+shift+l" onClick={cycleAppearance}>
      {a.icon}
    </BarButton>
  );
}

function Version() {
  const { data } = useQuery({
    queryKey: ["app-version"],
    queryFn: async () =>
      isTauri ? (await import("@tauri-apps/api/app")).getVersion() : (await import("@/mock/backend")).mockAppVersion(),
    staleTime: Number.POSITIVE_INFINITY,
  });
  return data ? <span className="hidden font-mono text-[11px] text-faint @min-[960px]:inline">v{data}</span> : null;
}

function BarButton({
  label,
  keys,
  onClick,
  children,
}: {
  label: string;
  keys?: string;
  onClick: () => void;
  children: ReactNode;
}) {
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <button
          type="button"
          aria-label={label}
          onClick={onClick}
          className="flex size-7 shrink-0 items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-foreground/[0.06] hover:text-foreground [&_svg]:size-4"
        >
          {children}
        </button>
      </TooltipTrigger>
      <TooltipContent side="bottom">
        {label}
        {keys && <Shortcut keys={keys} className="ml-1.5" />}
      </TooltipContent>
    </Tooltip>
  );
}

/** The machine shown, in its own icon and colour. */
function MachineCrumb({ name }: { name: string }) {
  const { data } = useQuery({ queryKey: ["machine-list"], queryFn: api.machines, staleTime: 5000 });
  const m = data?.find((x) => x.name === name) ?? null;
  const Icon = machineIcon(m ?? { icon: null });
  const color = machineColor(m);
  return (
    <span
      className="flex items-center gap-1 rounded px-1.5 py-0.5 font-medium"
      style={{ color, backgroundColor: `${color}1f` }}
    >
      <Icon className="size-3" />
      {name}
    </span>
  );
}
