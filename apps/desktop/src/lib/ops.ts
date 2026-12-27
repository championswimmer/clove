// Live state of long operations, fed by backend events. Every window keeps
// its own copy, so an op started from the menu-bar popover shows up in the
// main window's activity panel too.

import type { QueryClient } from "@tanstack/react-query";
import { useSyncExternalStore } from "react";
import { api } from "./api";
import { listen } from "./bridge";
import { bytes, ms, plural } from "./format";
import { getPrefs } from "./prefs";
import { restoreAllFromTrash, type Trashed } from "./restore";
import { toast } from "./toast";
import type {
  CloneInfo,
  Closed,
  DeinitAll,
  ErrorKind,
  OpEvent,
  OpFinished,
  OpRequest,
  OpStarted,
  Rewound,
  UpdateResult,
} from "./types";

export type StepState = {
  name: string;
  start: number;
  end?: number;
  took?: number;
  skipped?: string;
  failed?: boolean;
  output: string[];
};

export type Op = {
  id: string;
  req: OpRequest;
  title: string;
  subject: string;
  startedAt: number;
  finishedAt?: number;
  status: "running" | "ok" | "error";
  error?: string;
  /** Set when the failure is a refusal the UI acts on. */
  errorKind?: ErrorKind;
  /** Who holds the clone, for a refusal. */
  errorUsers?: string[];
  steps: StepState[];
  warnings: string[];
  /** Neutral notes, e.g. background servers clove stopped. */
  notes: string[];
  result?: unknown;
  dismissed: boolean;
};

const ops = new Map<string, Op>();
let snapshot: Op[] = [];
/** `snapshot` as of the last change other than a line of output. */
let states: Op[] = [];
const subs = new Set<() => void>();
const stateSubs = new Set<() => void>();
let flush: (() => void) | null = null;

const nextFrame =
  typeof requestAnimationFrame === "function" ? requestAnimationFrame : (f: () => void) => setTimeout(f, 16);

/** Lines of output reach views once a frame at most: a busy step prints hundreds a second. */
function emit(outputOnly = false) {
  snapshot = [...ops.values()].sort((a, b) => b.startedAt - a.startedAt);
  if (outputOnly) {
    if (!flush) {
      const f = () => {
        if (flush !== f) return;
        flush = null;
        for (const s of subs) s();
      };
      flush = f;
      nextFrame(f);
    }
    return;
  }
  flush = null;
  states = snapshot;
  for (const s of subs) s();
  for (const s of stateSubs) s();
}

function subscribe(cb: () => void) {
  subs.add(cb);
  return () => subs.delete(cb);
}

function subscribeStates(cb: () => void) {
  stateSubs.add(cb);
  return () => stateSubs.delete(cb);
}

/** Every op, re-rendering on each line of output too (once a frame). */
export function useOps(): Op[] {
  return useSyncExternalStore(subscribe, () => snapshot);
}

/**
 * Every op, re-rendering when one starts, moves to another step or ends, not
 * on its output: for views that don't show output, like the clone list.
 */
export function useOpStates(): Op[] {
  return useSyncExternalStore(subscribeStates, () => states);
}

export const getOps = (): Op[] => snapshot;

export function repoName(root: string) {
  return root.split("/").filter(Boolean).pop() ?? root;
}

export function describe(req: OpRequest): { title: string; subject: string } {
  const repo = repoName(req.root);
  switch (req.kind) {
    case "init":
      return { title: "Build golden image", subject: repo };
    case "refresh":
      return { title: "Refresh golden image", subject: repo };
    case "new":
      return {
        title: "New clone",
        subject: req.name || req.branch || (req.detach ? `detached at ${req.base ?? "base"}` : "generated name"),
      };
    case "remove":
      return { title: req.force_unmount ? "Force remove clone" : "Remove clone", subject: req.name };
    case "close":
      return { title: "Close PR and remove", subject: req.name };
    case "remove_worktree":
      return { title: "Remove git worktree", subject: repoName(req.path) };
    case "adopt":
      return { title: "Make a clone", subject: repoName(req.path) };
    case "deinit":
      return { title: req.all ? "Remove from clove" : "Delete golden image", subject: repo };
    case "move_live_in":
      return { title: "Move clones", subject: repo };
    case "fork":
      return { title: "Fork clone", subject: req.from };
    case "rewind":
      return { title: req.force ? "Rewind (forced)" : "Rewind clone", subject: `${req.name} to ${req.id ?? "latest"}` };
    case "update":
      return {
        title: req.step === "continue" ? "Finish update" : req.step === "abort" ? "Abort update" : "Update clone",
        subject: req.name,
      };
  }
}

