import { ChevronRight, Ellipsis, Sparkles, X } from "lucide-react";
import { type DragEvent, useState } from "react";
import { Button } from "@/components/ui/button";
import { DropdownMenu, DropdownMenuContent, DropdownMenuTrigger } from "@/components/ui/dropdown-menu";
import type { GroupSuggestion } from "@/lib/types";
import { foldGroup } from "@/lib/ui";
import { cn } from "@/lib/utils";
import { CLONES_MIME } from "./clone-row";
import { ColorDotPicker, GroupMenuItems, useFileClones } from "./groups";
import { PointerMenu } from "./pointer-menu";

/** Takes clone rows dropped on it into `group` (null: out of theirs). */
export function useCloneDrop(root: string, group: string | null) {
  const file = useFileClones(root);
  const [over, setOver] = useState(false);
  const carries = (e: DragEvent) => e.dataTransfer.types.includes(CLONES_MIME);
  return {
    over,
    props: {
      onDragOver: (e: DragEvent) => {
        if (!carries(e)) return;
        e.preventDefault();
        e.dataTransfer.dropEffect = "move";
        setOver(true);
      },
      onDragLeave: () => setOver(false),
      onDrop: (e: DragEvent) => {
        setOver(false);
        if (!carries(e)) return;
        e.preventDefault();
        try {
          const names: string[] = JSON.parse(e.dataTransfer.getData(CLONES_MIME));
          if (names.length) void file(names, group);
        } catch {
          // Not ours after all.
        }
      },
    },
  };
}

/**
 * A group's section header in the clone list: fold it, see its count, drop
 * clones on it; its menu renames, recolours or dissolves the group. The
 * ungrouped get one too, so clones can be dropped out of their group.
 */
export function GroupHeader({
  root,
  group,
  color,
  count,
  folded,
}: {
  root: string;
  group: string | null;
  color?: string;
  count: number;
  folded: boolean;
}) {
  const [menuAt, setMenuAt] = useState<{ x: number; y: number } | null>(null);
  const drop = useCloneDrop(root, group);
  return (
    <div
      {...drop.props}
      onContextMenu={(e) => {
        if (!group) return;
        e.preventDefault();
        setMenuAt({ x: e.clientX, y: e.clientY });
      }}
      className={cn(
        "group/head flex h-8 items-center gap-2 border-b px-4 text-[12px] transition-colors",
        drop.over ? "bg-primary/[0.08]" : "bg-muted/25",
      )}
      style={color ? { backgroundImage: `linear-gradient(90deg, ${color}1f, transparent 60%)` } : undefined}
    >
      {menuAt && group && (
        <PointerMenu at={menuAt} onClose={() => setMenuAt(null)}>
          <GroupMenuItems root={root} name={group} />
        </PointerMenu>
      )}
      {group ? (
        <>
          <button
            type="button"
            aria-expanded={!folded}
            aria-label={folded ? `Show ${group}` : `Fold ${group}`}
            onClick={() => foldGroup(root, group, !folded)}
            className="-ml-1 flex items-center rounded px-1 py-0.5 hover:bg-foreground/[0.05]"
          >
            <ChevronRight
              className={cn("size-3.5 text-muted-foreground transition-transform", !folded && "rotate-90")}
            />
          </button>
          <ColorDotPicker root={root} name={group} color={color ?? "currentColor"} />
          <button
            type="button"
            onClick={() => foldGroup(root, group, !folded)}
            className="rounded px-0.5 font-medium hover:bg-foreground/[0.05]"
            tabIndex={-1}
          >
            {group}
          </button>
        </>
      ) : (
        <span className="flex items-center gap-2 pl-[22px] text-muted-foreground">No group</span>
      )}
      <span className="text-muted-foreground tabular-nums">{count}</span>
      <div className="flex-1" />
      {group && (
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <Button
              variant="ghost"
              size="icon"
              aria-label={`${group} options`}
              className="size-6 opacity-0 group-hover/head:opacity-100 focus-visible:opacity-100 data-[state=open]:opacity-100"
            >
              <Ellipsis className="size-3.5" />
            </Button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="end" className="w-52">
            <GroupMenuItems root={root} name={group} />
          </DropdownMenuContent>
        </DropdownMenu>
      )}
    </div>
  );
}

const DISMISSED_KEY = "clove.dismissedGroupSuggestions";

function dismissed(): string[] {
  try {
    return JSON.parse(localStorage.getItem(DISMISSED_KEY) ?? "[]");
  } catch {
    return [];
  }
}

/** Offers to group ungrouped clones whose branches share a word; never applied by itself. */
export function GroupSuggestionBar({ root, suggestions }: { root: string; suggestions?: GroupSuggestion[] }) {
  const file = useFileClones(root);
  const [gone, setGone] = useState(dismissed);
  const key = (s: GroupSuggestion) => `${root}\0${s.name}\0${s.clones.join(",")}`;
  const s = suggestions?.find((x) => !x.existing && !gone.includes(key(x)));
  if (!s) return null;
  const dismiss = () => {
    const next = [...gone, key(s)];
    setGone(next);
    try {
      localStorage.setItem(DISMISSED_KEY, JSON.stringify(next.slice(-50)));
    } catch {
      // Private mode: it comes back next time.
    }
  };
  const names = s.clones.length === 2 ? s.clones.join(" and ") : `${s.clones.length} clones`;
  return (
    <div className="mb-2 flex items-center gap-2.5 rounded-lg border border-dashed px-3 py-1.5 text-[12.5px]">
      <Sparkles className="size-3.5 shrink-0 text-muted-foreground" />
      <span className="min-w-0 truncate text-muted-foreground">
        <span className="text-foreground">{names}</span> are about <span className="text-foreground">{s.name}</span>
      </span>
      <div className="flex-1" />
      <Button size="sm" variant="outline" className="h-6 px-2 text-[12px]" onClick={() => void file(s.clones, s.name)}>
        Group these {s.clones.length} as {s.name}
      </Button>
      <Button variant="ghost" size="icon" aria-label="Dismiss" className="size-6" onClick={dismiss}>
        <X className="size-3.5" />
      </Button>
    </div>
  );
}
