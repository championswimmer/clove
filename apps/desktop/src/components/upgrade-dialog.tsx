import { useQueryClient } from "@tanstack/react-query";
import { ArrowUpRight, Check, CircleAlert, Loader, Minus, RotateCw, TriangleAlert } from "lucide-react";
import { type ReactNode, useState } from "react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogTitle } from "@/components/ui/dialog";
import { api } from "@/lib/api";
import { listen } from "@/lib/bridge";
import { ms } from "@/lib/format";
import { keys, useCheckUpgradeNow, useUpgrade } from "@/lib/queries";
import type { CloveEvent, Upgraded, UpgradeState } from "@/lib/types";
import { setUi, useUi } from "@/lib/ui";
import { cn } from "@/lib/utils";

/** The CLI on PATH runs a different version than this app. */
export function skew(s: UpgradeState): string | null {
  return s.cli_version && s.cli_version !== s.current ? s.cli_version : null;
}

/** One step of the CLI side of an update, as the dialog lists it. */
type Step = { step: string; state: "running" | "done" | "skipped"; took?: number; reason?: string };

/**
 * An update in place, in two parts. The CLI side (tap, formula, service)
 * runs here with its steps listed; the app only quits to have its bundle
 * replaced, then opens again.
 */
type Run =
  | { phase: "cli"; steps: Step[] }
  | { phase: "app"; steps: Step[]; to: string }
  | { phase: "done"; steps: Step[]; result: Upgraded }
  | { phase: "error"; steps: Step[]; error: string };

const STEP_LABELS: Record<string, string> = {
  "update tap": "Update the Homebrew tap",
  "upgrade clove": "Upgrade the clove CLI",
  "restart service": "Restart the background service",
};

function onStep(steps: Step[], e: CloveEvent): Step[] {
  switch (e.event) {
    case "start":
      return [...steps, { step: e.step, state: "running" }];
    case "done":
      return steps.map((s) => (s.step === e.step ? { ...s, state: "done", took: e.took } : s));
    case "skip":
      return [...steps, { step: e.step, state: "skipped", reason: e.reason }];
    default:
      return steps;
  }
}

/**
 * New release, release notes and the way to get it: in place for Homebrew
 * installs, the download page otherwise.
 */