function update(id: string, f: (op: Op) => void, outputOnly = false) {
  const op = ops.get(id);
  if (!op) return;
  const next = { ...op, steps: [...op.steps], warnings: [...op.warnings], notes: [...op.notes] };
  f(next);
  ops.set(id, next);
  emit(outputOnly);
}

/** Takes a finished operation off the list, Activity included (its ✕). */
export function forgetOp(id: string) {
  if (ops.delete(id)) emit();
}

export function dismissOp(id: string) {
  update(id, (op) => {
    op.dismissed = true;
  });
}

export function clearFinished() {
  for (const [id, op] of ops) if (op.status !== "running") ops.delete(id);
  emit();
}

export async function startOp(req: OpRequest): Promise<string> {
  return api.startOp(req);
}

let wired = false;

type Hooks = {
  onSuccess?: (op: Op) => void;
  toasts: boolean;
  /** This window shows op cards (OpsPanel): they say done or failed, so plain toasts would repeat them. */
  opCards?: boolean;
};

/** Subscribes this window to op events. Call once at startup. */
export function wireOps(qc: QueryClient, hooks: Hooks) {
  if (wired) return;
  wired = true;
  void listen<OpStarted>("op-started", (e) => {
    const { title, subject } = describe(e.op);
    ops.set(e.id, {
      id: e.id,
      req: e.op,
      title,
      subject,
      startedAt: e.at,
      status: "running",
      steps: [],
      warnings: [],
      notes: [],
      dismissed: false,
    });
    emit();
  });
  const onEvent = ({ id, at, event }: OpEvent) =>
    update(
      id,
      (op) => {
        const last = (name: string) => {
          for (let i = op.steps.length - 1; i >= 0; i--) {
            if (op.steps[i].name === name) {
              op.steps[i] = { ...op.steps[i] };
              return op.steps[i];
            }
          }
          return undefined;
        };
        switch (event.event) {
          case "start":
            op.steps.push({ name: event.step, start: at, output: [] });
            break;
          case "done": {
            const s = last(event.step);
            if (s) {
              s.end = at;
              s.took = event.took;
            }
            break;
          }
          case "skip":
            op.steps.push({ name: event.step, start: at, end: at, skipped: event.reason, output: [] });
            break;
          case "output": {
            const s = last(event.step);
            if (s) s.output = [...s.output.slice(-199), event.line];
            break;
          }
          case "warn":
            // A step's error starts with its label: it stopped there.
            for (let i = 0; i < op.steps.length; i++) {
              const s = op.steps[i];
              if (s.end === undefined && event.message.startsWith(`${s.name} failed`)) {
                op.steps[i] = { ...s, end: at, failed: true };
              }
            }
            op.warnings.push(event.message);
            break;
          case "info":
            op.notes.push(event.message);
            break;
        }
      },
      event.event === "output",
    );
  void listen<OpEvent>("op-event", onEvent);
  // The app sends lines of output in batches, a few per second.
  void listen<OpEvent[]>("op-events", (events) => {
    for (const e of events) onEvent(e);
  });
  void listen<OpFinished>("op-finished", (e) => {
    update(e.id, (op) => {
      op.finishedAt = e.at;
      op.status = e.ok ? "ok" : "error";
      op.error = e.error?.message;
      op.errorKind = e.error?.kind ?? undefined;
      op.errorUsers = e.error?.users;
      op.result = e.result;
      op.steps = op.steps.map((s) => (s.end === undefined ? { ...s, end: e.at, failed: !e.ok } : s));
    });
    const op = ops.get(e.id);
    void qc.invalidateQueries();
    if (!op) return;
    if (op.status === "ok") hooks.onSuccess?.(op);
    if (!hooks.toasts) return;
    if (op.status === "error" && op.errorKind === "cancelled") {
      // Not a failure: the image is as it was.
      forgetOp(op.id);
      toast.info(op.req.kind === "init" ? `Build of ${op.subject} cancelled` : `Refresh of ${op.subject} cancelled`, {
        id: `${op.id}:note`,
      });
      return;
    }
    const took = ms(e.at - op.startedAt);
    const later = (op.result as { when_free?: string[] } | null)?.when_free;
    const trashed = op.req.kind === "remove" ? trashId(op.result) : null;
    const upd = op.req.kind === "update" ? (op.result as UpdateResult | null) : null;
    // A note below says all the op card would, and more: the card goes.
    const note = () => (hooks.opCards ? dismissOp(op.id) : undefined);
    if (op.status === "ok" && upd?.result === "conflict" && op.req.kind === "update") {
      const { root, name } = op.req;
      note();
      void api.repoConfig(root).then((cfg) => {
        const resolver = cfg.config.update?.resolver;
        toast.warning(`${op.subject} has conflicts`, {
          id: `${op.id}:note`,
          duration: Number.POSITIVE_INFINITY,
          description: `In ${upd.files.join(", ")}. Fix and stage them, then Continue update from the clone's menu.`,
          action: resolver
            ? { label: `Resolve with ${resolverName(resolver)}`, onClick: () => resolveInTerminal(root, name) }
            : undefined,
        });
      });
    } else if (op.status === "ok" && upd?.result === "updated" && (upd.hint || upd.failed_steps.length)) {
      note();
      toast.success(doneTitle(op), {
        id: `${op.id}:note`,
        description: [upd.failed_steps.length ? `Setup failed: ${upd.failed_steps.join(", ")}.` : "", upd.hint ?? ""]
          .filter(Boolean)
          .join(" "),
      });
    } else if (op.status === "error" && op.req.kind === "rewind" && !op.req.force && op.errorKind === "busy") {
      // Rewinding unmounts the clone: say who holds it, and offer to go anyway.
      const req = op.req;
      forgetOp(op.id);
      toast.warning(`${req.name} is in use`, {
        id: `${op.id}:note`,
        duration: Number.POSITIVE_INFINITY,
        description: `By ${busyBy(op.errorUsers)}. Rewinding anyway unmounts it: shells inside need cd $PWD, editors may lose unsaved work.`,
        action: { label: "Rewind anyway", onClick: () => void startOp({ ...req, force: true }) },
      });
    } else if (op.status === "error" && op.req.kind === "update" && !op.req.autostash && op.errorKind === "dirty") {
      // Offer to set the changes aside for this update only.
      const req = op.req;
      forgetOp(op.id);
      toast.warning(`${req.name} has uncommitted changes`, {
        id: `${op.id}:note`,
        duration: Number.POSITIVE_INFINITY,
        description:
          "Commit them, or set them aside and reapply them after this update. The update.autostash setting does this every time.",
        action: { label: "Autostash and update", onClick: () => void startOp({ ...req, autostash: true }) },
      });
    } else if (op.status === "ok" && later) {
      note();
      toast.info(`${op.subject} is in use`, {
        id: `${op.id}:note`,
        description: `clove removes it once ${later.join(", ")} ${later.length === 1 ? "exits" : "exit"}.`,
      });
    } else if (op.status === "ok" && trashed && op.req.kind === "remove") {
      note();
      trashToast(qc, { root: op.req.root, id: trashed, name: op.req.name });
    } else if (hooks.opCards) {
      // The op's own card turns into the done (or failed) message.
      return;
    } else if (op.status === "ok") {
      const clone = op.req.kind === "new" || op.req.kind === "adopt" ? (op.result as CloneInfo | null) : null;
      toast.success(doneTitle(op), {
        id: op.id,
        description: op.warnings.length > 0 ? `${took}, ${plural(op.warnings.length, "warning")}` : took,
        action: clone?.path ? { label: "Copy path", onClick: () => void api.copy(clone.path) } : undefined,
      });
    } else {
      toast.error(`${op.title} failed`, { id: op.id, description: op.error });
    }
  });
}

