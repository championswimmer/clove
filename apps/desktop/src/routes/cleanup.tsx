import { useMutation, useQueries, useQueryClient } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { BrushCleaning, CircleCheck, GitMerge, Loader, TriangleAlert } from "lucide-react";
import { useEffect, useState } from "react";
import { PageTitle, PaneHeader } from "@/components/app-shell";
import { Empty } from "@/components/empty";
import { RepoMark } from "@/components/sidebar";
import { Button } from "@/components/ui/button";
import { useElapsed } from "@/hooks/use-elapsed";
import { api } from "@/lib/api";
import { listen } from "@/lib/bridge";
import { busyNote, keptBusy, progressText, staleNote } from "@/lib/cleanup";
import { bytes, tildify } from "@/lib/format";
import { startOp, useOps } from "@/lib/ops";
import { keys, useHistory, useRepos } from "@/lib/queries";
import { restoreAllFromTrash } from "@/lib/restore";
import { toast } from "@/lib/toast";
import { justTrashed } from "@/lib/trash";
import type { BusyClone, CheckProgress, Cleanup, MergeCheck, RepoSummary, WorktreeCheck } from "@/lib/types";
import { cn } from "@/lib/utils";
import { RemovalList } from "@/routes/history";

/** Something cleanup can remove: a leftover, a provably merged clone or worktree, or a busy clone. */
const hasWork = (c: Cleanup) =>
  c.leftovers.length > 0 ||
  c.busy.length > 0 ||
  c.checks.some((m) => m.verdict === "prune") ||
  c.worktrees.some((m) => m.verdict === "prune");
/** After a cleanup: what it kept, which another try may remove. */
const hasRetry = (c: Cleanup) => c.kept.length > 0 || c.busy.length > 0;
/** Busy clones not listed as merged ones: marked to go once free. */
const waiting = (c: Cleanup) =>
  c.busy.filter((b) => !c.checks.some((m) => m.clone === b.clone && m.verdict !== "keep"));

/** Removes a clone something holds: it unmounts anyway, as cleanup would have removed it. */
const forceRemove = (root: string, name: string) =>
  void startOp({ kind: "remove", root, name, force_unmount: true }).catch((e) =>
    toast.error(`Force remove of ${name} failed`, { description: String(e) }),
  );
/** Clones worth showing: merged ones, ready to go or needing a look. */
const merged = (c: Cleanup) => c.checks.filter((m) => m.verdict !== "keep");
/** Plain git worktrees worth showing, the same way. */
const mergedWorktrees = (c: Cleanup) => c.worktrees.filter((m) => m.verdict !== "keep");

/** Something on the page for this listing: merged ones, leftovers, busy clones or a warning. */
const worthShowing = (c: Cleanup) =>
  merged(c).length > 0 || mergedWorktrees(c).length > 0 || c.leftovers.length > 0 || c.busy.length > 0 || !!c.warning;

/** The latest `cleanup-progress` per repo root, for as long as the page is open. */
function useCleanupProgress() {
  const [progress, setProgress] = useState<Record<string, CheckProgress>>({});
  useEffect(() => {
    const un = listen<{ root: string; progress: CheckProgress }>("cleanup-progress", (e) =>
      setProgress((p) => ({ ...p, [e.root]: e.progress })),
    );
    return () => void un.then((f) => f());
  }, []);
  return progress;
}

