import { ChevronsDownUp, ChevronsUpDown, FolderInput, GitBranch, Plus, Trash2 } from "lucide-react";
import { Fragment, useMemo, useRef, useState } from "react";
import { forest, isFolded } from "@/components/map/lineage";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { useHotkey } from "@/hooks/use-hotkey";
import { type TreeRow, treeRows } from "@/lib/fork-tree";
import { sections } from "@/lib/groups";
import { FILE_MANAGER } from "@/lib/platform";
import { APP_LABELS, usePrefs } from "@/lib/prefs";
import { useGroupColors, useGroups, usePrCheck, useProcesses, usePrs } from "@/lib/queries";
import type { CloneInfo } from "@/lib/types";
import { setBulbs, setUi, useUi } from "@/lib/ui";
import { cn } from "@/lib/utils";
import { useCloneListKeys } from "./clone-list-keys";
import { CloneRow, COLS } from "./clone-row";
import { Empty } from "./empty";
import { GroupHeader, GroupSuggestionBar } from "./group-header";
import { Shortcut } from "./shortcut";

export function CloneList({
  root,
  clones,
  goldenGeneration,
}: {
  root: string;
  clones: CloneInfo[];
  goldenGeneration: number | null;
}) {
  const [filter, setFilter] = useState("");
  const listRef = useRef<HTMLDivElement>(null);
  const filterRef = useRef<HTMLInputElement>(null);
  const prefs = usePrefs();
  const { data: prs } = usePrs(root);
  usePrCheck(root);
  const { data: procs } = useProcesses(root);

  const { openBulbs, closedBulbs } = useUi();
  const openList = openBulbs[root];
  const closedList = closedBulbs[root];
  // Forks sit under their parent, a level in per fork of a fork; a branch is
  // never split. A filter keeps a match's ancestors (dimmed) for the path.
  const tree = useMemo(
    () => treeRows(clones, filter, new Set(openList ?? []), new Set(closedList ?? [])),
    [clones, filter, openList, closedList],
  );
  const treeShown = tree.some((r) => r.depth > 0 || r.forks > 0);
  // With groups, a section each (ungrouped last); a fork stays with its top clone.
  const grouped = clones.some((c) => c.group);
  const groups = useGroups(root).data;
  const colors = useGroupColors(root);
  const foldedList = useUi().foldedGroups[root];
  const folded = useMemo(() => new Set(foldedList ?? []), [foldedList]);
  const secs = useMemo(() => {
    if (!grouped) return [{ group: null, items: tree }];
    let top: string | null = null;
    const tagged = tree.map((r) => {
      if (r.depth === 0) top = r.clone.group ?? null;
      return { r, g: top };
    });
    return sections(tagged, (t) => t.g).map((s) => ({ group: s.group, items: s.items.map((t) => t.r) }));
  }, [tree, grouped]);
  // The rows the keys move over: folded sections' rows are out of reach.
  const rows: TreeRow[] = useMemo(
    () => secs.flatMap((s) => (s.group !== null && folded.has(s.group) ? [] : s.items)),
    [secs, folded],
  );
  const shown = useMemo(() => rows.map((r) => r.clone), [rows]);
  const indexOf = useMemo(() => new Map(shown.map((c, i) => [c.name, i])), [shown]);
  // Every clone with forks, for expanding or collapsing them all (shared with the map's bulbs).
  const lineage = useMemo(() => forest(clones), [clones]);
  const parents = useMemo(() => clones.filter((c) => (lineage.kids.get(c.name) ?? []).length), [clones, lineage]);
  const allOpen = parents.every((c) => !isFolded(lineage, c.name, new Set(openList ?? []), new Set(closedList ?? [])));
  const setAllForks = (open: boolean) =>
    setBulbs(
      root,
      parents.map((c) => c.name),
      open,
    );
  /** A clone and every fork under it that has forks: Option-click folds or unfolds them all. */
  const subtreeParents = (name: string): string[] => [
    name,
    ...(lineage.kids.get(name) ?? []).flatMap((k) =>
      (lineage.kids.get(k.name) ?? []).length ? subtreeParents(k.name) : [],
    ),
  ];

  const list = useCloneListKeys({ root, clones, rows, parents, setAllForks });
  const { selected, setSelected, picked, setPicked, pickedClones, removing, removePicked } = list;

  useHotkey({ key: "/" }, () => filterRef.current?.focus());

  if (clones.length === 0) {
    return (
      <div className="rounded-xl border border-dashed">
        <Empty
          icon={<GitBranch />}
          title="No clones yet"
          action={
            <Button size="sm" onClick={() => setUi({ newClone: { root } })} className="gap-2">
              <Plus className="size-3.5" /> New clone
              <Shortcut keys="mod+n" className="ml-1 [&_kbd]:border-white/25 [&_kbd]:bg-white/15 [&_kbd]:text-white" />
            </Button>
          }
        >
          A clone is a full worktree with dependencies installed, copied from the golden image in about a second.
        </Empty>
      </div>
    );
  }

  return (
    <section>
      <div className="mb-2 flex items-center gap-3">
        <h2 className="text-[13px] font-medium">Clones</h2>
        <span className="text-[12px] text-muted-foreground tabular-nums">
          {clones.length} · {clones.filter((c) => c.mounted).length} mounted
        </span>
        {parents.length > 0 && (
          <Button
            variant="ghost"
            size="sm"
            className="h-6 gap-1.5 px-2 text-[12px] text-muted-foreground"
            onClick={() => setAllForks(!allOpen)}
          >
            {allOpen ? <ChevronsDownUp className="size-3.5" /> : <ChevronsUpDown className="size-3.5" />}
            {allOpen ? "Fold forks" : "Expand forks"}
          </Button>
        )}
        <div className="flex-1" />
        {pickedClones.length > 0 && (
          <div className="flex items-center gap-1.5">
            <Button variant="ghost" size="sm" className="h-7 text-[12.5px]" onClick={() => setPicked(new Set())}>
              Clear
            </Button>
            <Button
              variant="outline"
              size="sm"
              className="h-7 gap-1.5 text-[12.5px]"
              onClick={() => setUi({ groupPick: { root, clones: pickedClones.map((c) => c.name) } })}
            >
              <FolderInput className="size-3.5" /> Group {pickedClones.length}
            </Button>
            <Button variant="destructive" size="sm" className="h-7 gap-1.5 text-[12.5px]" onClick={removePicked}>
              <Trash2 className="size-3.5" /> Remove {pickedClones.length}
            </Button>
          </div>
        )}
        <div className="relative">
          <input
            ref={filterRef}
            value={filter}
            onChange={(e) => {
              setFilter(e.target.value);
              setSelected(0);
            }}
            onKeyDown={(e) => {
              if (e.key === "Escape") {
                setFilter("");
                listRef.current?.focus();
              }
              if (e.key === "ArrowDown" || e.key === "Enter") {
                e.preventDefault();
                listRef.current?.focus();
              }
            }}
            placeholder="Filter"
            className="h-7 w-44 rounded-md border bg-background px-2.5 pr-7 text-[12.5px] outline-none transition-colors placeholder:text-faint focus:border-ring focus:ring-[3px] focus:ring-ring/20"
          />
          <span className="pointer-events-none absolute top-1/2 right-1.5 -translate-y-1/2">
            <Shortcut keys="/" />
          </span>
        </div>
      </div>

      <GroupSuggestionBar root={root} suggestions={groups?.suggestions} />
      <div className="overflow-hidden rounded-xl border bg-card">
        <div
          className={cn(
            "grid items-center gap-x-4 border-b bg-muted/40 px-4 py-1.5 text-[11.5px] text-muted-foreground",
            COLS,
          )}
        >
          <span />
          <span />
          <span>Name</span>
          <span>Changes</span>
          <span>Created</span>
          <span className="text-right">Size</span>
          <span />
        </div>
        <div
          ref={listRef}
          role="listbox"
          tabIndex={0}
          aria-label="Clones"
          onKeyDown={list.onKeyDown}
          className="outline-none [&:focus-visible_[data-selected=true]]:ring-1 [&:focus-visible_[data-selected=true]]:ring-ring/40 [&:focus-visible_[data-selected=true]]:ring-inset"
        >
          {secs.map((s) => {
            const isFolded = s.group !== null && folded.has(s.group);
            return (
              <Fragment key={s.group ?? "\0"}>
                {grouped && (
                  <GroupHeader
                    root={root}
                    group={s.group}
                    color={s.group ? colors.get(s.group) : undefined}
                    count={clones.filter((c) => (c.group ?? null) === s.group).length}
                    folded={isFolded}
                  />
                )}
                {!isFolded &&
                  s.items.map((row) => {
                    const c = row.clone;
                    const i = indexOf.get(c.name) ?? 0;
                    return (
                      <CloneRow
                        key={c.name}
                        clone={c}
                        root={root}
                        tree={treeShown ? row : undefined}
                        onToggle={(all) => setBulbs(root, all ? subtreeParents(c.name) : [c.name], !row.open)}
                        selected={i === selected}
                        picked={picked.has(c.name)}
                        picking={picked.size > 0}
                        busy={removing.has(c.name)}
                        stale={goldenGeneration !== null && c.golden_generation < goldenGeneration}
                        check={prs?.get(c.name)}
                        procs={procs?.[c.name]}
                        onPick={(range) => (range ? list.pickRange(i) : list.togglePick(i))}
                        onSelect={(e) => {
                          list.select(i, e);
                          listRef.current?.focus();
                        }}
                        dragNames={picked.has(c.name) ? [...picked] : [c.name]}
                        apart={
                          grouped && row.depth > 0 && (c.group ?? null) !== s.group
                            ? { group: c.group ?? null, color: c.group ? colors.get(c.group) : undefined }
                            : undefined
                        }
                      />
                    );
                  })}
              </Fragment>
            );
          })}
          {shown.length === 0 && (
            <div className="px-4 py-6 text-center text-[12.5px] text-muted-foreground">
              No clone matches “{filter}”.
            </div>
          )}
        </div>
      </div>
      <div className="mt-2 flex flex-wrap items-center gap-x-4 gap-y-1 px-1 text-[11.5px] text-faint">
        <Hint keys="up+down" label="move" />
        <Hint keys="enter" label={APP_LABELS[prefs.editor]} />
        <Hint keys="t" label={APP_LABELS[prefs.terminal]} />
        <Hint keys="f" label={FILE_MANAGER} />
        <Hint keys="d" label="changes" />
        <Hint keys="u" label="update" />
        <Hint keys="c" label="copy path" />
        <Hint keys="m" label="mount" />
        <Hint keys="r" label="rename" />
        <Hint keys="g" label="group" />
        <Hint keys="space" label="select" />
        {parents.length > 0 && <Hint keys="left+right" label="forks" />}
        <Hint keys="mod+backspace" label={pickedClones.length ? `remove ${pickedClones.length}` : "remove"} />
      </div>
    </section>
  );
}

