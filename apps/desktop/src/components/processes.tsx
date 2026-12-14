import { useQueryClient } from "@tanstack/react-query";
import { Activity, CircleStop } from "lucide-react";
import { useEffect, useState } from "react";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Skeleton } from "@/components/ui/skeleton";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { ago } from "@/lib/format";
import { stopProcesses, useClones, useProcesses } from "@/lib/queries";
import type { CloneProcess } from "@/lib/types";
import { setUi, useUi } from "@/lib/ui";
import { cn } from "@/lib/utils";

/** Where a process runs: "Ghostty › claude", "tmux", or "no app" for a daemon. */
export function runsIn(p: CloneProcess) {
  if (p.app && p.via) return `${p.app} › ${p.via}`;
  return p.app ?? p.via ?? "no app";
}

/** "zsh, node in Ghostty": who holds a clone, in a few words. */
/** The processes that make a clone "in use": not helpers clove stops itself. */
export const busy = (procs: CloneProcess[] | undefined) => (procs ?? []).filter((p) => !p.helper);

export function holders(procs: CloneProcess[]) {
  const names = [...new Set(procs.map((p) => p.label))];
  const app = procs.find((p) => p.app)?.app;
  const shown = names.length > 3 ? `${names.slice(0, 3).join(", ")} +${names.length - 3}` : names.join(", ");
  return app ? `${shown} in ${app}` : shown;
}

/** A few lines for a tooltip: what runs, its ports, and where. */
export function ProcessesBrief({ procs, max = 5 }: { procs: CloneProcess[]; max?: number }) {
  const where = (p: CloneProcess) => [p.app, p.via].filter(Boolean).join(" › ");
  return (
    <div className="flex min-w-[180px] flex-col gap-1">
      <div className="text-[11px] text-muted-foreground">In use by {plural(procs.length)}</div>
      {procs.slice(0, max).map((p) => (
        <div key={p.pid} className="flex items-baseline gap-2 text-[12px]">
          <span className="font-medium">{p.label}</span>
          {p.ports.length > 0 && (
            <span className="font-mono text-[11px] text-muted-foreground">{p.ports.map((x) => `:${x}`).join(" ")}</span>
          )}
          {where(p) && <span className="ml-auto pl-3 text-[11px] text-muted-foreground">{where(p)}</span>}
        </div>
      ))}
      {procs.length > max && <div className="text-[11px] text-muted-foreground">+{procs.length - max} more</div>}
      <div className="text-[11px] text-faint">Click to see them all</div>
    </div>
  );
}

const plural = (n: number) => `${n} process${n === 1 ? "" : "es"}`;

/** A button that asks once more before it acts: click, then click "Stop?" within 4s. */
function StopButton({ label, onStop, all }: { label: string; onStop: () => void; all?: number }) {
  const [armed, setArmed] = useState(false);
  useEffect(() => {
    if (!armed) return;
    const t = window.setTimeout(() => setArmed(false), 4000);
    return () => window.clearTimeout(t);
  }, [armed]);
  if (armed)
    return (
      <Button
        size="xs"
        variant="destructive"
        className="h-6 text-[11.5px]"
        autoFocus
        onBlur={() => setArmed(false)}
        onClick={() => {
          setArmed(false);
          onStop();
        }}
      >
        {all ? `Stop ${plural(all)}?` : "Stop?"}
      </Button>
    );
  return all ? (
    <Button size="xs" variant="outline" className="h-6 text-[11.5px]" onClick={() => setArmed(true)}>
      <CircleStop className="size-3" /> Stop all
    </Button>
  ) : (
    <Tooltip>
      <TooltipTrigger asChild>
        <Button
          variant="ghost"
          size="icon-xs"
          className="text-muted-foreground hover:bg-destructive/10 hover:text-destructive"
          aria-label={label}
          onClick={() => setArmed(true)}
        >
          <CircleStop />
        </Button>
      </TooltipTrigger>
      <TooltipContent>{label}</TooltipContent>
    </Tooltip>
  );
}

/**
 * The processes using one clone, each with a stop button (asks once more).
 * Kept ones (clove itself, another user's) say why instead.
 */
export function ProcessRows({
  root,
  name,
  procs,
  className,
}: {
  root: string;
  name: string;
  procs: CloneProcess[];
  className?: string;
}) {
  const qc = useQueryClient();
  return (
    <ul className={cn("flex flex-col", className)} aria-label={`Processes in ${name}`}>
      {procs.map((p) => (
        <li
          key={p.pid}
          className="group flex min-h-9 items-center gap-3 rounded-md px-2 py-1 hover:bg-foreground/[0.03]"
        >
          <div className="min-w-0 flex-1">
            <div className="flex min-w-0 items-baseline gap-2 text-[12.5px]">
              <span className={cn("shrink-0 font-medium", (p.keep || p.helper) && "text-muted-foreground")}>
                {p.label}
              </span>
              {p.helper && (
                <Tooltip>
                  <TooltipTrigger asChild>
                    <span className="shrink-0 rounded-full bg-foreground/[0.05] px-1.5 text-[10.5px] leading-[16px] text-muted-foreground">
                      helper
                    </span>
                  </TooltipTrigger>
                  <TooltipContent>clove stops it itself before unmount, remove or rename</TooltipContent>
                </Tooltip>
              )}
              <span className="shrink-0 font-mono text-[11px] text-faint tabular-nums">{p.pid}</span>
              <span className="truncate text-muted-foreground">{runsIn(p)}</span>
              {p.ports.map((port) => (
                <span
                  key={port}
                  className="shrink-0 rounded-full bg-bottle-soft px-1.5 font-mono text-[10.5px] leading-[16px] text-bottle"
                >
                  :{port}
                </span>
              ))}
              {p.age_secs !== null && (
                <span className="ml-auto shrink-0 text-[11px] text-faint">{ago(p.age_secs).replace(" ago", "")}</span>
              )}
            </div>
            {p.args && (
              <Tooltip>
                <TooltipTrigger asChild>
                  <div className="truncate font-mono text-[11px] text-faint">{p.args}</div>
                </TooltipTrigger>
                <TooltipContent className="max-w-[480px] break-all font-mono">{p.args}</TooltipContent>
              </Tooltip>
            )}
          </div>
          {p.keep ? (
            <Tooltip>
              <TooltipTrigger asChild>
                <span className="shrink-0 px-1 text-[11px] text-faint">kept</span>
              </TooltipTrigger>
              <TooltipContent>clove won't stop it: {p.keep}</TooltipContent>
            </Tooltip>
          ) : (
            <StopButton
              label={`Stop ${p.label} (pid ${p.pid})`}
              onStop={() => void stopProcesses(qc, root, name, [p.pid], false, procs)}
            />
          )}
        </li>
      ))}
    </ul>
  );
}