export function UpgradeDialog() {
  const { upgrade: open } = useUi();
  const { data: s } = useUpgrade();
  const qc = useQueryClient();
  const check = useCheckUpgradeNow();
  const [run, setRun] = useState<Run | null>(null);
  const busy = run?.phase === "cli" || run?.phase === "app";

  const close = () => {
    if (busy) return;
    if (run?.phase === "done" || run?.phase === "error") setRun(null);
    setUi({ upgrade: false });
    if (s?.upgrade_error) {
      void api.clearUpgradeError().then(() => qc.invalidateQueries({ queryKey: keys.upgrade }));
    }
  };

  if (!s) return null;
  const latest = s.latest;
  const inPlace = s.app_source === "brew" && s.cli === "brew";
  const cliSkew = skew(s);

  const update = async () => {
    let steps: Step[] = [];
    setRun({ phase: "cli", steps });
    const unlisten = await listen<CloveEvent>("upgrade-progress", (e) => {
      steps = onStep(steps, e);
      setRun((r) => (r && r.phase === "cli" ? { ...r, steps } : r));
    });
    let result: Upgraded;
    try {
      result = await api.upgradeCli();
    } catch (e) {
      setRun({ phase: "error", steps, error: String(e) });
      return;
    } finally {
      unlisten();
    }
    void qc.invalidateQueries({ queryKey: keys.upgrade });
    if (!result.app_ready) {
      setRun({ phase: "done", steps, result });
      return;
    }
    setRun({ phase: "app", steps, to: result.app_ready });
    // Long enough to read before the window goes.
    await new Promise((r) => setTimeout(r, 1200));
    try {
      await api.startUpgrade(true);
    } catch (e) {
      setRun({ phase: "error", steps, error: String(e) });
      toast.error("Could not start the update", { description: String(e) });
    }
  };

  let title: string;
  let lead: ReactNode;
  let action: ReactNode = null;
  if (s.restart_to) {
    title = `clove ${s.restart_to} is installed`;
    lead = `This window still runs ${s.current}. Restart to use the new version.`;
    action = (
      <Button size="sm" className="h-8 text-[13px]" onClick={() => void api.restartApp()}>
        <RotateCw /> Restart clove
      </Button>
    );
  } else if (s.available && latest) {
    title = `clove ${latest.version} is available`;
    lead = inPlace ? (
      cliSkew ? (
        `You have ${s.current}, and the clove CLI is ${cliSkew}. clove quits, upgrades both to ${latest.version} with Homebrew, and opens again.`
      ) : (
        `You have ${s.current}. clove quits, upgrades it and the clove CLI with Homebrew, and opens again.`
      )
    ) : (
      <>
        You have {s.current}.{" "}
        {s.app_source === "brew"
          ? `The clove CLI${s.cli_path ? ` at ${s.cli_path}` : ""} isn't from Homebrew, so update by hand.`
          : "This app wasn't installed with Homebrew: download the new version."}
      </>
    );
    action = inPlace ? (
      <Button size="sm" className="h-8 text-[13px]" disabled={busy} onClick={() => void update()}>
        {busy && <Loader className="animate-spin" />}
        {busy ? "Updating…" : "Update and restart"}
      </Button>
    ) : (
      <Button size="sm" className="h-8 text-[13px]" onClick={() => void api.openRelease(latest.url)}>
        Download <ArrowUpRight />
      </Button>
    );
  } else {
    title = `clove ${s.current} is up to date`;
    lead = s.error ? `The last check failed: ${s.error}` : "There is no newer release.";
    action = (
      <Button
        size="sm"
        variant="outline"
        className="h-8 text-[13px]"
        disabled={check.isPending}
        onClick={() => check.mutate()}
      >
        {check.isPending && <Loader className="animate-spin" />}
        Check again
      </Button>
    );
  }

  if (run?.phase === "cli") {
    title = `Updating to clove ${latest?.version ?? ""}`.trim();
    lead = "The CLI and the background service first. clove stays open for this part.";
  } else if (run?.phase === "app") {
    title = `Installing clove ${run.to}`;
    lead = "clove closes now and reopens on the new version in a few seconds.";
  } else if (run?.phase === "done") {
    const r = run.result;
    title = r.to && r.to !== r.from ? `clove CLI ${r.to} is installed` : "The clove CLI is up to date";
    lead = r.app_pending
      ? `The app's ${r.app_pending} isn't in Homebrew yet: the release is still publishing it. Update again in a few minutes.`
      : "There is no newer app in Homebrew yet. Update again in a few minutes.";
    action = null;
  } else if (run?.phase === "error") {
    title = "The update stopped";
    lead = `This is still ${s.current}. Full output: ~/.clove/logs/upgrade.log`;
    action = (
      <Button size="sm" className="h-8 text-[13px]" onClick={() => void update()}>
        <RotateCw /> Try again
      </Button>
    );
  }

  return (
    <Dialog open={open} onOpenChange={(o) => !o && close()}>
      <DialogContent className="max-w-[520px] gap-4 rounded-xl sm:max-w-[520px]">
        <div className="grid gap-1.5">
          <DialogTitle className="text-[15px]">{title}</DialogTitle>
          <DialogDescription className="text-[13px] leading-relaxed">{lead}</DialogDescription>
        </div>

        {s.upgrade_error && (
          <Notice tone="error" icon={<CircleAlert />}>
            <div className="font-medium">The last update failed; this is still {s.current}.</div>
            <pre className="mt-1 max-h-28 overflow-auto font-mono text-[11.5px] whitespace-pre-wrap text-muted-foreground">
              {s.upgrade_error}
            </pre>
            <div className="mt-1 text-muted-foreground">Full output: ~/.clove/logs/upgrade.log</div>
          </Notice>
        )}

        {/* An in-place update brings the CLI along, so the lead covers the skew. */}
        {cliSkew && !s.restart_to && !(inPlace && s.available) && (
          <Notice tone="warn" icon={<TriangleAlert />}>
            The <span className="font-mono">clove</span> CLI is {cliSkew} and this app is {s.current}. The background
            service and agent hooks run the CLI, so keep them on the same version.
          </Notice>
        )}

        {run && (
          <ul className="grid gap-1.5 rounded-lg border bg-muted/30 px-3.5 py-3 text-[12.5px]">
            {run.steps.map((st) => (
              <StepRow key={st.step} step={st} />
            ))}
            {run.phase === "cli" && run.steps.every((st) => st.state !== "running") && (
              <StepRow step={{ step: "Checking the release", state: "running" }} />
            )}
            {run.phase === "app" && <StepRow step={{ step: `Install the app and reopen`, state: "running" }} />}
          </ul>
        )}

        {run?.phase === "error" && (
          <Notice tone="error" icon={<CircleAlert />}>
            <pre className="max-h-28 overflow-auto font-mono text-[11.5px] whitespace-pre-wrap">{run.error}</pre>
          </Notice>
        )}

        {!run && s.available && latest?.notes && (
          <div className="max-h-[300px] overflow-auto rounded-lg border bg-muted/30 px-3.5 py-3">
            <Notes text={latest.notes} />
          </div>
        )}

        {run?.phase === "app" && (
          <p className="text-[12px] text-muted-foreground">If it doesn't come back, see ~/.clove/logs/upgrade.log.</p>
        )}

        <div className="flex items-center justify-between gap-2">
          {latest ? (
            <Button
              variant="link"
              size="sm"
              className="h-8 px-0 text-[12.5px] text-muted-foreground"
              onClick={() => void api.openRelease(latest.url)}
            >
              Release on GitHub <ArrowUpRight />
            </Button>
          ) : (
            <span />
          )}
          <div className="flex gap-2">
            <Button variant="outline" size="sm" className="h-8 text-[13px]" disabled={busy} onClick={close}>
              {!run && (s.available || s.restart_to) ? "Later" : "Close"}
            </Button>
            {action}
          </div>
        </div>
      </DialogContent>
    </Dialog>
  );
}

