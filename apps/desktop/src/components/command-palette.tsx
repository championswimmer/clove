import { useQueries, useQueryClient } from "@tanstack/react-query";
import { useNavigate, useParams } from "@tanstack/react-router";
import {
  Activity,
  ArrowLeft,
  ArrowUpCircle,
  BrushCleaning,
  CalendarClock,
  Check,
  Clapperboard,
  Code,
  Cpu,
  FolderPlus,
  Gauge,
  GitBranch,
  GitPullRequest,
  HardDrive,
  History,
  MessageSquare,
  PanelLeft,
  Plus,
  Power,
  RefreshCw,
  Settings,
  Settings2,
  SquareTerminal,
  Stethoscope,
  SunMoon,
  Trash2,
  Unplug,
} from "lucide-react";
import { useState } from "react";
import { CommandEmpty, CommandItem, CommandShortcut } from "@/components/ui/command";
import { Dialog, DialogContent, DialogDescription, DialogTitle } from "@/components/ui/dialog";
import { useCloneActions } from "@/hooks/use-clone-actions";
import { cycleAppearance } from "@/hooks/use-theme";
import { api } from "@/lib/api";
import type { CloneActionId } from "@/lib/clone-actions";
import { useMachine } from "@/lib/machine";
import { startOp } from "@/lib/ops";
import { MOD } from "@/lib/platform";
import { APP_LABELS, EDITORS, offeredApps, setPrefs, TERMINALS, usePrefs } from "@/lib/prefs";
import {
  checkPrs,
  keys,
  openIn,
  useCheckUpgradeNow,
  useInstalledApps,
  useRepos,
  useService,
  useServiceToggle,
} from "@/lib/queries";
import { toast } from "@/lib/toast";
import type { CloneInfo, RepoSummary } from "@/lib/types";
import { setUi, useUi } from "@/lib/ui";
import { CommandPicker, PickerGroup } from "./command-picker";
import { GithubIcon, REPO_URL } from "./github-icon";
import { RepoMark } from "./repo-color";
import { repoViews, useOpenRepoView } from "./repo-views";
import { SuggestionWand } from "./suggestions";
import { Tip, truncated } from "./tip";

type Page = { kind: "root" } | { kind: "clone"; repo: RepoSummary; clone: CloneInfo } | { kind: "apps" };

export function CommandPalette() {
  const palette = useUi((s) => s.palette);
  return (
    <Dialog open={palette} onOpenChange={(open) => setUi({ palette: open })}>
      {palette && <PaletteContent />}
    </Dialog>
  );
}

function PaletteContent() {
  const [page, setPage] = useState<Page>({ kind: "root" });
  const [query, setQuery] = useState("");
  const close = () => setUi({ palette: false });
  const go = (page: Page) => {
    setPage(page);
    setQuery("");
  };

  return (
    <DialogContent
      showCloseButton={false}
      width="lg"
      className="top-[15%] flex max-h-[calc(85dvh-1rem)] translate-y-0 flex-col gap-0 overflow-hidden bg-popover p-0 pt-4"
      onEscapeKeyDown={(e) => {
        if (page.kind !== "root") {
          e.preventDefault();
          go({ kind: "root" });
        }
      }}
    >
      <DialogTitle className="sr-only">Command palette</DialogTitle>
      <DialogDescription className="sr-only">Jump to a repository or clone, or run an action</DialogDescription>
      {page.kind !== "root" && (
        <div className="flex items-center gap-2 px-5 pb-2 text-[13px]">
          <button
            type="button"
            onClick={() => go({ kind: "root" })}
            className="flex shrink-0 items-center gap-1 rounded px-1 py-1 text-muted-foreground hover:bg-accent hover:text-foreground"
          >
            <ArrowLeft className="size-4" /> Back
          </button>
          <span className="truncate font-medium">
            {page.kind === "clone" ? `${page.repo.name} / ${page.clone.name}` : "Open with"}
          </span>
        </div>
      )}
      <CommandPicker
        key={page.kind}
        autoFocus
        value={query}
        onValueChange={setQuery}
        onKeyDown={(e) => {
          if (page.kind !== "root" && e.key === "Backspace" && !query) {
            e.preventDefault();
            go({ kind: "root" });
          }
        }}
        placeholder={
          page.kind === "root"
            ? "Search repositories, clones and actions"
            : page.kind === "apps"
              ? "Search apps"
              : "Search actions"
        }
      >
        <CommandEmpty className="py-8 text-center text-[13px] text-muted-foreground">No results.</CommandEmpty>
        {page.kind === "root" && <RootPage go={go} close={close} />}
        {page.kind === "clone" && <ClonePage repo={page.repo} clone={page.clone} close={close} />}
        {page.kind === "apps" && <AppsPage close={close} />}
      </CommandPicker>
    </DialogContent>
  );
}