/** The list's frame while clones load: their status runs git in every clone. */
export function CloneListSkeleton({ rows = 3 }: { rows?: number }) {
  return (
    <section aria-busy>
      <div className="mb-2 flex h-7 items-center gap-3">
        <h2 className="text-[13px] font-medium">Clones</h2>
        <Skeleton className="h-3 w-20" />
      </div>
      <div className="overflow-hidden rounded-xl border bg-card">
        <div
          className={cn(
            "grid items-center gap-x-4 border-b bg-muted/40 px-4 py-1.5 text-[11.5px] text-muted-foreground",
            COLS,
          )}
        >
          <span />
          <span />
          <span>Name</span>
          <span>Changes</span>
          <span>Created</span>
          <span className="text-right">Size</span>
          <span />
        </div>
        {Array.from({ length: rows }, (_, i) => (
          <div key={i} className={cn("grid h-[52px] items-center gap-x-4 border-b px-4 last:border-b-0", COLS)}>
            <span />
            <Skeleton className="size-2 rounded-full" />
            <div className="flex flex-col gap-1.5">
              <Skeleton className="h-3.5 w-40" />
              <Skeleton className="h-3 w-28" />
            </div>
            <Skeleton className="h-3 w-24" />
            <Skeleton className="h-3 w-14" />
            <Skeleton className="ml-auto h-3 w-12" />
            <span />
          </div>
        ))}
      </div>
    </section>
  );
}

function Hint({ keys, label }: { keys: string; label: string }) {
  return (
    <span className="flex items-center gap-1.5">
      <Shortcut keys={keys} className="[&_kbd]:h-4 [&_kbd]:min-w-4 [&_kbd]:text-[10px]" />
      {label}
    </span>
  );
}
