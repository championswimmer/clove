import {
  ArrowDown,
  ArrowUp,
  Check,
  ChevronRight,
  Ellipsis,
  GitBranch,
  GitCommitHorizontal,
  GitFork,
  History,
  TriangleAlert,
} from "lucide-react";
import { type MouseEvent, type ReactNode, useState } from "react";
import { Button } from "@/components/ui/button";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { useCloneActions } from "@/hooks/use-clone-actions";
import { attentionText } from "@/lib/attention";
import { type CloneAction, type CloneActionId, pick } from "@/lib/clone-actions";
import type { TreeRow } from "@/lib/fork-tree";
import { bytes, since } from "@/lib/format";
import { useSessions } from "@/lib/queries";
import type { CloneInfo, CloneProcess, MergeCheck } from "@/lib/types";
import { setUi } from "@/lib/ui";
import { cn } from "@/lib/utils";
import { CloneMenu, CloneMenuItems } from "./clone-menu";
import { PointerMenu } from "./pointer-menu";
import { holders, InUse, busy as inUseBy } from "./processes";
import { SessionSubtitle, SessionsPill } from "./sessions";
import { StatusDot } from "./status-dot";

// Columns by pane width. Narrow: no hover actions (the ••• menu, the keys and
// the map's ring have them), so the name keeps its room. Medium: actions on
// hover. Wide: actions inline, with Update too. The name takes what's left.
export const COLS = cn(
  "grid-cols-[16px_14px_minmax(0,1fr)_128px_60px_64px_60px]",
  "@min-[1000px]:grid-cols-[16px_14px_minmax(0,1fr)_140px_64px_72px_180px]",
  "@min-[1300px]:grid-cols-[16px_14px_minmax(0,1fr)_176px_72px_80px_auto]",
);

/** A row's pick box: shown on hover, on the selected row, or once any is picked. */
export function PickBox({
  checked,
  visible,
  label,
  onToggle,
}: {
  checked: boolean;
  visible: boolean;
  label: string;
  onToggle: (range: boolean) => void;
}) {
  return (
    <button
      type="button"
      aria-pressed={checked}
      aria-label={label}
      onMouseDown={(e) => e.stopPropagation()}
      onClick={(e) => {
        e.stopPropagation();
        onToggle(e.shiftKey);
      }}
      className={cn(
        "flex size-4 items-center justify-center rounded-[4px] border transition-opacity focus-visible:opacity-100",
        checked ? "border-primary bg-primary text-primary-foreground" : "border-foreground/25 bg-background",
        checked || visible ? "opacity-100" : "opacity-0 group-hover:opacity-100",
      )}
    >
      {checked && <Check className="size-3" strokeWidth={3} />}
    </button>
  );
}

/** The drag payload of clone rows: their names, as JSON. */
export const CLONES_MIME = "application/x-clove-clones";