export function CleanupPage() {
  const { data: repos = [] } = useRepos();
  const progress = useCleanupProgress();
  const fresh = useQueries({
    queries: repos.map((r) => ({
      queryKey: keys.cleanup(r.root),
      queryFn: () => api.cleanup(r.root, false),
      staleTime: 30_000,
      refetchInterval: 60_000,
    })),
  });
  // The last check, shown at once while the fresh one runs.
  const cached = useQueries({
    queries: repos.map((r) => ({
      queryKey: keys.cleanupCached(r.root),
      queryFn: () => api.cleanupCached(r.root),
      staleTime: 30_000,
    })),
  });
  const rows = repos.map((repo, i) => {
    const f = fresh[i];
    return {
      repo,
      fresh: f?.data,
      updatedAt: f?.dataUpdatedAt ?? 0,
      cached: cached[i]?.data ?? undefined,
      error: f?.error,
      checking: !!f?.isLoading,
    };
  });
  const checking = rows.filter((r) => r.checking);
  const shown = rows.filter(
    (r) => r.error || ((r.fresh ?? r.cached) && worthShowing((r.fresh ?? r.cached) as Cleanup)),
  );

  return (
    <>
      <PaneHeader>
        <PageTitle icon={<BrushCleaning />}>Cleanup</PageTitle>
        <span className="text-[12.5px] text-muted-foreground">
          Clones and git worktrees whose pull request is merged, and leftovers from interrupted runs
        </span>
        <div data-tauri-drag-region className="h-full flex-1" />
      </PaneHeader>
      <div className="min-h-0 flex-1 overflow-y-auto">
        <div className="mx-auto flex max-w-[860px] flex-col gap-6 px-6 pt-5 pb-16">
          {checking.length > 0 && (
            <section className="overflow-hidden rounded-xl border bg-card">
              {checking.map((r) => (
                <CheckingRow key={r.repo.id} repo={r.repo} progress={progress[r.repo.root]} />
              ))}
            </section>
          )}
          {shown.length === 0 && checking.length === 0 ? (
            <div className="rounded-xl border border-dashed">
              <Empty icon={<CircleCheck className="text-sage" />} title="Nothing to clean up">
                No merged clones, half-created clones, stray mount points or old golden images in{" "}
                {repos.length === 1 ? repos[0].name : `${repos.length} repositories`}.
              </Empty>
            </div>
          ) : (
            shown.map(({ repo, fresh, updatedAt, cached, error }) =>
              error ? (
                <section
                  key={repo.id}
                  className="rounded-xl border bg-card px-4 py-3 font-mono text-[12px] text-destructive"
                >
                  {repo.name}: {String(error)}
                </section>
              ) : fresh ? (
                <RepoCleanup key={repo.id} repo={repo} data={fresh} updatedAt={updatedAt} />
              ) : cached ? (
                <RepoCleanup key={repo.id} repo={repo} data={cached} stale />
              ) : null,
            )
          )}
          <RecentlyRemoved />
        </div>
      </div>
    </>
  );
}

/** One repo whose first check is still running: what it waits on, and for how long. */
function CheckingRow({ repo, progress }: { repo: RepoSummary; progress: CheckProgress | undefined }) {
  const secs = useElapsed(true);
  const share = progress?.stage === "local" && progress.total > 0 ? progress.done / progress.total : null;
  return (
    <div className="relative flex items-center gap-2.5 border-b px-4 py-2.5 last:border-b-0">
      <RepoMark name={repo.name} />
      <span className="text-[13px] font-medium">{repo.name}</span>
      <Loader className="size-3.5 shrink-0 animate-spin text-muted-foreground" />
      <span className="min-w-0 truncate text-[12.5px] text-muted-foreground">{progressText(progress)}</span>
      <div className="flex-1" />
      <span className="font-mono text-[11.5px] tabular-nums text-faint">{secs >= 1 ? `${Math.floor(secs)}s` : ""}</span>
      <div className="absolute inset-x-0 bottom-0 h-0.5 overflow-hidden bg-muted">
        {share === null ? (
          <div className="h-full w-1/3 animate-pulse bg-sage/50" />
        ) : (
          <div className="h-full bg-sage transition-[width] duration-300" style={{ width: `${share * 100}%` }} />
        )}
      </div>
    </div>
  );
}

/** The last few removals; the History page has them all. */
function RecentlyRemoved() {
  const { data = [] } = useHistory();
  if (data.length === 0) return null;
  return (
    <section className="overflow-hidden rounded-xl border bg-card">
      <div className="flex items-center gap-2.5 border-b px-4 py-2.5">
        <span className="text-[13px] font-medium">Recently removed</span>
        <div className="flex-1" />
        <Link to="/history" className="text-[12px] text-muted-foreground hover:text-foreground">
          All history →
        </Link>
      </div>
      <RemovalList entries={data.slice(0, 5)} />
    </section>
  );
}

