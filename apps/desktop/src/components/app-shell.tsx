import { useQueryClient } from "@tanstack/react-query";
import { Outlet, useNavigate, useParams } from "@tanstack/react-router";
import { useEffect } from "react";
import { Toaster } from "@/components/ui/sonner";
import { useHotkey } from "@/hooks/use-hotkey";
import { cycleAppearance } from "@/hooks/use-theme";
import { listen } from "@/lib/bridge";
import { useMachine } from "@/lib/machine";
import { setPrefs, usePrefs } from "@/lib/prefs";
import {
  keys,
  useAgentsUpdateToasts,
  useAutoPruneToasts,
  useCheckUpgradeNow,
  useRepoChanges,
  useRepoList,
  useUpgrade,
} from "@/lib/queries";
import { getUi, setUi } from "@/lib/ui";
import { AddRepoDialog } from "./add-repo-dialog";
import { CloseCloneDialog } from "./close-clone-dialog";
import { CommandPalette } from "./command-palette";
import { GroupEditDialog, GroupPickDialog } from "./groups";
import { NewCloneDialog } from "./new-clone-dialog";
import { OpsPanel } from "./ops-panel";
import { ProcessesDialog } from "./processes";
import { RemoveCloneDialog } from "./remove-clone-dialog";
import { RemoveRepoDialog } from "./remove-repo-dialog";
import { RenameCloneDialog } from "./rename-clone-dialog";
import { RewindDialog } from "./rewind-dialog";
import { RAIL, SIDEBAR, Sidebar } from "./sidebar";
import { TitleBar } from "./title-bar";
import { UpgradeDialog } from "./upgrade-dialog";
import { AdoptDialog, RemoveWorktreeDialog } from "./worktree-dialogs";

export function AppShell() {
  const navigate = useNavigate();
  const machine = useMachine();
  useRepoChanges();
  useAutoPruneToasts();
  useAgentsUpdateToasts();
  useUpgradeWatch();
  const { data: repos } = useRepoList();
  const params = useParams({ strict: false }) as { repoId?: string };
  const current = repos?.find((r) => r.id === params.repoId);

  useHotkey({ key: "k", meta: true }, () => setUi({ palette: !getUi().palette }));
  useHotkey({ key: "n", meta: true }, () =>
    setUi({ newClone: { root: current?.root ?? repos?.[0]?.root ?? null }, palette: false }),
  );
  useHotkey({ key: "o", meta: true }, () => setUi({ addRepo: true, palette: false }));
  useHotkey({ key: ",", meta: true }, () => {
    setUi({ palette: false });
    void navigate({ to: "/settings", search: current ? { repo: current.id } : {} });
  });
  const collapsed = usePrefs().sidebarCollapsed;
  useHotkey({ key: "b", meta: true }, () => setPrefs({ sidebarCollapsed: !collapsed }));
  useHotkey({ key: "l", meta: true, shift: true }, cycleAppearance);
  // The webview would reload on ⌘R; refetch instead.
  useHotkey({ key: "r", meta: true }, () => window.dispatchEvent(new Event("clove:refetch")));
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!(e.metaKey || e.ctrlKey) || e.shiftKey || e.altKey) return;
      const n = Number(e.key);
      if (n >= 1 && n <= 9 && repos?.[n - 1]) {
        e.preventDefault();
        void navigate({ to: "/repo/$repoId", params: { repoId: repos[n - 1].id } });
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [repos, navigate]);

  // The menu-bar popover asks the main window to show a repo or open a dialog.
  useEffect(() => {
    const un = [
      listen<string>("navigate", (to) => void navigate({ to })),
      listen<string>("action", (a) => {
        if (a.startsWith("new-clone")) {
          const root = a.split(":").slice(1).join(":") || null;
          setUi({ newClone: { root } });
        }
        if (a === "add-repo") setUi({ addRepo: true });
      }),
    ];
    return () => {
      for (const p of un) void p.then((f) => f());
    };
  }, [navigate]);

  return (
    <div className="flex h-full flex-col bg-sidebar">
      <TitleBar />
      <div className="flex min-h-0 flex-1">
        <div
          className="h-full shrink-0 overflow-hidden transition-[width] duration-200 ease-out"
          style={{ width: collapsed ? RAIL : SIDEBAR }}
        >
          <Sidebar compact={collapsed} />
        </div>
        <main className="relative mr-2 mb-2 flex min-w-0 flex-1 flex-col overflow-hidden rounded-[10px] bg-background shadow-[var(--pane-shadow)]">
          <div key={machine ?? ""} className="route-view flex min-h-0 flex-1 flex-col">
            <Outlet />
          </div>
          <OpsPanel />
        </main>
      </div>
      <CommandPalette />
      <NewCloneDialog />
      <AddRepoDialog />
      <RemoveCloneDialog />
      <RewindDialog />
      <RenameCloneDialog />
      <GroupPickDialog />
      <GroupEditDialog />
      <CloseCloneDialog />
      <ProcessesDialog />
      <RemoveWorktreeDialog />
      <AdoptDialog />
      <RemoveRepoDialog />
      <UpgradeDialog />
      <Toaster position="bottom-right" offset={{ right: 16, bottom: 16 }} />
    </div>
  );
}

/**
 * Update checks beyond the query's own poll: "Check for Updates…" from the
 * app or tray menu, a recheck after the Mac wakes (a timer that fell far
 * behind), and the dialog after a failed update relaunched the app.
 */
function useUpgradeWatch() {
  const qc = useQueryClient();
  const { mutate: checkNow } = useCheckUpgradeNow();
  const { data } = useUpgrade();
  const failed = !!data?.upgrade_error;
  useEffect(() => {
    if (failed) setUi({ upgrade: true });
  }, [failed]);
  useEffect(() => {
    const un = listen("check-updates", () => checkNow());
    let last = Date.now();
    const timer = window.setInterval(() => {
      const now = Date.now();
      if (now - last > 3 * 60_000) void qc.invalidateQueries({ queryKey: keys.upgrade });
      last = now;
    }, 60_000);
    return () => {
      void un.then((f) => f());
      window.clearInterval(timer);
    };
  }, [qc, checkNow]);
}

/** A pane header that doubles as the window's drag region. */
/** A page's title in its header, with the icon its sidebar entry uses. */
export function PageTitle({ icon, children }: { icon: React.ReactNode; children: React.ReactNode }) {
  return (
    <h1 className="flex items-center gap-2 text-[14px] font-semibold tracking-tight">
      <span className="flex text-muted-foreground [&_svg]:size-4" aria-hidden="true">
        {icon}
      </span>
      {children}
    </h1>
  );
}

export function PaneHeader({ children }: { children: React.ReactNode }) {
  return (
    // .pane-header keeps the header out of screen transitions (styles.css).
    <header data-tauri-drag-region className="pane-header flex h-[52px] shrink-0 items-center gap-3 border-b px-5">
      {children}
    </header>
  );
}