export function CloneRow({
  clone: c,
  root,
  tree,
  onToggle,
  selected,
  picked,
  picking,
  busy,
  stale,
  check,
  procs,
  onPick,
  onSelect,
  dragNames,
  apart,
}: {
  clone: CloneInfo;
  root: string;
  /** Its place in the fork tree, when the list shows one. */
  tree?: TreeRow;
  /** Fold or unfold its forks; `all`: its whole subtree (Option-click). */
  onToggle: (all: boolean) => void;
  selected: boolean;
  picked: boolean;
  picking: boolean;
  busy: boolean;
  stale: boolean;
  check?: MergeCheck;
  /** The processes using it, from the last scan. */
  procs?: CloneProcess[];
  onPick: (range: boolean) => void;
  onSelect: (e: MouseEvent) => void;
  /** What dragging it carries to a group's section: it, or every picked clone. */
  dragNames?: string[];
  /** A fork filed apart from the section it lists in (its parent's): its own group. */
  apart?: { group: string | null; color?: string };
}) {
  const [menuAt, setMenuAt] = useState<{ x: number; y: number } | null>(null);
  const actions = useCloneActions(root, c);
  const act = (id: CloneActionId) => pick(actions, id);
  const remove = act("remove");
  const links = useSessions(root).data?.[c.name];
  const failed = c.failed_steps.length > 0;
  const state = busy ? "busy" : c.issue ? "warn" : !c.mounted ? "unmounted" : failed ? "warn" : "mounted";
  return (
    <div
      role="option"
      tabIndex={-1}
      aria-selected={selected}
      data-selected={selected}
      onMouseDown={onSelect}
      onContextMenu={(e) => {
        // Right-click: the ••• menu's items, at the pointer (the mouse-down selected the row).
        e.preventDefault();
        setMenuAt({ x: e.clientX, y: e.clientY });
      }}
      onDoubleClick={() => act("open-editor")?.run()}
      draggable={!!dragNames}
      onDragStart={(e) => {
        if (!dragNames) return;
        e.dataTransfer.setData(CLONES_MIME, JSON.stringify(dragNames));
        e.dataTransfer.effectAllowed = "move";
      }}
      className={cn(
        "group grid h-[52px] items-center gap-x-4 border-b px-4 transition-colors last:border-b-0",
        COLS,
        picked ? "bg-primary/[0.06]" : selected ? "bg-foreground/[0.04]" : "hover:bg-foreground/[0.025]",
        busy && "opacity-55",
        tree?.context && "opacity-50",
      )}
    >
      {menuAt && (
        <PointerMenu at={menuAt} onClose={() => setMenuAt(null)}>
          <CloneMenuItems clone={c} root={root} />
        </PointerMenu>
      )}
      <PickBox checked={picked} visible={selected || picking} label={`Select ${c.name}`} onToggle={onPick} />
      <Tooltip>
        <TooltipTrigger asChild>
          <span className="flex items-center">
            <StatusDot state={state} />
          </span>
        </TooltipTrigger>
        <TooltipContent side="right">
          {busy
            ? "Removing…"
            : c.issue
              ? `${c.issue}. Cleanup finishes removing it.`
              : !c.mounted
                ? "Unmounted. Mount it to use the worktree."
                : failed
                  ? `Setup failed: ${c.failed_steps.join(", ")}`
                  : "Mounted"}
        </TooltipContent>
      </Tooltip>

      <div className="flex min-w-0 items-center self-stretch">
        {tree && <TreeGutter row={tree} name={c.name} onToggle={onToggle} />}
        <div className="min-w-0">
          <div className="flex items-center gap-2">
            <span className={cn("truncate text-[13px] font-medium", !c.mounted && "text-muted-foreground")}>
              {c.name}
            </span>
            {tree && tree.forks > 0 && (
              <span className="shrink-0 text-[11.5px] text-faint">
                +{tree.forks} fork{tree.forks === 1 ? "" : "s"}
              </span>
            )}
            {apart && (
              <span
                title={
                  apart.group
                    ? `Filed in ${apart.group}; listed under its parent`
                    : "In no group; listed under its parent"
                }
                className="flex shrink-0 items-center gap-1 text-[11.5px] text-muted-foreground"
              >
                {apart.group ? (
                  <span className="size-2 rounded-full" style={{ background: apart.color }} />
                ) : (
                  <span className="size-2 rounded-full border border-muted-foreground/60" />
                )}
                {apart.group ?? "no group"}
              </span>
            )}
            {c.operation && (
              <span
                title="Fix the conflicts and git add them, then Continue update from the menu (or Abort)"
                className="flex shrink-0 items-center gap-1 rounded-full bg-amber/12 px-1.5 text-[11px] leading-[18px] text-amber"
              >
                <TriangleAlert className="size-3" />
                {c.operation}: conflicts
              </span>
            )}
            {!!c.checkpoints && (
              <button
                type="button"
                title={`${c.checkpoints} checkpoint${c.checkpoints === 1 ? "" : "s"}: rewind…`}
                onMouseDown={(e) => e.stopPropagation()}
                onClick={(e) => {
                  e.stopPropagation();
                  setUi({ rewind: { root, clone: c } });
                }}
                className="flex shrink-0 items-center gap-1 rounded-full bg-bottle-soft px-1.5 text-[11px] leading-[18px] text-bottle hover:brightness-95"
              >
                <History className="size-3" />
                {c.checkpoints}
              </button>
            )}
            {c.removing_when_free ? (
              <button
                type="button"
                title={
                  inUseBy(procs).length
                    ? `Waits for ${holders(inUseBy(procs))} to exit: show them`
                    : "Goes once nothing uses it"
                }
                onMouseDown={(e) => e.stopPropagation()}
                onClick={(e) => {
                  e.stopPropagation();
                  setUi({ processes: { root, clone: c.name } });
                }}
                className="min-w-0 truncate rounded-full bg-foreground/[0.06] px-1.5 text-[11px] leading-[18px] text-muted-foreground hover:bg-foreground/[0.1] hover:text-foreground"
              >
                removing when free{inUseBy(procs).length ? ` · waits on ${holders(inUseBy(procs))}` : ""}
              </button>
            ) : (
              c.mounted && <InUse root={root} name={c.name} procs={procs} />
            )}
            <SessionsPill root={root} name={c.name} links={links} />
            {c.issue && (
              <span className="flex shrink-0 items-center gap-1 rounded-full bg-amber/12 px-1.5 text-[11px] leading-[18px] text-amber">
                <TriangleAlert className="size-3" />
                {c.issue}
              </span>
            )}
            {failed && (
              <span className="flex shrink-0 items-center gap-1 rounded-full bg-amber/12 px-1.5 text-[11px] leading-[18px] text-amber">
                <TriangleAlert className="size-3" />
                {c.failed_steps.join(", ")} failed
              </span>
            )}
          </div>
          <div className="mt-0.5 flex min-w-0 items-center gap-1.5 font-mono text-[11.5px] text-muted-foreground">
            {c.branch ? (
              <>
                <GitBranch className="size-3 shrink-0 text-faint" />
                <span className="truncate">{c.branch}</span>
              </>
            ) : (
              <>
                <GitCommitHorizontal className="size-3 shrink-0 text-faint" />
                <span className="truncate">detached at {c.head?.slice(0, 8)}</span>
              </>
            )}
            {c.forked_from && (
              <span className="flex shrink-0 items-center gap-1 font-sans text-[11px] text-faint">
                · <GitFork className="size-3" /> forked from {c.forked_from}
              </span>
            )}
            <SessionSubtitle links={links} />
            {stale && (
              <Tooltip>
                <TooltipTrigger asChild>
                  <span className="shrink-0 font-sans text-[11px] text-faint">· gen {c.golden_generation}</span>
                </TooltipTrigger>
                <TooltipContent>Made from an older golden image</TooltipContent>
              </Tooltip>
            )}
          </div>
        </div>
      </div>

      <button
        type="button"
        disabled={!c.mounted}
        onClick={(e) => {
          e.stopPropagation();
          act("diff")?.run();
        }}
        title={c.mounted ? "View changes (D)" : undefined}
        className="-mx-1.5 flex min-w-0 items-center self-stretch rounded-md px-1.5 text-left enabled:hover:bg-foreground/[0.04] disabled:cursor-default"
      >
        <Changes clone={c} check={check} />
      </button>

      <span
        className="text-[12.5px] text-muted-foreground tabular-nums"
        title={new Date(c.created_at * 1000).toLocaleString()}
      >
        {since(c.created_at)}
      </span>
      <span className="text-right font-mono text-[12px] text-muted-foreground tabular-nums">
        {bytes(c.own_bytes ?? c.image_bytes)}
      </span>

      <div className="flex items-center justify-end gap-0.5">
        <div
          className={cn(
            "hidden items-center gap-0.5 opacity-0 transition-opacity group-hover:opacity-100 @min-[1000px]:flex @min-[1300px]:opacity-100",
            selected && "opacity-100",
          )}
        >
          {INLINE.map((id) => {
            const a = act(id);
            return a?.enabled ? (
              <RowAction
                key={id}
                action={a}
                className={id === "update" ? "hidden @min-[1300px]:inline-flex" : undefined}
              />
            ) : null;
          })}
        </div>
        {/* Remove stays on every row, at every width. */}
        {remove && <RowAction action={remove} className="hover:bg-destructive/10 hover:text-destructive" />}
        <CloneMenu clone={c} root={root}>
          <Button
            variant="ghost"
            size="icon-sm"
            className="size-7 text-muted-foreground data-[state=open]:bg-accent"
            aria-label="More actions"
          >
            <Ellipsis className="size-4" />
          </Button>
        </CloneMenu>
      </div>
    </div>
  );
}