/** `stale`: the last check, shown while a fresh one runs; nothing can be removed from it. */
function RepoCleanup({
  repo,
  data,
  updatedAt = 0,
  stale = false,
}: {
  repo: RepoSummary;
  data: Cleanup;
  updatedAt?: number;
  stale?: boolean;
}) {
  const qc = useQueryClient();
  const [appliedAt, setAppliedAt] = useState(0);
  const ops = useOps();
  const forcing = (name: string) =>
    ops.some(
      (o) =>
        o.status === "running" &&
        o.req.kind === "remove" &&
        o.req.root === repo.root &&
        o.req.name === name &&
        !!o.req.force_unmount,
    );
  const apply = useMutation({
    mutationFn: async () => {
      const since = Math.floor(Date.now() / 1000) - 5;
      const done = await api.cleanup(repo.root, true);
      const trashed = done.removed.length ? justTrashed(await api.trash(), repo.root, done.removed, since) : [];
      return { ...done, trashed };
    },
    onSuccess: ({ trashed, ...done }) => {
      qc.setQueryData(keys.cleanup(repo.root), done);
      setAppliedAt(Date.now());
      const count = (n: number, w: string) => (n ? [`${n} ${w}${n === 1 ? "" : "s"}`] : []);
      const parts = [
        ...count(done.removed.length, "clone"),
        ...count(done.removed_worktrees.length, "git worktree"),
        ...count(done.leftovers.length, "leftover"),
      ];
      // Busy ones get a toast each, with the way out; the rest are listed here.
      const busy = done.busy.filter((b) => !done.removed.includes(b.clone));
      const others = done.kept.filter((k) => !busy.some((b) => k.startsWith(`kept ${b.clone}:`)));
      for (const b of busy) {
        const { title, description } = keptBusy(b);
        toast.warning(title, {
          id: `cleanup:${repo.root}:${b.clone}`,
          description,
          duration: Number.POSITIVE_INFINITY,
          action: { label: "Force remove", onClick: () => forceRemove(repo.root, b.clone) },
        });
      }
      const kept = others.length ? `Kept: ${others.join(". ")}` : "";
      if (!parts.length && !kept && busy.length) return;
      (kept ? toast.warning : toast.success)(
        parts.length ? `Cleaned up ${repo.name}` : `${repo.name} was already clean`,
        {
          description:
            [parts.length ? `Removed ${parts.join(", ")}.` : "", kept].filter(Boolean).join(" ") || undefined,
          id: `cleanup:${repo.root}`,
          duration: kept ? Number.POSITIVE_INFINITY : trashed.length ? 10_000 : undefined,
          action: trashed.length ? { label: "Undo", onClick: () => void restoreAllFromTrash(qc, trashed) } : undefined,
        },
      );
    },
    onError: (e) => toast.error(`Cleanup of ${repo.name} failed`, { description: String(e) }),
    onSettled: () => qc.invalidateQueries({ predicate: (q) => q.queryKey[0] !== "cleanup" }),
  });
  // The cleanup's own result until a fresh listing comes in after it.
  const result = apply.data && updatedAt <= appliedAt ? apply.data : data;
  const applied = result === apply.data;
  const busyOf = (name: string) => result.busy.find((b) => b.clone === name && !result.removed.includes(name));
  const clones = merged(result);
  const ready = clones.filter((m) => m.verdict === "prune" && !result.removed.includes(m.clone));
  const kept = result.checks.length - clones.length;
  const worktrees = mergedWorktrees(result);
  const readyWt = worktrees.filter((m) => m.verdict === "prune" && !result.removed_worktrees.includes(m.path));
  const keptWt = result.worktrees.length - worktrees.length;
  const work = !stale && (applied ? hasRetry(result) : hasWork(result));
  const held = waiting(result);

  return (
    <section className="overflow-hidden rounded-xl border bg-card">
      <div className="flex items-center gap-2.5 border-b px-4 py-2.5">
        <RepoMark name={repo.name} />
        <span className="text-[13px] font-medium">{repo.name}</span>
        <span className="text-[12px] text-muted-foreground">
          {[
            ready.length && `${ready.length} merged`,
            readyWt.length && `${readyWt.length} merged worktree${readyWt.length === 1 ? "" : "s"}`,
            result.leftovers.length && `${result.leftovers.length} leftover${result.leftovers.length === 1 ? "" : "s"}`,
          ]
            .filter(Boolean)
            .join(" · ")}
        </span>
        <div className="flex-1" />
        {stale && (
          <span className="flex items-center gap-1.5 text-[12px] text-faint">
            <Loader className="size-3 animate-spin" />
            {staleNote(data.checked_at)}
          </span>
        )}
        {work && (
          <Button
            variant="destructive"
            size="sm"
            className="h-7 gap-1.5 text-[12.5px]"
            disabled={apply.isPending}
            onClick={() => apply.mutate()}
          >
            {apply.isPending ? <Loader className="size-3.5 animate-spin" /> : <BrushCleaning className="size-3.5" />}
            {applied ? "Try again" : "Remove"}
          </Button>
        )}
      </div>
      {result.warning && (
        <div className="flex items-start gap-2 border-b bg-amber/5 px-4 py-2.5 text-[12.5px] text-amber">
          <TriangleAlert className="mt-px size-3.5 shrink-0" />
          <span className="selectable">{result.warning}</span>
        </div>
      )}
      {clones.length > 0 && (
        <>
          <Heading>Merged clones</Heading>
          <ul>
            {clones.map((m) => (
              <MergedRow
                key={m.clone}
                check={m}
                removed={result.removed.includes(m.clone)}
                busy={stale ? undefined : busyOf(m.clone)}
                forcing={forcing(m.clone)}
                onForce={() => forceRemove(repo.root, m.clone)}
              />
            ))}
          </ul>
        </>
      )}
      {kept > 0 && (
        <p className="border-b px-4 py-2 text-[12px] text-faint">
          {kept} other clone{kept === 1 ? "" : "s"} kept: open PR, no PR, or not merged
        </p>
      )}
      {worktrees.length > 0 && (
        <>
          <Heading>Merged git worktrees</Heading>
          <ul>
            {worktrees.map((m) => (
              <WorktreeRow key={m.path} check={m} removed={result.removed_worktrees.includes(m.path)} />
            ))}
          </ul>
        </>
      )}
      {keptWt > 0 && (
        <p className="border-b px-4 py-2 text-[12px] text-faint">
          {keptWt} other git worktree{keptWt === 1 ? "" : "s"} kept: no PR, open PR, or detached
        </p>
      )}
      {held.length > 0 && !stale && (
        <>
          <Heading>Waiting to be removed</Heading>
          <ul>
            {held.map((b) => (
              <BusyRow
                key={b.clone}
                busy={b}
                forcing={forcing(b.clone)}
                onForce={() => forceRemove(repo.root, b.clone)}
              />
            ))}
          </ul>
        </>
      )}
      {result.leftovers.length > 0 && (
        <>
          <Heading>Leftovers</Heading>
          <ul>
            {result.leftovers.map((a) => (
              <li key={a} className="flex items-center gap-3 border-b px-4 py-2.5 text-[13px] last:border-b-0">
                <span className={cn("size-1.5 shrink-0 rounded-full", applied ? "bg-sage" : "bg-amber")} />
                <span className="selectable min-w-0 text-muted-foreground">
                  {a.split(/(\/\S+)/).map((part, i) =>
                    part.startsWith("/") ? (
                      <span key={`${i}-${part}`} className="font-mono text-[12px] text-foreground/80">
                        {part}
                      </span>
                    ) : (
                      part
                    ),
                  )}
                </span>
              </li>
            ))}
          </ul>
        </>
      )}
    </section>
  );
}

