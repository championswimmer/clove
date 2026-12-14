import { ChevronDown, ListFilter } from "lucide-react";
import { useEffect } from "react";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuCheckboxItem,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { groupHex } from "@/lib/groups";
import { useGroups } from "@/lib/queries";
import type { CloneInfo } from "@/lib/types";
import { setGroupFilter, UNGROUPED, useUi } from "@/lib/ui";
import { cn } from "@/lib/utils";
import { GroupDot } from "./groups";

/** `root`'s group filter (empty: all), with names of groups that are gone dropped. */
export function useGroupFilter(root: string | undefined): readonly string[] {
  const filter = useUi().groupFilter[root ?? ""] ?? [];
  const groups = useGroups(root).data?.groups;
  const live = filter.filter((g) => g === UNGROUPED || !groups || groups.some((x) => x.name === g));
  useEffect(() => {
    if (root && groups && live.length !== filter.length) setGroupFilter(root, live);
  }, [root, groups, live.length, filter.length, live]);
  return live;
}

/**
 * The header's group filter: "All groups", or the groups picked (and the
 * ungrouped). The list and the map show only their clones.
 */
export function GroupFilter({ root, clones }: { root: string; clones: CloneInfo[] }) {
  const filter = useGroupFilter(root);
  const groups = useGroups(root).data?.groups ?? [];
  const ungrouped = clones.filter((c) => !c.group).length;
  if (!groups.length && !filter.length) return null;
  const toggle = (g: string) =>
    setGroupFilter(root, filter.includes(g) ? filter.filter((x) => x !== g) : [...filter, g]);
  const colorOf = (g: string) => groupHex(groups.find((x) => x.name === g)?.color);
  const label =
    filter.length === 0
      ? "All groups"
      : filter.length === 1
        ? filter[0] === UNGROUPED
          ? "Ungrouped"
          : filter[0]
        : `${filter.length} groups`;
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button
          variant="outline"
          size="sm"
          aria-label={`Group filter: ${label}`}
          className={cn(
            "h-7 max-w-44 gap-1.5 px-2.5 text-[12.5px]",
            filter.length && "border-primary/50 bg-primary/[0.06]",
          )}
        >
          {filter.length === 1 && filter[0] !== UNGROUPED ? (
            <GroupDot color={colorOf(filter[0])} />
          ) : (
            <ListFilter className="size-3.5" />
          )}
          <span className="truncate">{label}</span>
          <ChevronDown className="size-3 opacity-60" />
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="w-56">
        <DropdownMenuCheckboxItem
          checked={filter.length === 0}
          onCheckedChange={() => setGroupFilter(root, [])}
          onSelect={(e) => e.preventDefault()}
        >
          All groups
          <span className="ml-auto text-[11.5px] text-muted-foreground tabular-nums">{clones.length}</span>
        </DropdownMenuCheckboxItem>
        <DropdownMenuSeparator />
        {groups.map((g) => (
          <DropdownMenuCheckboxItem
            key={g.name}
            checked={filter.includes(g.name)}
            onCheckedChange={() => toggle(g.name)}
            onSelect={(e) => e.preventDefault()}
          >
            <GroupDot color={groupHex(g.color)} />
            <span className="truncate">{g.name}</span>
            <span className="ml-auto text-[11.5px] text-muted-foreground tabular-nums">{g.clones.length}</span>
          </DropdownMenuCheckboxItem>
        ))}
        {ungrouped > 0 && (
          <DropdownMenuCheckboxItem
            checked={filter.includes(UNGROUPED)}
            onCheckedChange={() => toggle(UNGROUPED)}
            onSelect={(e) => e.preventDefault()}
          >
            <span className="size-2.5 rounded-[3px] border border-muted-foreground/60" />
            Ungrouped
            <span className="ml-auto text-[11.5px] text-muted-foreground tabular-nums">{ungrouped}</span>
          </DropdownMenuCheckboxItem>
        )}
        {filter.length > 0 && (
          <>
            <DropdownMenuSeparator />
            <DropdownMenuItem onSelect={() => setGroupFilter(root, [])}>Show all</DropdownMenuItem>
          </>
        )}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