/** Removals still under their trash toast, per repo: more of them join it, and one Undo brings them all back. */
const trashBatches = new Map<string, Trashed[]>();

function trashToast(qc: QueryClient, t: Trashed) {
  const batch = [...(trashBatches.get(t.root) ?? []), t];
  trashBatches.set(t.root, batch);
  const end = () => trashBatches.delete(t.root);
  toast.success(batch.length === 1 ? `Moved ${t.name} to the trash` : `Moved ${batch.length} clones to the trash`, {
    id: `trash:${t.root}`,
    duration: 10_000,
    description: batch.length > 1 ? batch.map((b) => b.name).join(", ") : undefined,
    action: {
      label: "Undo",
      onClick: () => {
        end();
        void restoreAllFromTrash(qc, batch);
      },
    },
    onDismiss: end,
    onAutoClose: end,
  });
}

/** The trash entry a removal made, when it went to the trash. */
export function trashId(result: unknown): string | null {
  const id = (result as { trash?: unknown } | null)?.trash;
  return typeof id === "string" ? id : null;
}

/** Who a busy refusal names; core says the same when lsof named nobody. */
function busyBy(users: string[] | undefined): string {
  return users?.length ? users.join(", ") : "a shell, editor or dev server";
}

/** "Claude" for `claude --model opus` (clove_core::update::resolver_name). */
export function resolverName(resolver: string): string {
  const word = (resolver.trim().split(/\s+/)[0] ?? "resolver").split("/").pop() ?? "resolver";
  return word.charAt(0).toUpperCase() + word.slice(1);
}