function Heading({ children }: { children: string }) {
  return (
    <div className="border-b bg-muted/40 px-4 py-1.5 text-[11px] font-medium tracking-wide text-muted-foreground uppercase">
      {children}
    </div>
  );
}

function WorktreeRow({ check: m, removed }: { check: WorktreeCheck; removed: boolean }) {
  const ok = m.verdict === "prune" || removed;
  return (
    <li className="grid grid-cols-[16px_minmax(0,180px)_minmax(0,1fr)_minmax(0,160px)] items-center gap-3 border-b px-4 py-2.5 last:border-b-0">
      {ok ? <GitMerge className="size-3.5 text-sage" /> : <TriangleAlert className="size-3.5 text-amber" />}
      <span className={cn("truncate text-[13px]", removed && "text-muted-foreground line-through")}>{m.name}</span>
      <span className={cn("truncate text-[12.5px]", ok ? "text-sage" : "text-amber")}>
        {removed ? "removed with git worktree remove" : m.reason}
        {m.verdict === "review" && !removed && <span className="text-faint"> · kept, review by hand</span>}
      </span>
      <span className="truncate text-right font-mono text-[11.5px] text-faint">{tildify(m.path)}</span>
    </li>
  );
}

function ForceButton({ forcing, onForce, name }: { forcing: boolean; onForce: () => void; name: string }) {
  return (
    <Button
      variant="outline"
      size="sm"
      className="h-6 gap-1 px-2 text-[12px]"
      disabled={forcing}
      title={`Unmount ${name} anyway and remove it: a shell inside is left in a deleted folder`}
      onClick={onForce}
    >
      {forcing && <Loader className="size-3 animate-spin" />}
      Force remove
    </Button>
  );
}

