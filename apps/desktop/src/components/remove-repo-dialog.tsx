import { useNavigate, useRouterState } from "@tanstack/react-router";
import { CircleCheck, GitBranch, TriangleAlert } from "lucide-react";
import { useEffect, useState } from "react";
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
import { Skeleton } from "@/components/ui/skeleton";
import { Switch } from "@/components/ui/switch";
import { useDelayed } from "@/hooks/use-elapsed";
import { deinitSummary, needsForce, risks } from "@/lib/deinit";
import { bytes, tildify } from "@/lib/format";
import { startOp } from "@/lib/ops";
import { useDeinitPlan, useRepos } from "@/lib/queries";
import { toast } from "@/lib/toast";
import { setUi, useUi } from "@/lib/ui";
import { cn } from "@/lib/utils";

/** Stops using clove on a repo (`clove deinit --all`), after listing what goes and what work would be lost. */
export function RemoveRepoDialog() {
  const { removeRepo } = useUi();
  const root = removeRepo?.root;
  const plan = useDeinitPlan(root);
  const [force, setForce] = useState(false);
  const navigate = useNavigate();
  const path = useRouterState({ select: (s) => s.location.pathname });
  const { data: repos } = useRepos();

  useEffect(() => {
    if (removeRepo) setForce(false);
  }, [removeRepo]);

  const p = plan.data;
  // Fast answers never flash a placeholder; slow ones get rows shaped like the list.
  const slow = useDelayed(plan.isLoading);
  const expected = repos?.find((r) => r.root === root)?.clones ?? 3;
  const rows = Math.max(1, Math.min(expected, 6));
  const listHeight = 16 + 20 * rows;
  const risky = p ? needsForce(p) : [];
  const ready = !!p && (risky.length === 0 || force);
  return (
    <AlertDialog open={!!removeRepo} onOpenChange={(o) => !o && setUi({ removeRepo: null })}>
      <AlertDialogContent width="lg" className="gap-5">
        <AlertDialogHeader>
          <AlertDialogTitle className="text-[15px]">
            Remove <span className="font-mono">{removeRepo?.name}</span> from clove?
          </AlertDialogTitle>
          <AlertDialogDescription className="text-[13px] leading-relaxed [overflow-wrap:anywhere]">
            Deletes every clone, the trash and the golden image.{" "}
            <span className="font-mono text-[12px]">{root && tildify(root)}</span> itself, its branches and{" "}
            <span className="font-mono text-[12px]">.clove.toml</span> stay as they are; adding it again starts over.
          </AlertDialogDescription>
        </AlertDialogHeader>

        {/* One fixed shape from open to loaded, so nothing jumps and the buttons stay put. */}
        <div className="flex min-w-0 flex-col gap-3">
          <div className="flex h-5 min-w-0 items-center gap-2 text-[12.5px] text-muted-foreground">
            {p ? (
              <span className="truncate animate-in fade-in-0 duration-200" title={deinitSummary(p, bytes(p.bytes))}>
                {deinitSummary(p, bytes(p.bytes))}
              </span>
            ) : plan.error ? null : (
              slow && (
                <>
                  <Skeleton className="h-3 w-16" />
                  <Skeleton className="h-3 w-24" />
                  <Skeleton className="h-3 w-20" />
                </>
              )
            )}
          </div>

          <div
            className="min-w-0 overflow-y-auto overflow-x-hidden rounded-lg border px-3 py-2 text-[12.5px]"
            style={{ height: listHeight }}
          >
            {plan.error ? (
              <div className="font-mono text-[12px] text-destructive [overflow-wrap:anywhere]">
                {String(plan.error)}
              </div>
            ) : p ? (
              p.clones.length === 0 ? (
                <div className="flex h-5 items-center text-muted-foreground animate-in fade-in-0 duration-200">
                  No clones
                </div>
              ) : (
                <ul className="selectable min-w-0 animate-in fade-in-0 duration-200">
                  {p.clones.map((c) => {
                    const why = risks(c);
                    return (
                      <li key={c.name} className="flex h-5 min-w-0 items-center gap-2">
                        <span className="min-w-0 max-w-[40%] shrink-0 truncate font-mono" title={c.name}>
                          {c.name}
                        </span>
                        {c.branch && (
                          <span
                            className="flex min-w-0 flex-1 basis-0 items-center gap-1 font-mono text-[11.5px] text-muted-foreground"
                            title={c.branch}
                          >
                            <GitBranch className="size-3 shrink-0 text-faint" />
                            <span className="truncate">{c.branch}</span>
                          </span>
                        )}
                        {why.length > 0 && (
                          <span
                            className="ml-auto min-w-0 max-w-[45%] truncate text-[11.5px] text-amber"
                            title={why.join(" · ")}
                          >
                            {why.join(" · ")}
                          </span>
                        )}
                      </li>
                    );
                  })}
                </ul>
              )
            ) : (
              slow && (
                <ul aria-hidden>
                  {Array.from({ length: rows }, (_, i) => (
                    <li key={i} className="flex h-5 items-center gap-2">
                      <Skeleton className="h-3" style={{ width: `${28 + ((i * 17) % 22)}%` }} />
                      <Skeleton className="h-3" style={{ width: `${18 + ((i * 11) % 14)}%` }} />
                    </li>
                  ))}
                </ul>
              )
            )}
          </div>

          <div
            className={cn(
              "flex min-h-[76px] min-w-0 gap-2.5 rounded-lg border px-3 py-2.5 text-[12.5px] leading-relaxed",
              risky.length > 0 && "border-amber/30 bg-amber/[0.07]",
            )}
          >
            {!p ? (
              slow &&
              !plan.error && (
                <div className="flex flex-1 flex-col gap-2 pt-0.5">
                  <Skeleton className="h-3 w-[70%]" />
                  <Skeleton className="h-3 w-[90%]" />
                </div>
              )
            ) : risky.length > 0 ? (
              <div className="flex min-w-0 gap-2.5 animate-in fade-in-0 duration-200">
                <TriangleAlert className="mt-0.5 size-4 shrink-0 text-amber" />
                <div className="min-w-0">
                  <div className="font-medium [overflow-wrap:anywhere]">
                    {risky.length === 1
                      ? `${risky[0].name} holds work that only exists there, or is in use.`
                      : `${risky.length} clones hold work that only exists there, or are in use.`}
                  </div>
                  <label className="mt-1 flex items-start gap-2 text-muted-foreground">
                    <Switch checked={force} onCheckedChange={setForce} className="mt-0.5 scale-[0.8]" />
                    Remove anyway: uncommitted changes go for good, commits stay on their branches, busy clones are
                    unmounted
                  </label>
                </div>
              </div>
            ) : (
              <div className="flex min-w-0 gap-2.5 text-muted-foreground animate-in fade-in-0 duration-200">
                <CircleCheck className="mt-0.5 size-4 shrink-0 text-sage" />
                No clone holds uncommitted or unpushed work, and none is in use.
              </div>
            )}
          </div>
        </div>

        <AlertDialogFooter>
          <AlertDialogCancel className="h-8 text-[13px]">Cancel</AlertDialogCancel>
          <AlertDialogAction
            variant="destructive"
            disabled={!ready}
            className="h-8 text-[13px]"
            onClick={() => {
              if (!removeRepo) return;
              const { root, name } = removeRepo;
              startOp({ kind: "deinit", root, all: true, force: risky.length > 0 && force }).catch((e) =>
                toast.error(`Could not remove ${name} from clove`, { description: String(e) }),
              );
              // Its page is about to go; Activity shows the progress.
              const id = repos?.find((r) => r.root === root)?.id;
              if (id && path.startsWith(`/repo/${id}`)) void navigate({ to: "/" });
            }}
          >
            Remove from clove
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}
