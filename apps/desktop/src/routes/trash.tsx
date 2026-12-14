import { useQueryClient } from "@tanstack/react-query";
import { GitBranch, RotateCcw, Trash2, X } from "lucide-react";
import { useState } from "react";
import { PageTitle, PaneHeader } from "@/components/app-shell";
import { Empty } from "@/components/empty";
import { RepoMark } from "@/components/sidebar";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Skeleton } from "@/components/ui/skeleton";
import { api } from "@/lib/api";
import { bytes, since } from "@/lib/format";
import { useTrash } from "@/lib/queries";
import { restoreFromTrash } from "@/lib/restore";
import { toast } from "@/lib/toast";
import { byRepo, expiresIn, isNameClash, REMOVED_BY, restoreAsName, totalBytes } from "@/lib/trash";
import type { TrashRow } from "@/lib/types";
import { cn } from "@/lib/utils";

/** What to confirm: one entry, or a repo's whole trash. */
type Confirm = { kind: "one"; row: TrashRow } | { kind: "all"; root: string; repo: string; rows: TrashRow[] };

/** `clove trash --all-repos`: removed clones that can still come back, with their files. */
export function TrashPage() {
  const { data, isLoading } = useTrash();
  const qc = useQueryClient();
  const [confirm, setConfirm] = useState<Confirm | null>(null);
  const rows = data ?? [];
  const groups = byRepo(rows);
  const now = Date.now() / 1000;

  const purge = async (c: Confirm) => {
    try {
      if (c.kind === "one") await api.purgeTrash(c.row.root, c.row.id);
      else await api.emptyTrash(c.root);
      const n = c.kind === "one" ? 1 : c.rows.length;
      const freed = bytes(c.kind === "one" ? c.row.bytes : totalBytes(c.rows));
      toast.success(`Deleted ${n === 1 ? (c.kind === "one" ? c.row.name : "1 clone") : `${n} clones`} for good`, {
        description: `Freed ${freed}`,
      });
    } catch (e) {
      toast.error("Could not delete from the trash", { description: String(e) });
    } finally {
      void qc.invalidateQueries();
    }
  };

  return (
    <>
      <PaneHeader>
        <PageTitle icon={<Trash2 />}>Trash</PageTitle>
        <span className="text-[12.5px] text-muted-foreground">
          Removed clones, files and all, until they expire{rows.length ? ` · ${bytes(totalBytes(rows))} held` : ""}
        </span>
        <div data-tauri-drag-region className="h-full flex-1" />
      </PaneHeader>
      <div className="min-h-0 flex-1 overflow-y-auto">
        <div className="mx-auto flex max-w-[860px] flex-col gap-4 px-6 pt-5 pb-16">
          {isLoading ? (
            <Skeleton className="h-40 rounded-xl" />
          ) : groups.length === 0 ? (
            <div className="rounded-xl border border-dashed">
              <Empty icon={<Trash2 />} title="The trash is empty">
                A removed clone lands here with its uncommitted and ignored files, and comes back as it was until{" "}
                <span className="font-mono">trash.keep</span> runs out.
              </Empty>
            </div>
          ) : (
            groups.map((g) => (
              <section key={g.root} className="overflow-hidden rounded-xl border bg-card">
                <div className="flex items-center gap-2.5 border-b px-4 py-2.5">
                  <RepoMark name={g.repo} />
                  <span className="text-[13px] font-medium">{g.repo}</span>
                  <span className="text-[12px] text-muted-foreground tabular-nums">
                    {g.rows.length} clone{g.rows.length === 1 ? "" : "s"} · {bytes(totalBytes(g.rows))}
                  </span>
                  <div className="flex-1" />
                  <Button
                    variant="ghost"
                    size="xs"
                    className="text-muted-foreground"
                    onClick={() => setConfirm({ kind: "all", root: g.root, repo: g.repo, rows: g.rows })}
                  >
                    <Trash2 /> Empty trash
                  </Button>
                </div>
                <ul>
                  {g.rows.map((r) => (
                    <TrashEntryRow key={r.id} row={r} now={now} onDelete={() => setConfirm({ kind: "one", row: r })} />
                  ))}
                </ul>
              </section>
            ))
          )}
          <p className="text-[12px] text-faint">
            Same as <span className="font-mono">clove trash</span>, <span className="font-mono">clove restore</span> and{" "}
            <span className="font-mono">clove trash empty</span>. The background service and{" "}
            <span className="font-mono">clove gc</span> delete expired entries, and the oldest first when free space
            drops under <span className="font-mono">trash.min_free</span>.
          </p>
        </div>
      </div>
      <AlertDialog open={!!confirm} onOpenChange={(o) => !o && setConfirm(null)}>
        <AlertDialogContent width="sm" className="gap-5">
          <AlertDialogHeader>
            <AlertDialogTitle className="text-[15px]">
              {confirm?.kind === "one" ? (
                <>
                  Delete <span className="font-mono">{confirm.row.name}</span> for good?
                </>
              ) : (
                `Empty the trash of ${confirm?.repo}?`
              )}
            </AlertDialogTitle>
            <AlertDialogDescription className="text-[13px] leading-relaxed">
              {confirm?.kind === "one"
                ? `Its files, uncommitted ones included, can't come back after. Frees ${bytes(confirm.row.bytes)}.`
                : confirm
                  ? `${confirm.rows.length} removed clone${confirm.rows.length === 1 ? "" : "s"} can't come back after. Frees ${bytes(totalBytes(confirm.rows))}.`
                  : null}
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel className="h-8 text-[13px]">Cancel</AlertDialogCancel>
            <AlertDialogAction
              variant="destructive"
              className="h-8 text-[13px]"
              onClick={() => confirm && void purge(confirm)}
            >
              {confirm?.kind === "one" ? "Delete" : "Empty trash"}
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </>
  );
}