function MergedRow({
  check: m,
  removed,
  busy,
  forcing,
  onForce,
}: {
  check: MergeCheck;
  removed: boolean;
  busy?: BusyClone;
  forcing: boolean;
  onForce: () => void;
}) {
  const ok = (m.verdict === "prune" && !busy) || removed;
  return (
    <li className="grid grid-cols-[16px_minmax(0,180px)_minmax(0,1fr)_auto_64px] items-center gap-3 border-b px-4 py-2.5 last:border-b-0">
      {ok ? <GitMerge className="size-3.5 text-sage" /> : <TriangleAlert className="size-3.5 text-amber" />}
      <span className={cn("truncate text-[13px] font-medium", removed && "text-muted-foreground line-through")}>
        {m.clone}
      </span>
      <span className={cn("truncate text-[12.5px]", ok ? "text-sage" : "text-amber")} title={busy?.reason}>
        {removed ? "removed with its branch" : busy ? `${m.reason} · ${busyNote(busy)}` : m.reason}
        {m.verdict === "review" && !removed && <span className="text-faint"> · kept, review by hand</span>}
      </span>
      {busy && !removed ? <ForceButton forcing={forcing} onForce={onForce} name={m.clone} /> : <span />}
      <span className="text-right font-mono text-[12px] tabular-nums text-muted-foreground">{bytes(m.own_bytes)}</span>
    </li>
  );
}

/** A clone marked to go once nothing uses it, and who still does. */
function BusyRow({ busy, forcing, onForce }: { busy: BusyClone; forcing: boolean; onForce: () => void }) {
  return (
    <li className="grid grid-cols-[16px_minmax(0,180px)_minmax(0,1fr)_auto] items-center gap-3 border-b px-4 py-2.5 last:border-b-0">
      <TriangleAlert className="size-3.5 text-amber" />
      <span className="truncate text-[13px] font-medium">{busy.clone}</span>
      <span className="truncate text-[12.5px] text-amber" title={busy.reason}>
        {busyNote(busy)}
        <span className="text-faint"> · goes once closed</span>
      </span>
      <ForceButton forcing={forcing} onForce={onForce} name={busy.clone} />
    </li>
  );
}
