import { type KeyboardEvent, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useCloneActions } from "@/hooks/use-clone-actions";
import { actionForKey } from "@/lib/clone-actions";
import type { TreeRow } from "@/lib/fork-tree";
import { useOps } from "@/lib/ops";
import type { CloneInfo } from "@/lib/types";
import { setBulbs, setMarked, setUi, useMarked } from "@/lib/ui";

/**
 * The list's selection, its picks for a bulk remove (checkbox, mod-click,
 * shift-click, space) and its keys. A clone's own keys come from its actions'
 * shortcuts; mod+Backspace removes the picks instead when there are some.
 */
export function useCloneListKeys({
  root,
  clones,
  rows,
  parents,
  setAllForks,
}: {
  root: string;
  clones: CloneInfo[];
  rows: TreeRow[];
  /** Clones with forks, for `*`. */
  parents: CloneInfo[];
  setAllForks: (open: boolean) => void;
}) {
  const shown = rows.map((r) => r.clone);
  const [selected, setSelected] = useState(0);
  // Shared with the map: a marquee there picks rows here, and back.
  const markedList = useMarked(root);
  const picked: ReadonlySet<string> = useMemo(() => new Set(markedList), [markedList]);
  const setPicked = useCallback(
    (next: ReadonlySet<string> | ((p: ReadonlySet<string>) => ReadonlySet<string>)) => setMarked(root, next),
    [root],
  );
  const anchor = useRef<number | null>(null);
  const ops = useOps();
  const actions = useCloneActions(root, shown[selected]);

  useEffect(() => {
    if (selected >= shown.length) setSelected(Math.max(0, shown.length - 1));
  }, [shown.length, selected]);

  // Picks of clones that went away go too.
  useEffect(() => {
    setPicked((p) => {
      const live = new Set(clones.map((c) => c.name));
      return [...p].every((n) => live.has(n)) ? p : new Set([...p].filter((n) => live.has(n)));
    });
  }, [clones, setPicked]);

  const removing = new Set(
    ops
      .filter((o) => o.status === "running" && o.req.kind === "remove" && o.req.root === root)
      .map((o) => (o.req.kind === "remove" ? o.req.name : "")),
  );
  const pickedClones = clones.filter((c) => picked.has(c.name) && !removing.has(c.name));

  const togglePick = (i: number) => {
    const c = shown[i];
    if (!c) return;
    anchor.current = i;
    setPicked((p) => {
      const n = new Set(p);
      if (!n.delete(c.name)) n.add(c.name);
      return n;
    });
  };
  // Shift-click: picks every row between the last one picked and this one.
  const pickRange = (i: number) => {
    const from = anchor.current ?? selected;
    const [a, b] = from < i ? [from, i] : [i, from];
    setPicked((p) => new Set([...p, ...shown.slice(a, b + 1).map((c) => c.name)]));
    anchor.current = i;
  };
  const removePicked = () => setUi({ remove: { root, clones: pickedClones } });

  /** A row clicked: mod toggles its pick, shift picks a range. */
  const select = (i: number, e: { metaKey: boolean; ctrlKey: boolean; shiftKey: boolean }) => {
    if (e.metaKey || e.ctrlKey) togglePick(i);
    else if (e.shiftKey) pickRange(i);
    else anchor.current = i;
    setSelected(i);
  };

  const onKeyDown = (e: KeyboardEvent) => {
    if ((e.target as HTMLElement).closest("button, input, [role=menu]")) return;
    const k = e.key.toLowerCase();
    const row = rows[selected];
    // `*` expands every branch, as in file trees.
    if (e.key === "*" && parents.length) {
      setAllForks(true);
      e.preventDefault();
      return;
    }
    if (row && (k === "arrowleft" || k === "arrowright")) {
      // Left folds a branch, else goes to its parent; Right unfolds, else goes to its first fork.
      if (k === "arrowleft") {
        if (row.forks && row.open) setBulbs(root, [row.clone.name], false);
        else if (row.parent)
          setSelected(
            Math.max(
              0,
              shown.findIndex((x) => x.name === row.parent),
            ),
          );
      } else if (row.forks && !row.open) setBulbs(root, [row.clone.name], true);
      else if (row.forks && rows[selected + 1]?.parent === row.clone.name) setSelected(selected + 1);
      e.preventDefault();
      return;
    }
    const mod = e.metaKey || e.ctrlKey;
    const action = row ? actionForKey(actions, k, mod) : undefined;
    if (k === "arrowdown" || k === "j") setSelected((s) => Math.min(shown.length - 1, s + 1));
    else if (k === "arrowup" || k === "k") setSelected((s) => Math.max(0, s - 1));
    else if (mod && k === "backspace" && pickedClones.length) removePicked();
    else if (k === "g" && !mod && pickedClones.length)
      setUi({ groupPick: { root, clones: pickedClones.map((c) => c.name) } });
    else if (action) action.run();
    else if (row && k === " ") togglePick(selected);
    else if (k === "escape" && picked.size > 0) setPicked(new Set());
    else return;
    e.preventDefault();
  };

  return {
    selected,
    setSelected,
    picked,
    setPicked,
    pickedClones,
    removing,
    togglePick,
    pickRange,
    select,
    removePicked,
    onKeyDown,
  };
}
