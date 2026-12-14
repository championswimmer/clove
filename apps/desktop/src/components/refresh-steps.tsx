import { Check, ChevronRight, Loader, Square, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { useNow } from "@/hooks/use-now";
import { ms } from "@/lib/format";
import { useRefreshLog } from "@/lib/queries";
import { buildTime, stepPosition, stepSecs } from "@/lib/refresh";
import type { RefreshStep } from "@/lib/types";
import { cn } from "@/lib/utils";

/**
 * A running golden build's steps, as the build records them: whoever runs
 * it (the app, the service, a terminal). A "Show log" disclosure tails the
 * lines `clove refresh` prints.
 */
export function RefreshSteps({
  root,
  steps,
  className,
  listClassName,
}: {
  root: string;
  steps: RefreshStep[];
  className?: string;
  /** The list's height cap: it scrolls to keep the running step in view. */
  listClassName?: string;
}) {
  const now = useNow(true, 1000);
  const [showLog, setShowLog] = useState(false);
  const pos = stepPosition(steps);
  const ended = steps.filter((s) => s.state !== "pending" && s.state !== "running").length;
  const list = useRef<HTMLOListElement>(null);
  const running = steps.findIndex((s) => s.state === "running");

  // biome-ignore lint/correctness/useExhaustiveDependencies: runs when the running step moves on.
  useEffect(() => {
    const el = list.current?.querySelector<HTMLElement>("[data-running]");
    if (el && list.current) {
      const box = list.current;
      const top = el.offsetTop;
      if (top < box.scrollTop || top + el.offsetHeight > box.scrollTop + box.clientHeight) {
        box.scrollTop = Math.max(0, top - box.clientHeight / 2);
      }
    }
  }, [running]);

  if (!pos) return null;
  return (
    <div className={cn("text-[12.5px]", className)}>
      <div className="mb-1.5 flex items-center gap-2">
        <span className="font-medium">
          Step <span className="font-mono tabular-nums">{pos.at}</span> of{" "}
          <span className="font-mono tabular-nums">{pos.of}</span>
        </span>
        <div className="h-1 flex-1 overflow-hidden rounded-full bg-foreground/[0.06]">
          <span
            className="block h-full rounded-full bg-bottle transition-[width] duration-500"
            style={{ width: `${(ended / pos.of) * 100}%` }}
          />
        </div>
        <button
          type="button"
          aria-expanded={showLog}
          onClick={() => setShowLog(!showLog)}
          className="flex items-center gap-0.5 rounded px-1 py-0.5 text-[12px] text-muted-foreground hover:bg-accent hover:text-foreground"
        >
          <ChevronRight className={cn("size-3.5 transition-transform", showLog && "rotate-90")} />
          {showLog ? "Hide log" : "Show log"}
        </button>
      </div>
      <ol ref={list} aria-label="Refresh steps" className={cn("relative overflow-y-auto", listClassName)}>
        {steps.map((s, i) => (
          <StepRow key={`${s.name}-${i}`} step={s} now={now} />
        ))}
      </ol>
      {showLog && <RefreshLog root={root} />}
    </div>
  );
}

function StepRow({ step: s, now }: { step: RefreshStep; now: number }) {
  const secs = stepSecs(s, now);
  const quiet = s.state === "pending" || s.state === "unchanged" || s.state === "skipped";
  return (
    <li
      data-running={s.state === "running" ? "" : undefined}
      data-state={s.state}
      className={cn(
        "flex h-[22px] items-center gap-2 rounded px-1",
        s.state === "running" && "bg-bottle-soft/60",
        quiet && "text-faint",
      )}
    >
      <StepIcon state={s.state} />
      <span
        className={cn(
          "min-w-0 flex-1 truncate font-mono text-[11.5px]",
          s.state === "running" && "font-medium text-foreground",
          s.state === "done" && "text-muted-foreground",
          s.state === "failed" && "text-destructive",
        )}
        title={s.detail ?? undefined}
      >
        {s.name}
      </span>
      <span
        className={cn(
          "shrink-0 font-mono text-[11px] tabular-nums",
          quiet ? "text-faint" : "text-muted-foreground",
          s.state === "running" && "text-bottle",
        )}
      >
        {s.state === "unchanged"
          ? `unchanged since gen ${s.since_gen ?? "?"}`
          : s.state === "skipped"
            ? (s.detail ?? "skipped")
            : s.state === "pending"
              ? ""
              : s.state === "failed"
                ? "failed"
                : s.state === "cancelled"
                  ? "cancelled"
                  : secs == null
                    ? ""
                    : s.state === "running"
                      ? buildTime(secs)
                      : ms(secs * 1000)}
      </span>
    </li>
  );
}

function StepIcon({ state }: { state: RefreshStep["state"] }) {
  const box = "flex size-3.5 shrink-0 items-center justify-center";
  switch (state) {
    case "done":
      return (
        <span className={cn(box, "text-sage")}>
          <Check className="size-3" strokeWidth={3} />
        </span>
      );
    case "running":
      return (
        <span className={cn(box, "text-bottle")}>
          <Loader className="size-3 animate-spin [animation-duration:1.4s]" />
        </span>
      );
    case "failed":
      return (
        <span className={cn(box, "text-destructive")}>
          <X className="size-3" strokeWidth={3} />
        </span>
      );
    case "cancelled":
      return (
        <span className={cn(box, "text-amber")}>
          <Square className="size-2.5" />
        </span>
      );
    case "unchanged":
    case "skipped":
      return (
        <span className={box}>
          <span className="h-px w-2 bg-faint" />
        </span>
      );
    default:
      return (
        <span className={box}>
          <span className="size-1.5 rounded-full border border-faint" />
        </span>
      );
  }
}

/** The build's log, newest at the bottom, following it unless scrolled up. */
function RefreshLog({ root }: { root: string }) {
  const { data } = useRefreshLog(root, true);
  const box = useRef<HTMLPreElement>(null);
  const follow = useRef(true);
  const lines = data ?? [];
  // biome-ignore lint/correctness/useExhaustiveDependencies: runs as lines arrive.
  useEffect(() => {
    const el = box.current;
    if (el && follow.current) el.scrollTop = el.scrollHeight;
  }, [lines.length, lines[lines.length - 1]]);
  return (
    <pre
      ref={box}
      data-log=""
      onScroll={(event) => {
        const el = event.currentTarget;
        follow.current = el.scrollHeight - el.scrollTop - el.clientHeight < 8;
      }}
      className="selectable mt-2 max-h-[180px] overflow-auto rounded-md bg-foreground/[0.04] px-2.5 py-2 font-mono text-[11px] leading-[1.55] text-muted-foreground"
    >
      {lines.length ? lines.join("\n") : "No output yet."}
    </pre>
  );
}