function Changes({ clone: c, check }: { clone: CloneInfo; check?: MergeCheck }) {
  // The last PR check: merged leads, an open PR's number trails.
  const pr = check?.pr;
  const prParts: ReactNode[] = [];
  if (pr?.state === "merged")
    prParts.push(
      <span
        key="m"
        className="rounded-full bg-sage-soft px-1.5 text-[11px] leading-[17px] text-sage"
        title={check?.reason ?? `PR #${pr.number} merged`}
      >
        merged
      </span>,
    );
  const attention = attentionText(pr);
  // Needs attention: the PR leads, rose, with what it needs on hover.
  if (pr && attention)
    prParts.push(
      <span key="!" className="font-mono text-[11.5px] font-medium text-rose" title={attention}>
        #{pr.number}!
      </span>,
    );
  const openPr =
    pr?.state === "open" && !attention ? (
      <span key="o" className="font-mono text-[11.5px] text-muted-foreground" title={`PR #${pr.number} open`}>
        #{pr.number}
      </span>
    ) : null;
  if (!c.mounted)
    return (
      <span className="flex items-center gap-2 text-[12px] text-faint">
        {prParts}unmounted{openPr}
      </span>
    );
  const parts: ReactNode[] = [...prParts];
  if (c.ahead)
    parts.push(
      <span
        key="a"
        className="flex items-center gap-0.5 font-mono text-foreground/80"
        title={`${c.ahead} commits ahead of base`}
      >
        <ArrowUp className="size-3" />
        {c.ahead}
      </span>,
    );
  if (c.behind)
    parts.push(
      <span
        key="b"
        className="flex items-center gap-0.5 font-mono text-muted-foreground"
        title={`${c.behind} commits behind base`}
      >
        <ArrowDown className="size-3" />
        {c.behind}
      </span>,
    );
  // "modified" gets its own line under the commits and PR, so the column stays narrow.
  const modified = c.dirty && (
    <span className="flex items-center gap-1 text-amber">
      <span className="size-1.5 rounded-full bg-amber" />
      modified
    </span>
  );
  if (parts.length === 0 && !modified)
    return <span className="flex items-center gap-2.5 text-[12px] text-faint">clean{openPr}</span>;
  const commits = parts.length > 0 || openPr;
  return (
    <span className="flex min-w-0 flex-col justify-center gap-0.5 overflow-hidden text-[12px] tabular-nums">
      {commits && (
        <span className="flex min-w-0 items-center gap-2.5">
          {parts}
          {openPr}
        </span>
      )}
      {modified}
    </span>
  );
}

