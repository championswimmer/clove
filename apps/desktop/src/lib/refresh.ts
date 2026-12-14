// A golden build in progress: the app's own op, or one another process runs
// (the background service, a terminal) that only the repo's status shows.

import type { QueryClient } from "@tanstack/react-query";
import { api } from "./api";
import type { Op } from "./ops";
import { keys } from "./queries";
import { toast } from "./toast";
import type { RefreshProgress, RefreshStep, RepoStatus } from "./types";

/** clove_core::WAIT_STEP: a refresh waiting for another one to finish. */
export const WAIT_STEP = "wait for other refresh";

export function isGoldenOp(o: Op, root: string): boolean {
  return o.status === "running" && o.req.root === root && (o.req.kind === "refresh" || o.req.kind === "init");
}

/** The build the repo's status reports, unless it is one of ours (the op shows it). */
export function backgroundBuild(status: RepoStatus, ops: Op[]): RefreshProgress | null {
  if (ops.some((o) => isGoldenOp(o, status.root))) return null;
  return status.refresh ?? null;
}

/** Who runs it, as people say it: the service runs `refresh --all-repos`. */
export function buildOwner(p: RefreshProgress): string {
  if (p.command.includes("--all-repos")) return "the background service";
  if (p.command.includes("refresh") || p.command.includes("init")) return "a terminal";
  return "another clove";
}

/** Seconds on its current step, or since it started. */
export function buildElapsed(p: RefreshProgress, nowMs: number): number | null {
  const at = p.step_since ?? p.since;
  return at == null ? null : Math.max(0, nowMs / 1000 - at);
}

/** "42s", "3m 05s": a build's time on its step, to the second. */
export function buildTime(secs: number): string {
  const s = Math.floor(secs);
  if (s < 60) return `${s}s`;
  return `${Math.floor(s / 60)}m ${(s % 60).toString().padStart(2, "0")}s`;
}

/** The step running now, 1-based, out of how many: "step 12 of 31". Null without steps. */
export function stepPosition(steps: RefreshStep[] | undefined): { at: number; of: number } | null {
  if (!steps?.length) return null;
  const running = steps.findIndex((s) => s.state === "running");
  const ended = steps.filter((s) => s.state !== "pending" && s.state !== "running").length;
  return { at: running >= 0 ? running + 1 : Math.min(ended + 1, steps.length), of: steps.length };
}

/** The map's words under the bulb: "12/31 · warm mise", or the step alone. */
export function refreshLabel(p: RefreshProgress | null | undefined, fallback: string | null): string | null {
  const step = p?.step ?? fallback;
  const pos = stepPosition(p?.steps);
  if (!pos) return step;
  return step ? `${pos.at}/${pos.of} · ${step}` : `${pos.at}/${pos.of}`;
}

/** Seconds a step has run, or took. */
export function stepSecs(s: RefreshStep, nowMs: number): number | null {
  if (s.state === "running") return s.started_at == null ? null : Math.max(0, nowMs / 1000 - s.started_at);
  return s.ms == null ? null : s.ms / 1000;
}

/** Asks the running build to stop and says what happened. */
export async function cancelRefresh(qc: QueryClient, root: string, name: string) {
  try {
    const p = await api.cancelRefresh(root);
    if (!p) toast.info(`No refresh is running for ${name}`);
  } catch (e) {
    toast.error(`Could not cancel the refresh of ${name}`, { description: String(e) });
  }
  void qc.invalidateQueries({ queryKey: keys.status(root) });
  void qc.invalidateQueries({ queryKey: keys.repos });
}