function RootPage({ go, close }: { go: (p: Page) => void; close: () => void }) {
  const navigate = useNavigate();
  const openView = useOpenRepoView();
  const { data: repos = [] } = useRepos();
  const params = useParams({ strict: false }) as { repoId?: string };
  const current = repos.find((r) => r.id === params.repoId);
  const qc = useQueryClient();
  const prefs = usePrefs();
  const { data: serviceOn } = useService();
  const service = useServiceToggle();
  const { mutate: checkUpgrade } = useCheckUpgradeNow();
  const clones = useQueries({
    queries: repos.map((r) => ({
      queryKey: keys.clones(r.root),
      queryFn: () => api.clones(r.root, true),
    })),
  });

  const run = (f: () => void) => () => {
    close();
    f();
  };

  return (
    <>
      <PickerGroup heading="Quick actions">
        <CommandItem
          value={`new clone create worktree branch ${current?.name ?? ""}`}
          onSelect={run(() => setUi({ newClone: { root: current?.root ?? repos[0]?.root ?? null } }))}
        >
          <Plus /> New clone{current ? ` in ${current.name}` : ""}…<CommandShortcut>{MOD}N</CommandShortcut>
        </CommandItem>
        {current && (
          <CommandItem
            value={`refresh golden image ${current.name} rebuild update base`}
            onSelect={run(() => void startOp({ kind: "refresh", root: current.root }))}
          >
            <RefreshCw /> Refresh golden image of {current.name}
          </CommandItem>
        )}
        {current && (
          <CommandItem
            value={`check prs pull requests ${current.name} now merged`}
            onSelect={run(
              () =>
                void checkPrs(qc, current.root, true).then(
                  () => toast.success(`Checked ${current.name}'s PRs`),
                  (e) => toast.error("Couldn't check PRs", { description: String(e) }),
                ),
            )}
          >
            <GitPullRequest /> Check PRs of {current.name} now<CommandShortcut>{MOD}R</CommandShortcut>
          </CommandItem>
        )}
        <CommandItem value="add repository repo init folder project" onSelect={run(() => setUi({ addRepo: true }))}>
          <FolderPlus /> Add repository…<CommandShortcut>{MOD}O</CommandShortcut>
        </CommandItem>
      </PickerGroup>
      <PickerGroup heading="Repositories">
        {repos.map((r, i) => (
          <CommandItem
            key={r.id}
            value={`repo ${r.name} ${r.root}`}
            onSelect={run(() => void navigate({ to: "/repo/$repoId", params: { repoId: r.id } }))}
          >
            <RepoMark root={r.root} name={r.name} />
            <span className="truncate">{r.name}</span>
            <span className="shrink-0 text-[12px] text-muted-foreground">
              {r.clones} clone{r.clones === 1 ? "" : "s"}
            </span>
            {i < 9 && (
              <CommandShortcut>
                {MOD}
                {i + 1}
              </CommandShortcut>
            )}
          </CommandItem>
        ))}
      </PickerGroup>
      {current && (
        <PickerGroup heading={current.name}>
          {repoViews.map(({ value, command, icon }) => (
            <CommandItem
              key={value}
              value={`${command} ${current.name}`}
              keywords={
                value === "timings"
                  ? ["stats", "performance", "speed", "duration", "median", "operation timings", "delete timings"]
                  : ["repository", "view"]
              }
              onSelect={run(() => void openView(current.id, value))}
            >
              {icon} {command}
              <CommandShortcut className="tracking-normal">{current.name}</CommandShortcut>
            </CommandItem>
          ))}
          <CommandItem
            value={`setup suggestions ${current.name} golden image warm tune`}
            onSelect={run(() => setUi({ suggestions: current.root }))}
          >
            <SuggestionWand /> Setup suggestions
            <CommandShortcut className="tracking-normal">{current.name}</CommandShortcut>
          </CommandItem>
        </PickerGroup>
      )}
      <PickerGroup heading="Tools and settings">
        <CommandItem
          value="run doctor health check diagnose problems"
          onSelect={run(() => void navigate({ to: "/doctor" }))}
        >
          <Stethoscope /> Run doctor
        </CommandItem>
        <CommandItem value="check for updates upgrade new version release" onSelect={run(() => checkUpgrade())}>
          <ArrowUpCircle /> Check for updates…
        </CommandItem>
        <CommandItem
          value="general settings config preferences appearance"
          onSelect={run(() => void navigate({ to: "/settings", search: current ? { repo: current.id } : {} }))}
        >
          <Settings /> General settings
          <CommandShortcut>{MOD},</CommandShortcut>
        </CommandItem>
        {repos.length > 0 && (
          <CommandItem
            value={`repository settings repo config .clove.toml ${current?.name ?? ""}`}
            onSelect={run(() => void navigate({ to: "/settings", search: { scope: "repository", repo: current?.id } }))}
          >
            <Settings2 /> Repository settings{current ? ` for ${current.name}` : ""}
          </CommandItem>
        )}
        <CommandItem
          value="toggle sidebar collapse expand"
          onSelect={run(() => setPrefs({ sidebarCollapsed: !prefs.sidebarCollapsed }))}
        >
          <PanelLeft /> {prefs.sidebarCollapsed ? "Expand" : "Collapse"} sidebar{" "}
          <CommandShortcut>{MOD}B</CommandShortcut>
        </CommandItem>
        <CommandItem value="cycle appearance theme dark light system mode" onSelect={run(cycleAppearance)}>
          <SunMoon /> Cycle appearance <CommandShortcut>{MOD}⇧L</CommandShortcut>
        </CommandItem>
        <CommandItem value="intro watch tour welcome replay" onSelect={run(() => void api.openWelcome())}>
          <Clapperboard /> Watch the intro
        </CommandItem>
        <CommandItem
          value="send feedback suggestion idea bug report contact maintainer"
          onSelect={run(() => setUi({ feedback: true }))}
        >
          <MessageSquare /> Send feedback
        </CommandItem>
        <CommandItem value="github repo source issues star report bug" onSelect={run(() => void api.openUrl(REPO_URL))}>
          <GithubIcon /> Open clove on GitHub
        </CommandItem>
        <CommandItem
          value="cleanup prune merged clones leftovers gc"
          onSelect={run(() => void navigate({ to: "/cleanup" }))}
        >
          <BrushCleaning /> Clean up merged clones and leftovers
        </CommandItem>
        <CommandItem
          value="removal history log removed pruned auto-prune restore branch"
          onSelect={run(() => void navigate({ to: "/history" }))}
        >
          <History /> Removal history
        </CommandItem>
        <CommandItem
          value="clone timings all repositories"
          keywords={[
            "history",
            "stats",
            "performance",
            "speed",
            "median",
            "duration",
            "operation timings",
            "delete timings",
          ]}
          onSelect={run(() => void navigate({ to: "/history", search: { view: "timings" } }))}
        >
          <Gauge /> Clone timings <CommandShortcut className="tracking-normal">All repositories</CommandShortcut>
        </CommandItem>
        <CommandItem
          value="schedule timers background when next run how it works"
          keywords={["service", "refresh", "fetch", "auto-prune", "trash expiry", "golden image", "countdown"]}
          onSelect={run(() => void navigate({ to: "/schedule" }))}
        >
          <CalendarClock /> Schedule <CommandShortcut className="tracking-normal">What runs on its own</CommandShortcut>
        </CommandItem>
        <CommandItem
          value="trash restore undo removed clone deleted files empty"
          onSelect={run(() => void navigate({ to: "/trash" }))}
        >
          <Trash2 /> Restore a clone from Trash
        </CommandItem>
        <CommandItem value="disk usage space du size storage free" onSelect={run(() => void navigate({ to: "/disk" }))}>
          <HardDrive /> Disk usage <CommandShortcut className="tracking-normal">All repositories</CommandShortcut>
        </CommandItem>
        <CommandItem
          value="service background refresh launchd systemd toggle"
          onSelect={run(() => service.mutate(!serviceOn))}
        >
          <Power /> {serviceOn ? "Turn off the background service" : "Turn on the background service"}
        </CommandItem>
        <CommandItem value="show recent activity operations log" onSelect={run(() => setUi({ activity: true }))}>
          <Activity /> Show recent activity
        </CommandItem>
        {current && (
          <CommandItem
            value="processes in use running shells servers ports stop kill"
            onSelect={run(() => setUi({ processes: { root: current.root, clone: null } }))}
          >
            <Cpu /> Processes using {current.name}'s clones…
          </CommandItem>
        )}
        {current && (
          <CommandItem
            value={`open ${current.name} in editor ${APP_LABELS[prefs.editor]}`}
            onSelect={run(() => void openIn(current.root, prefs.editor))}
          >
            <Code /> Open {current.name} in {APP_LABELS[prefs.editor]}
          </CommandItem>
        )}
        {current && (
          <CommandItem
            value={`open ${current.name} in terminal ${APP_LABELS[prefs.terminal]}`}
            onSelect={run(() => void openIn(current.root, prefs.terminal))}
          >
            <SquareTerminal /> Open {current.name} in {APP_LABELS[prefs.terminal]}
          </CommandItem>
        )}
        <CommandItem value="open with editor terminal preferences" onSelect={() => go({ kind: "apps" })}>
          <Settings2 /> Open with…
          <CommandShortcut className="tracking-normal">
            {APP_LABELS[prefs.editor]}, {APP_LABELS[prefs.terminal]}
          </CommandShortcut>
        </CommandItem>
        {current && (
          <CommandItem
            value={`remove ${current.name} from clove deinit stop using`}
            onSelect={run(() => setUi({ removeRepo: { root: current.root, name: current.name } }))}
          >
            <Unplug /> Remove {current.name} from clove…
          </CommandItem>
        )}
      </PickerGroup>
      <PickerGroup heading="Clones">
        {repos.flatMap((r, i) =>
          (clones[i]?.data ?? []).map((c) => (
            <CommandItem
              key={`${r.id}/${c.name}`}
              value={`clone ${r.name} ${c.name} ${c.branch ?? ""}`}
              onSelect={() => go({ kind: "clone", repo: r, clone: c })}
            >
              <GitBranch />
              <Tip content={c.name} when={truncated}>
                <span className="max-w-[65%] truncate font-medium">{c.name}</span>
              </Tip>
              {c.branch && c.branch !== c.name && (
                <span className="truncate font-mono text-[12px] text-muted-foreground">{c.branch}</span>
              )}
              <span className="ml-auto flex max-w-[25%] min-w-0 items-center gap-1.5 text-[12px] text-muted-foreground">
                <RepoMark root={r.root} name={r.name} className="size-3.5 rounded-[4px] text-[8px]" />
                <span className="truncate">{r.name}</span>
              </span>
            </CommandItem>
          )),
        )}
      </PickerGroup>
    </>
  );
}