function TrashEntryRow({ row: r, now, onDelete }: { row: TrashRow; now: number; onDelete: () => void }) {
  const qc = useQueryClient();
  const [busy, setBusy] = useState(false);
  // Set when the name is taken now: restore under this one instead.
  const [asName, setAsName] = useState<string | null>(null);

  const restore = async () => {
    setBusy(true);
    try {
      await api.restoreTrash(r.root, r.id, asName);
      toast.success(`${asName ?? r.name} is back`);
      setAsName(null);
    } catch (e) {
      const message = e instanceof Error ? e.message : String(e);
      if (isNameClash(message) && asName === null) setAsName(restoreAsName(r.name, []));
      else toast.error(`Could not restore ${r.name}`, { description: message });
    } finally {
      setBusy(false);
      void qc.invalidateQueries();
    }
  };

  return (
    <li className="flex items-center gap-3 border-b px-4 py-2.5 text-[13px] last:border-b-0">
      <span className={cn("size-1.5 shrink-0 rounded-full", r.by === "auto-prune" ? "bg-amber" : "bg-faint")} />
      <span className="w-[72px] shrink-0 text-[12px] text-faint">{since(r.at)}</span>
      <span className="flex min-w-0 flex-1 flex-col">
        <span className="truncate">
          <span className={r.by === "auto-prune" ? "text-amber" : "text-muted-foreground"}>{REMOVED_BY[r.by]} </span>
          <span className="font-medium">{r.name}</span>
          {r.reason && <span className="text-faint"> · {r.reason}</span>}
        </span>
        <span className="flex min-w-0 items-center gap-1.5 truncate text-[12px] text-muted-foreground">
          <GitBranch className="size-3 shrink-0 text-faint" />
          <span className="truncate font-mono text-[11.5px]">{r.branch ?? "detached"}</span>
          {r.branch && r.branch_deleted && <span className="text-faint">(deleted, comes back)</span>}
          {r.checkpoints > 0 && (
            <span className="text-faint">
              · {r.checkpoints} checkpoint{r.checkpoints === 1 ? "" : "s"}
            </span>
          )}
          <span className="text-faint">· {expiresIn(r.expires_at, now)}</span>
        </span>
      </span>
      <span className="shrink-0 font-mono text-[12px] text-muted-foreground tabular-nums">{bytes(r.bytes)}</span>
      {asName !== null ? (
        <form
          className="flex shrink-0 items-center gap-1.5"
          onSubmit={(e) => {
            e.preventDefault();
            void restore();
          }}
        >
          <span className="text-[12px] text-amber" title={`a clone named ${r.name} exists now`}>
            name taken, as
          </span>
          <Input
            autoFocus
            value={asName}
            onChange={(e) => setAsName(e.target.value)}
            className="h-6 w-[150px] font-mono text-[12px]"
          />
          <Button type="submit" size="xs" disabled={busy || !asName.trim()}>
            Restore
          </Button>
          <Button type="button" variant="ghost" size="icon-xs" onClick={() => setAsName(null)} title="Cancel">
            <X />
          </Button>
        </form>
      ) : (
        <>
          <Button size="xs" variant="outline" disabled={busy} onClick={() => void restore()}>
            <RotateCcw /> Restore
          </Button>
          <Button
            size="icon-xs"
            variant="ghost"
            className="text-muted-foreground"
            title="Delete for good"
            onClick={onDelete}
          >
            <Trash2 />
          </Button>
        </>
      )}
    </li>
  );
}

/** A history row's way back: the clone with its files, while it is still in the trash. */
export function RestoreButton({ root, id, name }: { root: string; id: string; name: string }) {
  const qc = useQueryClient();
  return (
    <Button
      size="xs"
      variant="outline"
      className="shrink-0"
      title="Bring the clone back with its files, from the trash"
      onClick={() => void restoreFromTrash(qc, root, id, name)}
    >
      <RotateCcw /> Restore
    </Button>
  );
}