/** Opens the preferred terminal in the clone with the resolver running. */
export function resolveInTerminal(root: string, name: string) {
  api
    .resolveInTerminal(root, name, getPrefs().terminal)
    .catch((e) => toast.error(`Could not start the resolver for ${name}`, { description: String(e) }));
}

export function doneTitle(op: Op): string {
  switch (op.req.kind) {
    case "init":
      return `Golden image ready for ${op.subject}`;
    case "refresh":
      return `Golden image refreshed for ${op.subject}`;
    case "new": {
      const c = op.result as CloneInfo | null;
      return `Clone ${c?.name ?? op.subject} is ready`;
    }
    case "remove":
      return trashId(op.result) ? `Moved ${op.subject} to the trash` : `Removed ${op.subject}`;
    case "close": {
      const d = op.result as Closed | null;
      return d?.done.join(" · ") || `Closed ${op.subject}`;
    }
    case "remove_worktree":
      return `Removed ${op.subject}`;
    case "adopt": {
      const c = op.result as CloneInfo | null;
      return `${op.subject} is now clone ${c?.name ?? ""}`;
    }
    case "deinit": {
      const d = op.result as DeinitAll | null;
      if (!d) return `Deleted the golden image of ${op.subject}`;
      return `clove no longer manages ${op.subject}: ${plural(d.removed.length, "clone")} removed, ${bytes(d.freed_bytes)} freed`;
    }
    case "move_live_in":
      return `Clones of ${op.subject} now live in their folder`;
    case "fork": {
      const c = op.result as CloneInfo | null;
      return `Forked ${op.req.from} into ${c?.name ?? "a new clone"}`;
    }
    case "rewind": {
      const w = op.result as Rewound | null;
      return `${op.req.name} is back at ${w?.to ?? op.req.id ?? "its checkpoint"}`;
    }
    case "update": {
      const u = op.result as UpdateResult | null;
      if (!u) return `${op.subject} is back where it was`;
      if (u.result === "up_to_date") return `${op.subject} is up to date with ${u.base}`;
      if (u.result === "updated")
        return `${op.subject} is on ${u.base}${u.commits ? ` (${plural(u.commits, "new commit")})` : ""}`;
      return `${op.subject} has conflicts`;
    }
  }
}