/** Extra words to find an action by, past its label. */
const KEYWORDS: Partial<Record<CloneActionId, string>> = {
  sessions: "agent sessions claude codex conversation resume transcript",
  processes: "processes in use running shells servers ports stop kill",
  close: "pull request pr abandon give up delete branch",
};

function ClonePage({ repo, clone: c, close }: { repo: RepoSummary; clone: CloneInfo; close: () => void }) {
  const actions = useCloneActions(repo.root, c).filter((a) => a.enabled);
  return (
    <PickerGroup heading={c.branch ?? "detached"}>
      {actions.map((a) => (
        <CommandItem
          key={a.id}
          value={KEYWORDS[a.id] ? `${a.label} ${KEYWORDS[a.id]}` : a.label}
          onSelect={() => {
            close();
            a.run();
          }}
          className={a.destructive ? "text-destructive" : undefined}
        >
          <a.icon className={a.destructive ? "!text-destructive" : undefined} /> {a.label}
        </CommandItem>
      ))}
    </PickerGroup>
  );
}

function AppsPage({ close }: { close: () => void }) {
  const prefs = usePrefs();
  const { data: installed } = useInstalledApps();
  const machine = useMachine();
  return (
    <>
      <PickerGroup heading="Editor">
        {offeredApps(EDITORS, installed, machine).map((a) => (
          <CommandItem
            key={a}
            value={`editor ${a}`}
            onSelect={() => {
              setPrefs({ editor: a });
              close();
            }}
          >
            <Code /> {APP_LABELS[a]}
            {prefs.editor === a && <Check className="ml-auto" />}
          </CommandItem>
        ))}
      </PickerGroup>
      <PickerGroup heading="Terminal">
        {offeredApps(TERMINALS, installed, machine).map((a) => (
          <CommandItem
            key={a}
            value={`terminal ${a}`}
            onSelect={() => {
              setPrefs({ terminal: a });
              close();
            }}
          >
            <SquareTerminal /> {APP_LABELS[a]}
            {prefs.terminal === a && <Check className="ml-auto" />}
          </CommandItem>
        ))}
      </PickerGroup>
    </>
  );
}