function StepRow({ step: st }: { step: Step }) {
  return (
    <li className="flex items-center gap-2">
      <span className="flex size-4 shrink-0 items-center justify-center [&_svg]:size-3.5">
        {st.state === "running" ? (
          <Loader className="animate-spin text-muted-foreground" />
        ) : st.state === "done" ? (
          <Check className="text-sage" />
        ) : (
          <Minus className="text-faint" />
        )}
      </span>
      <span className={cn("min-w-0 flex-1 truncate", st.state === "skipped" && "text-muted-foreground")}>
        {STEP_LABELS[st.step] ?? st.step}
        {st.reason && <span className="text-faint"> · {st.reason}</span>}
      </span>
      {st.took != null && <span className="font-mono text-[11.5px] text-faint">{ms(st.took)}</span>}
    </li>
  );
}

function Notice({ tone, icon, children }: { tone: "warn" | "error"; icon: ReactNode; children: ReactNode }) {
  const [box, ink] =
    tone === "warn"
      ? ["border-amber/30 bg-amber/[0.07]", "text-amber"]
      : ["border-destructive/30 bg-destructive/[0.06]", "text-destructive"];
  return (
    <div className={cn("flex gap-2.5 rounded-lg border px-3 py-2.5 text-[12.5px] leading-relaxed", box)}>
      <span className={cn("mt-0.5 shrink-0 [&_svg]:size-4", ink)}>{icon}</span>
      <div className="min-w-0">{children}</div>
    </div>
  );
}

/** GitHub's generated notes: headings, bullets and bold, nothing fancier. */
function Notes({ text }: { text: string }) {
  const plain = (s: string) => s.replace(/\*\*(.+?)\*\*/g, "$1").replace(/`([^`]+)`/g, "$1");
  return (
    <div className="grid gap-1 text-[12.5px] leading-relaxed">
      {text
        .split("\n")
        .map((l) => l.trimEnd())
        .filter((l, i, all) => l !== "" || (i > 0 && all[i - 1] !== ""))
        .map((l, i) => {
          const key = `${i}:${l}`;
          if (/^#{1,6}\s/.test(l)) {
            return (
              <div key={key} className="mt-1 font-medium first:mt-0">
                {plain(l.replace(/^#+\s*/, ""))}
              </div>
            );
          }
          const bullet = /^\s*[-*]\s+(.*)$/.exec(l);
          if (bullet) {
            return (
              <div key={key} className="flex gap-2 text-muted-foreground">
                <span className="text-faint">•</span>
                <span className="min-w-0 break-words">{plain(bullet[1])}</span>
              </div>
            );
          }
          if (l === "") return <div key={key} className="h-1" />;
          return (
            <div key={key} className="break-words text-muted-foreground">
              {plain(l)}
            </div>
          );
        })}
    </div>
  );
}