/** The row's inline buttons, left to right; Update only at the widest. */
const INLINE: CloneActionId[] = ["open-terminal", "open-editor", "diff", "update", "reveal", "copy-path"];

function RowAction({ action, className }: { action: CloneAction; className?: string }) {
  const Icon = action.icon;
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <Button
          variant="ghost"
          size="icon-sm"
          aria-label={action.label}
          onClick={(e) => {
            e.stopPropagation();
            action.run();
          }}
          className={cn("size-7 text-muted-foreground hover:text-foreground [&_svg]:size-[15px]", className)}
        >
          <Icon />
        </Button>
      </TooltipTrigger>
      <TooltipContent>{action.label}</TooltipContent>
    </Tooltip>
  );
}

const STEP = 14;

/** The gutter left of a clone's name: connectors to its parent, and a chevron if it has forks. */
function TreeGutter({ row, name, onToggle }: { row: TreeRow; name: string; onToggle: (all: boolean) => void }) {
  const h = 52;
  const w = row.depth * STEP;
  return (
    <>
      {row.depth > 0 && (
        <svg width={w} height={h} className="shrink-0 text-border" aria-hidden="true">
          {row.rails.map((on, k) =>
            on ? <line key={k} x1={k * STEP + 7} x2={k * STEP + 7} y1={0} y2={h} stroke="currentColor" /> : null,
          )}
          {/* Its own connector: ├ or └ into its row. */}
          <line
            x1={(row.depth - 1) * STEP + 7}
            x2={(row.depth - 1) * STEP + 7}
            y1={0}
            y2={row.last ? h / 2 : h}
            stroke="currentColor"
          />
          <line x1={(row.depth - 1) * STEP + 7} x2={w} y1={h / 2} y2={h / 2} stroke="currentColor" />
        </svg>
      )}
      {row.forks > 0 ? (
        <button
          type="button"
          aria-expanded={row.open}
          aria-label={row.open ? `Fold ${name}'s forks` : `Show ${name}'s forks`}
          onMouseDown={(e) => e.stopPropagation()}
          onClick={(e) => {
            e.stopPropagation();
            onToggle(e.altKey);
          }}
          className="mr-1 flex size-[14px] shrink-0 items-center justify-center rounded text-muted-foreground hover:text-foreground"
        >
          <ChevronRight className={cn("size-3 transition-transform", row.open && "rotate-90")} />
        </button>
      ) : (
        <span className="mr-1 w-[14px] shrink-0" />
      )}
    </>
  );
}