/** "Stop all" for a clone's processes, asking once more; nothing when none may be stopped. */
export function StopAll({ root, name, procs }: { root: string; name: string; procs: CloneProcess[] }) {
  const qc = useQueryClient();
  const n = procs.filter((p) => !p.keep).length;
  if (!n) return null;
  return <StopButton label="Stop all" all={n} onStop={() => void stopProcesses(qc, root, name, null, false, procs)} />;
}

/** A clone's processes as a details section: polled fast while it shows. */
export function ProcessesSection({ root, name, removing }: { root: string; name: string; removing?: boolean }) {
  const { data, isLoading } = useProcesses(root, true);
  const procs = data?.[name] ?? [];
  return (
    <div className="flex min-w-0 flex-col gap-1.5">
      <div className="flex items-center gap-2">
        <h3 className="text-[11px] font-medium tracking-wide text-muted-foreground uppercase">Processes</h3>
        {removing && busy(procs).length > 0 && (
          <span className="text-[11.5px] text-amber">Removal waits for these to exit</span>
        )}
        <div className="ml-auto">
          <StopAll root={root} name={name} procs={procs} />
        </div>
      </div>
      {isLoading ? (
        <Skeleton className="h-4 w-48" />
      ) : procs.length === 0 ? (
        <span className="text-[12px] text-faint">Nothing uses it.</span>
      ) : (
        <ProcessRows root={root} name={name} procs={procs} className="-mx-2" />
      )}
    </div>
  );
}

/** A small "in use" pill for a clone's row: opens its processes. */
export function InUse({ root, name, procs: all }: { root: string; name: string; procs: CloneProcess[] | undefined }) {
  const procs = busy(all);
  if (!procs.length) return null;
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <button
          type="button"
          onMouseDown={(e) => e.stopPropagation()}
          onClick={(e) => {
            e.stopPropagation();
            setUi({ processes: { root, clone: name } });
          }}
          className="flex shrink-0 items-center gap-1 rounded-full bg-foreground/[0.05] px-1.5 text-[11px] leading-[18px] text-muted-foreground hover:bg-foreground/[0.09] hover:text-foreground"
        >
          <Activity className="size-3" />
          {procs.length}
        </button>
      </TooltipTrigger>
      <TooltipContent className="p-2">
        <ProcessesBrief procs={procs} />
      </TooltipContent>
    </Tooltip>
  );
}

/** The processes using a clone, or every clone of a repo, to stop them. */
export function ProcessesDialog() {
  const { processes: open } = useUi();
  const root = open?.root;
  const { data, isLoading } = useProcesses(open ? root : undefined, true);
  const { data: clones } = useClones(open ? root : undefined);
  const close = () => setUi({ processes: null });
  const groups = Object.entries(data ?? {}).filter(([n, l]) => (open?.clone ? n === open.clone : l.length > 0));
  const pending = (n: string) => clones?.find((c) => c.name === n)?.removing_when_free;
  return (
    <Dialog open={!!open} onOpenChange={(o) => !o && close()}>
      <DialogContent width="lg" className="gap-4">
        <DialogHeader>
          <DialogTitle className="text-[15px]">
            {open?.clone ? (
              <>
                Processes in <span className="font-mono">{open.clone}</span>
              </>
            ) : (
              "Processes using clones"
            )}
          </DialogTitle>
          <DialogDescription className="text-[13px] leading-relaxed">
            Stopping one closes it as its window would: shells get a hangup, the rest a request to quit. clove never
            stops itself or another user's processes.
          </DialogDescription>
        </DialogHeader>
        <div className="max-h-[min(440px,60vh)] overflow-y-auto">
          {isLoading && <Skeleton className="h-4 w-56" />}
          {!isLoading && groups.every(([, l]) => l.length === 0) && (
            <p className="py-5 text-center text-[12.5px] text-muted-foreground">
              {open?.clone ? "Nothing uses it." : "Nothing uses any clone."}
            </p>
          )}
          {root &&
            groups
              .filter(([, l]) => l.length > 0)
              .map(([name, procs]) => (
                <section key={name} className="mb-3 last:mb-0">
                  <div className="mb-1 flex items-center gap-2">
                    {!open?.clone && <span className="font-mono text-[12.5px] font-medium">{name}</span>}
                    {pending(name) && (
                      <span className="text-[11.5px] text-amber">Removing when free: it goes once these exit</span>
                    )}
                    <div className="ml-auto">
                      <StopAll root={root} name={name} procs={procs} />
                    </div>
                  </div>
                  <ProcessRows root={root} name={name} procs={procs} className="-mx-2" />
                </section>
              ))}
        </div>
      </DialogContent>
    </Dialog>
  );
}
