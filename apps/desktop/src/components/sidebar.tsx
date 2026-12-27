import { Link, useParams, useRouterState } from "@tanstack/react-router";
import {
  BrushCleaning,
  CalendarClock,
  ChevronDown,
  GripVertical,
  HardDrive,
  History,
  Loader,
  Plus,
  Settings,
  Stethoscope,
  Trash2,
  Unplug,
  Wrench,
} from "lucide-react";
import {
  type CSSProperties,
  type KeyboardEvent,
  type PointerEvent,
  type ReactNode,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { createPortal } from "react-dom";
import { repoOpenActions } from "@/lib/clone-actions";
import { bytes } from "@/lib/format";
import { useOpStates } from "@/lib/ops";
import { MOD } from "@/lib/platform";
import { setPrefs, usePrefs } from "@/lib/prefs";
import { openIn, useHistory, useRepos, useService, useTrash } from "@/lib/queries";
import {
  type Drop,
  type DropMark,
  dropOnto,
  dropTarget,
  moveGroup,
  moveRepo,
  type RepoSection,
  stepGroup,
  stepRepo,
} from "@/lib/repo-groups";
import { totalBytes } from "@/lib/trash";
import type { RepoRef, RepoSummary } from "@/lib/types";
import { setUi } from "@/lib/ui";
import { cn } from "@/lib/utils";
import { MachinesSection } from "./machine-switcher";
import { PointerMenu } from "./pointer-menu";
import { CustomRepoColor, RepoColorMenu, RepoIconChoices, RepoIconSub, RepoMark } from "./repo-color";
import { GroupMark, MoveRepoToGroupSub, RepoGroupHeading, RepoGroupMenuItems, useRepoSections } from "./repo-groups";
import { Shortcut } from "./shortcut";
import { Tip } from "./tip";
import { DropdownMenuItem, DropdownMenuSeparator } from "./ui/dropdown-menu";
import { Popover, PopoverAnchor, PopoverArrow, PopoverContent } from "./ui/popover";
import { Skeleton } from "./ui/skeleton";
import { Tooltip, TooltipContent, TooltipTrigger } from "./ui/tooltip";

/** Widths of the sidebar, open and collapsed to a rail of icons. */
export const SIDEBAR = 224;
export const RAIL = 56;

/**
 * One layout for both widths. Every icon sits in a 40px slot centred on the
 * rail, so collapsing only narrows the sidebar over still icons: labels fade,
 * badges turn into dots on their icon, and tooltips take over the names.
 */
export function Sidebar({ compact = false }: { compact?: boolean }) {
  const { data: repos } = useRepos();
  const ops = useOpStates();
  const params = useParams({ strict: false }) as { repoId?: string };
  const path = useRouterState({ select: (s) => s.location.pathname });
  const prefs = usePrefs();
  const { toolsOpen } = prefs;
  const toolsActive = ["/history", "/schedule", "/doctor", "/disk"].includes(path);
  const showTools = compact || toolsOpen;
  const running = ops.filter((o) => o.status === "running");
  const prunable = repos?.reduce((a, r) => a + r.prunable, 0) ?? 0;
  const { data: history } = useHistory();
  const { data: trash = [] } = useTrash();
  const autoPruned = history?.filter((e) => e.by === "auto-prune" && Date.now() / 1000 - e.at < 86_400).length ?? 0;
  const { data: serviceOn } = useService();
  const [custom, setCustom] = useState<RepoRef | null>(null);
  // `look`: opened from the repo's mark, with only its icon and colour.
  const [menu, setMenu] = useState<{ x: number; y: number; repo: RepoRef; look?: boolean } | null>(null);

  return (
    <aside className="flex h-full shrink-0 flex-col" style={{ width: SIDEBAR }}>
      <nav className="mt-3 flex min-h-0 flex-1 flex-col overflow-x-hidden overflow-y-auto">
        <MachinesSection compact={compact} />
        <div
          className="group/section flex items-center justify-between overflow-hidden px-5 mb-1 shrink-0 transition-[height] duration-200 ease-out"
          style={{ height: compact ? 8 : 24 }}
        >
          <Fade compact={compact} className="text-[12px] font-medium text-muted-foreground">
            Repositories
          </Fade>
          <Tip
            content={
              <>
                Add repository <Shortcut keys="mod+o" className="ml-1" />
              </>
            }
          >
            <button
              type="button"
              aria-label="Add repository"
              tabIndex={compact ? -1 : 0}
              onClick={() => setUi({ addRepo: true })}
              className={cn(
                "rounded p-1 text-muted-foreground transition-colors hover:bg-foreground/5 hover:text-foreground",
                compact && "invisible",
              )}
            >
              <Plus className="size-4" />
            </button>
          </Tip>
        </div>
        <RepoList compact={compact} running={running.map((o) => o.req.root)} onMenu={setMenu} menuFor={menu?.repo.id} />
      </nav>

      {custom && <CustomRepoColor repo={custom} close={() => setCustom(null)} />}
      {menu && (
        <PointerMenu at={menu} onClose={() => setMenu(null)}>
          {menu.look ? (
            <>
              <div className="p-0.5">
                <RepoIconChoices repo={menu.repo} />
              </div>
              <DropdownMenuSeparator />
              <RepoColorMenu repo={menu.repo} onCustom={() => setCustom(menu.repo)} />
            </>
          ) : (
            <>
              {repoOpenActions(menu.repo.root, prefs, openIn).map((a) => (
                <DropdownMenuItem key={a.id} onSelect={a.run}>
                  <a.icon /> {a.label}
                </DropdownMenuItem>
              ))}
              <DropdownMenuSeparator />
              <RepoIconSub repo={menu.repo} />
              <RepoColorMenu repo={menu.repo} onCustom={() => setCustom(menu.repo)} />
              <DropdownMenuSeparator />
              <MoveRepoToGroupSub repo={menu.repo} />
              <DropdownMenuSeparator />
              <DropdownMenuItem
                variant="destructive"
                onSelect={() => setUi({ removeRepo: { root: menu.repo.root, name: menu.repo.name } })}
              >
                <Unplug /> Remove from clove…
              </DropdownMenuItem>
            </>
          )}
        </PointerMenu>
      )}

      <div className="flex flex-col pb-3 transition-[gap] duration-200 ease-out" style={{ gap: compact ? 4 : 1 }}>
        <Item
          compact={compact}
          active={path === "/cleanup"}
          link={{ to: "/cleanup" }}
          icon={<BrushCleaning />}
          label="Cleanup"
          dot={prunable > 0 ? "bg-sage" : undefined}
          tip={prunable > 0 ? `Cleanup · ${prunable} merged` : "Cleanup"}
          right={
            prunable > 0 ? (
              <span className="rounded-full px-1 text-[11.5px] leading-[18px] text-sage">{prunable} merged</span>
            ) : null
          }
        />
        <Item
          compact={compact}
          active={path === "/trash"}
          link={{ to: "/trash" }}
          icon={<Trash2 />}
          count={trash.length}
          label="Trash"
          tip={trash.length ? `Trash · ${trash.length} · ${bytes(totalBytes(trash))}` : "Trash"}
          right={
            trash.length > 0 ? (
              <Tip content="Held by removed clones until they expire">
                <span className="rounded-full bg-foreground/[0.06] px-1.5 font-mono text-[10.5px] leading-[18px] text-muted-foreground">
                  {bytes(totalBytes(trash))}
                </span>
              </Tip>
            ) : null
          }
        />
        <div>
          <Tip content={showTools ? null : "History, Schedule, Doctor and Disk usage"}>
            <button
              type="button"
              inert={compact}
              aria-controls="sidebar-tools"
              aria-expanded={showTools}
              className={cn(
                "mx-2 flex w-[calc(100%-16px)] items-center overflow-hidden rounded-lg text-[13px] text-foreground/85 transition-[height,opacity,background-color] duration-200 ease-out hover:bg-foreground/5",
                compact ? "h-0 opacity-0" : "h-[36px]",
              )}
              onClick={() => setPrefs({ toolsOpen: !toolsOpen })}
            >
              <Wrench className="mx-[13px] size-4 text-muted-foreground" />
              <span className={cn(toolsActive && !showTools && "font-semibold text-bottle")}>Tools</span>
              <ChevronDown
                className={cn(
                  "ml-auto mr-3 size-3.5 text-muted-foreground transition-transform duration-200 ease-out",
                  showTools && "rotate-180",
                )}
              />
            </button>
          </Tip>
          <div
            id="sidebar-tools"
            aria-hidden={!showTools}
            inert={!showTools}
            className={cn(
              "grid transition-[grid-template-rows,opacity] duration-200 ease-out",
              showTools ? "grid-rows-[1fr] opacity-100" : "grid-rows-[0fr] opacity-0",
            )}
          >
            <div
              className={cn(
                "flex min-h-0 flex-col overflow-hidden transition-[padding,gap] duration-200 ease-out",
                compact ? "gap-[4px]" : "pl-[22px]",
              )}
            >
              <Item
                compact={compact}
                active={path === "/history"}
                link={{ to: "/history" }}
                icon={<History />}
                label="History"
                dot={autoPruned > 0 ? "bg-amber" : undefined}
                tip={autoPruned > 0 ? `History · ${autoPruned} pruned today` : "History"}
                right={
                  autoPruned > 0 ? (
                    <Tip content="Auto-pruned in the last day">
                      <span className="rounded-full px-1 text-[11.5px] leading-[18px] text-amber">
                        {autoPruned} pruned
                      </span>
                    </Tip>
                  ) : null
                }
              />
              <Item
                compact={compact}
                active={path === "/schedule"}
                link={{ to: "/schedule" }}
                icon={<CalendarClock />}
                label="Schedule"
              />
              <Item
                compact={compact}
                active={path === "/doctor"}
                link={{ to: "/doctor" }}
                icon={<Stethoscope />}
                label="Doctor"
              />
              <Item
                compact={compact}
                active={path === "/disk"}
                link={{ to: "/disk" }}
                icon={<HardDrive />}
                label="Disk usage"
              />
            </div>
          </div>
        </div>
        <div className="mx-4 my-2 border-t border-sidebar-line" />
        <Item
          compact={compact}
          active={path === "/settings"}
          link={{ to: "/settings", search: params.repoId ? { repo: params.repoId } : {} }}
          icon={<Settings />}
          label="Settings"
          dot={serviceOn ? "bg-sage" : undefined}
          tip={`Settings · background service ${serviceOn ? "on" : "off"}`}
          right={<ServiceState />}
        />
      </div>
    </aside>
  );
}

/**
 * The repos, in sections when there are repo groups: ungrouped first, bare,
 * then each group under a heading that folds it. Collapsed to the rail,
 * headings turn into thin rules and nothing is folded.
 */
function RepoList({
  compact,
  running,
  onMenu,
  menuFor,
}: {
  compact: boolean;
  running: string[];
  onMenu: (m: { x: number; y: number; repo: RepoRef; look?: boolean }) => void;
  menuFor?: string;
}) {
  const { rows: refs, sections, save } = useRepoSections();
  const rows = refs as (RepoRef & Partial<RepoSummary>)[];
  const { foldedRepoGroups: folded } = usePrefs();
  const params = useParams({ strict: false }) as { repoId?: string };
  const drag = useRepoDrag(sections, compact, folded, save);
  const groupDrag = useGroupDrag(sections, compact, save);
  const [headMenu, setHeadMenu] = useState<{ x: number; y: number; group: string } | null>(null);
  // Collapsed: where a repo dragged out of a group's popover would land among
  // the ungrouped repos. The rail opens a gap there.
  const [railGap, setRailGap] = useState<number | null>(null);
  const railSlide = (after: boolean): CSSProperties | undefined =>
    railGap === null
      ? undefined
      : { transform: after ? `translateY(${RAIL_ITEM + 4}px)` : undefined, transition: "transform 150ms ease-out" };
  const byRoot = new Map(rows.map((r) => [r.root, r]));
  const index = new Map(rows.map((r, i) => [r.root, i]));

  const repoRow = (r: RepoRef & Partial<RepoSummary>) => {
    const i = index.get(r.root) ?? 0;
    const busy = running.includes(r.root) || !!r.refreshing;
    const active = params.repoId === r.id;
    return (
      <div
        key={r.id}
        {...drag.props(r.root)}
        {...(compact && !r.group && railGap !== null
          ? { style: railSlide(sections[0].roots.indexOf(r.root) >= railGap) }
          : {})}
        data-rail-root={compact && !r.group ? r.root : undefined}
        onKeyDownCapture={(e) => {
          if (e.key !== "ContextMenu" && !(e.shiftKey && e.key === "F10")) return;
          e.preventDefault();
          const { left, bottom } = e.currentTarget.getBoundingClientRect();
          onMenu({ x: left + 32, y: bottom, repo: r });
        }}
        data-menu-open={menuFor === r.id ? "" : undefined}
        onContextMenu={(e) => {
          e.preventDefault();
          onMenu({ x: e.clientX, y: e.clientY, repo: r });
        }}
      >
        <Item
          compact={compact}
          active={active}
          link={{ to: "/repo/$repoId", params: { repoId: r.id } }}
          icon={
            compact ? (
              <RepoMark root={r.root} name={r.name} active={active} />
            ) : (
              // A click on the mark picks its icon and colour; on the rest of the row it opens the repo.
              <Tip content="Icon and color">
                {/* biome-ignore lint/a11y/useSemanticElements lint/a11y/useFocusableInteractive: a button can't sit inside the row's link; the row's context menu has the same choices for the keyboard. */}
                <span
                  role="button"
                  aria-label="Icon and color"
                  className="rounded-[6px] transition-shadow hover:ring-2 hover:ring-foreground/15"
                  onClick={(e) => {
                    e.preventDefault();
                    e.stopPropagation();
                    const { left, bottom } = e.currentTarget.getBoundingClientRect();
                    onMenu({ x: left, y: bottom + 4, repo: r, look: true });
                  }}
                >
                  <RepoMark root={r.root} name={r.name} active={active} />
                </span>
              </Tip>
            )
          }
          dot={
            busy || r.generation === undefined
              ? null
              : r.generation === null
                ? undefined
                : r.error
                  ? "bg-destructive"
                  : r.stale
                    ? "bg-amber"
                    : "bg-sage"
          }
          spinning={busy}
          big
          label={r.name}
          tip={
            <>
              {r.group && <span className="mr-1.5 text-faint">{r.group} /</span>}
              {r.name}
              {!!r.clones && <span className="ml-1.5 text-faint">{r.clones} clones</span>}
              {i < 9 && <Shortcut keys={`mod+${i + 1}`} className="ml-1.5" />}
            </>
          }
          right={
            <>
              {busy ? (
                <Loader className="size-3 animate-spin text-bottle [animation-duration:1.4s]" />
              ) : r.generation === undefined ? (
                <Skeleton className="h-2 w-5 group-hover:hidden" />
              ) : (
                <RepoState repo={r as RepoSummary} />
              )}
              {!busy && i < 9 && (
                <span className="hidden font-mono text-[11px] text-faint group-hover:inline">
                  {MOD}
                  {i + 1}
                </span>
              )}
            </>
          }
        />
        {!compact && rows.length > 1 && (
          <GripVertical
            aria-hidden
            className="pointer-events-none absolute top-1/2 left-1.5 size-3 -translate-y-1/2 text-faint opacity-0 transition-opacity group-hover/repo:opacity-100 group-data-[dragging]/repo:opacity-100"
          />
        )}
      </div>
    );
  };

  return (
    <div className="relative flex flex-col transition-[gap] duration-200 ease-out" style={{ gap: compact ? 4 : 1 }}>
      {sections.map((s, si) => {
        const members = s.roots.flatMap((root) => byRoot.get(root) ?? []);
        if (s.group === null) return members.map(repoRow);
        if (compact)
          return (
            <RailGroup
              key={`g:${s.group}`}
              name={s.group}
              repos={members}
              activeId={params.repoId}
              index={index}
              running={running}
              headRef={drag.headRef(s.group)}
              sections={sections}
              save={save}
              onMenu={onMenu}
              onRailGap={setRailGap}
              style={railSlide(true)}
            />
          );
        const isFolded = folded.includes(s.group);
        return (
          <div
            key={`g:${s.group}`}
            ref={groupDrag.blockRef(s.group)}
            className="flex flex-col data-[dragging]:z-10"
            data-dragging={groupDrag.dragging === s.group ? "" : undefined}
            style={groupDrag.slide(s.group)}
          >
            <RepoGroupHeading
              style={drag.slide(`h:${s.group}`)}
              drag={groupDrag.props(s.group)}
              movable={sections.length > 2}
              onStep={(dir) => save(stepGroup(sections, s.group as string, dir))}
              name={s.group}
              repos={members}
              first={si === 1 && sections[0].roots.length === 0}
              over={drag.over === s.group}
              menuOpen={headMenu?.group === s.group}
              onMenu={(at) => setHeadMenu({ ...at, group: s.group as string })}
              innerRef={drag.headRef(s.group)}
            />
            <div className="pl-3.5">
              {/* Folded, a group still shows the repo you are in. */}
              {members.map((r) => (
                <Collapse key={r.id} open={!isFolded || params.repoId === r.id} gap={1}>
                  {repoRow(r)}
                </Collapse>
              ))}
            </div>
          </div>
        );
      })}
      {compact && (
        // Under the repos, so it slides with them when the rail opens a gap.
        <div className="mt-1 flex flex-col" style={railSlide(true)}>
          <Item
            compact={compact}
            onClick={() => setUi({ addRepo: true })}
            muted
            icon={<Plus />}
            label="Add repository…"
            tip={
              <>
                Add repository… <Shortcut keys="mod+o" className="ml-1.5" />
              </>
            }
          />
        </div>
      )}
      {headMenu && (
        <PointerMenu at={headMenu} onClose={() => setHeadMenu(null)}>
          <RepoGroupMenuItems name={headMenu.group} />
        </PointerMenu>
      )}
    </div>
  );
}

const groupOf = (sections: RepoSection[], root: string) => sections.find((s) => s.roots.includes(root))?.group ?? null;

/** The click that ends a drag lands on the dragged element; it must not navigate or fold. */
const swallowClickAfterDrag =
  (dragged: { current: boolean }) => (e: { preventDefault(): void; stopPropagation(): void }) => {
    if (!dragged.current) return;
    dragged.current = false;
    e.preventDefault();
    e.stopPropagation();
  };

/**
 * Drag a repo row to reorder the repos, into another group too, or ⌥↑ / ⌥↓
 * on a focused one, which crosses a group's edge. The rows and headings
 * slide apart where it will land; a folded group's heading lights up to take
 * it. Held over the middle of another repo, the slide holds still and that
 * repo lights up: dropped there, the two end up in one group (its group, or
 * a new one you name). The layout is clove-core's, so the CLI and the TUI
 * list repos the same way.
 */
function useRepoDrag(
  sections: RepoSection[],
  compact: boolean,
  folded: string[],
  save: (s: RepoSection[], done?: string) => void,
) {
  type Drag = {
    root: string;
    y: number;
    dy: number;
    id: number;
    marks: DropMark[];
    rest: RepoSection[];
    target: Drop | null;
    /** Rows (`r:`) and headings (`h:`) on screen, top to bottom, the dragged one included. */
    items: string[];
    /** Where the gap opens, as an index into `items` without the dragged row. */
    gap: number;
    /** How far the others slide: the dragged row and the space after it. */
    pitch: number;
  };
  const [drag, setDrag] = useState<Drag | null>(null);
  const els = useRef(new Map<string, HTMLElement>());
  const dragged = useRef(false);
  const moving = drag !== null && !Number.isNaN(drag.dy);
  const isFolded = (g: string | null) => g !== null && !compact && folded.includes(g);

  const measure = (root: string): Pick<Drag, "marks" | "rest" | "items" | "gap" | "pitch"> => {
    const rest = sections.map((s) => ({ group: s.group, roots: s.roots.filter((r) => r !== root) }));
    const items: string[] = [];
    for (const s of sections) {
      if (s.group !== null && els.current.has(`h:${s.group}`)) items.push(`h:${s.group}`);
      for (const r of s.roots) if ((els.current.get(`r:${r}`)?.offsetHeight ?? 0) > 0) items.push(`r:${r}`);
    }
    const marks: DropMark[] = [];
    for (const s of rest) {
      if (s.group !== null) {
        const b = els.current.get(`h:${s.group}`)?.getBoundingClientRect();
        if (b) marks.push({ kind: "head", group: s.group, folded: isFolded(s.group), top: b.top, bottom: b.bottom });
      }
      s.roots.forEach((r, index) => {
        const b = els.current.get(`r:${r}`)?.getBoundingClientRect();
        if (b && b.height > 0)
          marks.push({ kind: "repo", root: r, group: s.group, index, top: b.top, bottom: b.bottom });
      });
    }
    const from = items.indexOf(`r:${root}`);
    const h = els.current.get(`r:${root}`)?.getBoundingClientRect().height ?? ITEM_HEIGHT;
    return { marks, rest, items, gap: from, pitch: h + (compact ? 4 : 1) };
  };

  // The gap for a drop between rows: before the row it lands in front of,
  // or after its section's last item. Onto a repo or a folded heading: unchanged.
  const gapFor = (d: Drag, t: Drop): number => {
    if (t.onto !== undefined || isFolded(t.group)) return d.gap;
    const others = d.items.filter((k) => k !== `r:${d.root}`);
    const s = d.rest.find((x) => x.group === t.group);
    const roots = s?.roots ?? [];
    if (t.index < roots.length) {
      const at = others.indexOf(`r:${roots[t.index]}`);
      if (at >= 0) return at;
    }
    const tail = [...roots].reverse().find((r) => others.includes(`r:${r}`));
    const last = tail ? `r:${tail}` : t.group !== null ? `h:${t.group}` : null;
    return last ? others.indexOf(last) + 1 : 0;
  };

  const slide = (key: string): CSSProperties | undefined => {
    if (!moving) return undefined;
    const from = drag.items.indexOf(`r:${drag.root}`);
    const at = drag.items.indexOf(key);
    if (at < 0 || at === from) return undefined;
    const k = at > from ? at - 1 : at;
    const dy = (at > from ? -drag.pitch : 0) + (k >= drag.gap ? drag.pitch : 0);
    return { transform: dy ? `translateY(${dy}px)` : undefined, transition: "transform 150ms ease-out" };
  };

  const finish = () => {
    const t = moving ? drag.target : null;
    if (drag && t) {
      dragged.current = true;
      const from = groupOf(sections, drag.root);
      if (t.onto !== undefined) {
        // Onto a grouped repo: next to it in its group. Onto an ungrouped one: a new group of the two, named first.
        const next = dropOnto(sections, drag.root, t.onto);
        if (!next) setUi({ repoGroupName: { roots: [t.onto, drag.root] } });
        else commit(next, drag.root, from, t.group);
      } else {
        commit(moveRepo(sections, drag.root, t.group, t.index), drag.root, from, t.group);
      }
    }
    setDrag(null);
  };

  const props = (root: string) => ({
    ref: (el: HTMLDivElement | null) => {
      if (el) els.current.set(`r:${root}`, el);
      else els.current.delete(`r:${root}`);
    },
    onPointerDown: (e: PointerEvent) => {
      dragged.current = false;
      if (e.button === 0)
        setDrag({
          root,
          y: e.clientY,
          dy: Number.NaN,
          id: e.pointerId,
          marks: [],
          rest: sections,
          target: null,
          items: [],
          gap: 0,
          pitch: 0,
        });
    },
    onPointerMove: (e: PointerEvent<HTMLElement>) => {
      if (!drag || drag.id !== e.pointerId) return;
      const dy = e.clientY - drag.y;
      let d = drag;
      if (Number.isNaN(drag.dy)) {
        if (Math.abs(dy) < 4) return;
        e.currentTarget.setPointerCapture(e.pointerId);
        d = { ...drag, ...measure(root) };
      }
      const target = dropTarget(d.marks, e.clientY, d.rest);
      setDrag({ ...d, dy, target, gap: gapFor(d, target) });
    },
    onPointerUp: finish,
    onPointerCancel: () => setDrag(null),
    onClickCapture: swallowClickAfterDrag(dragged),
    // Links are natively draggable; that would cancel the pointer events.
    onDragStart: (e: { preventDefault(): void }) => e.preventDefault(),
    onKeyDown: (e: KeyboardEvent) => {
      if (e.key === "Escape" && drag) setDrag(null);
      if (!e.altKey || (e.key !== "ArrowUp" && e.key !== "ArrowDown")) return;
      e.preventDefault();
      const next = stepRepo(sections, root, e.key === "ArrowUp" ? -1 : 1);
      commit(next, root, groupOf(sections, root), groupOf(next, root));
    },
    "aria-keyshortcuts": "Alt+ArrowUp Alt+ArrowDown",
    "data-dragging": moving && drag.root === root ? "" : undefined,
    "data-drop-onto": moving && drag.target?.onto === root ? "" : undefined,
    className:
      // A right-clicked row keeps a hover tint plus a ring while its menu is open,
      // so it reads as the menu's row without looking like the active repo.
      "group/repo relative data-[dragging]:z-10 data-[dragging]:cursor-grabbing data-[dragging]:[&>:first-child]:bg-foreground/[0.07] data-[dragging]:[&>:first-child]:shadow-md data-[drop-onto]:[&>:first-child]:bg-bottle-soft data-[drop-onto]:[&>:first-child]:ring-1 data-[drop-onto]:[&>:first-child]:ring-bottle/60 data-[drop-onto]:[&>:first-child]:ring-inset data-[menu-open]:[&>:first-child]:bg-foreground/[0.045] data-[menu-open]:[&>:first-child]:text-foreground data-[menu-open]:[&>:first-child]:ring-1 data-[menu-open]:[&>:first-child]:ring-foreground/25 data-[menu-open]:[&>:first-child]:ring-inset",
    style:
      moving && drag.root === root ? { transform: `translateY(${drag.dy}px)`, transition: "none" } : slide(`r:${root}`),
  });

  const headRef = (group: string) => (el: HTMLElement | null) => {
    if (el) els.current.set(`h:${group}`, el);
    else els.current.delete(`h:${group}`);
  };

  // Names for the toast, from the rows on screen.
  const movedNote = (root: string, group: string | null) => {
    const name = els.current.get(`r:${root}`)?.querySelector("a")?.getAttribute("aria-label") ?? "Repository";
    return group ? `Moved ${name} to ${group}` : `${name} is ungrouped`;
  };

  const commit = (next: RepoSection[], root: string, from: string | null, to: string | null) => {
    if (JSON.stringify(next) !== JSON.stringify(sections)) save(next, from !== to ? movedNote(root, to) : undefined);
  };

  const over =
    moving && drag.target && drag.target.onto === undefined && isFolded(drag.target.group) ? drag.target.group : null;
  return { props, headRef, slide, over };
}

/**
 * Drag a group's heading to move the whole group among the groups; the
 * others slide out of its way. Ungrouped repos stay first.
 */
function useGroupDrag(sections: RepoSection[], compact: boolean, save: (s: RepoSection[], done?: string) => void) {
  type Block = { group: string; top: number; bottom: number };
  type Drag = { group: string; y: number; dy: number; id: number; blocks: Block[] };
  const [drag, setDrag] = useState<Drag | null>(null);
  const els = useRef(new Map<string, HTMLElement>());
  const dragged = useRef(false);
  const moving = drag !== null && !Number.isNaN(drag.dy);
  const groups = sections.filter((s) => s.group !== null).map((s) => s.group as string);

  // The place among the groups the dragged one would take. A group above
  // stays above until the dragged one's top passes its middle; a group below
  // moves above once the dragged one's bottom does.
  const target = (d: Drag) => {
    const me = d.blocks.find((b) => b.group === d.group);
    if (!me) return groups.indexOf(d.group);
    const from = d.blocks.indexOf(me);
    return d.blocks.filter((b, i) => {
      if (i === from) return false;
      const mid = (b.top + b.bottom) / 2;
      return i < from ? mid < me.top + d.dy : mid < me.bottom + d.dy;
    }).length;
  };

  const slide = (group: string): CSSProperties | undefined => {
    if (!moving) return undefined;
    if (group === drag.group) return { transform: `translateY(${drag.dy}px)`, transition: "none" };
    const from = groups.indexOf(drag.group);
    const to = target(drag);
    const at = groups.indexOf(group);
    const me = drag.blocks.find((b) => b.group === drag.group);
    const pitch = me ? me.bottom - me.top + (compact ? 4 : 1) : 0;
    const dy = from < to && at > from && at <= to ? -pitch : from > to && at >= to && at < from ? pitch : 0;
    return { transform: dy ? `translateY(${dy}px)` : undefined, transition: "transform 150ms ease-out" };
  };

  const props = (group: string) => ({
    onPointerDown: (e: PointerEvent) => {
      dragged.current = false;
      if (e.button === 0) setDrag({ group, y: e.clientY, dy: Number.NaN, id: e.pointerId, blocks: [] });
    },
    onPointerMove: (e: PointerEvent<HTMLElement>) => {
      if (!drag || drag.id !== e.pointerId) return;
      const dy = e.clientY - drag.y;
      let d = drag;
      if (Number.isNaN(drag.dy)) {
        if (Math.abs(dy) < 4) return;
        e.currentTarget.setPointerCapture(e.pointerId);
        const blocks = groups.flatMap((g) => {
          const b = els.current.get(g)?.getBoundingClientRect();
          return b ? [{ group: g, top: b.top, bottom: b.bottom }] : [];
        });
        d = { ...drag, blocks };
      }
      setDrag({ ...d, dy });
    },
    onPointerUp: () => {
      if (moving) {
        dragged.current = true;
        const to = target(drag);
        if (to !== groups.indexOf(drag.group)) save(moveGroup(sections, drag.group, to));
      }
      setDrag(null);
    },
    onPointerCancel: () => setDrag(null),
    onClickCapture: swallowClickAfterDrag(dragged),
  });

  const blockRef = (group: string) => (el: HTMLElement | null) => {
    if (el) els.current.set(group, el);
    else els.current.delete(group);
  };

  return { props, slide, blockRef, dragging: moving ? drag.group : null };
}

/**
 * A group in the collapsed sidebar: one tile with the group's mark, lit when
 * the repo you're in belongs to it. Hover or a click opens its repos beside
 * the rail. Drag one up or down there to reorder the group, or out onto the
 * rail: onto another group's tile to move it there, onto an ungrouped repo
 * to take it out of the group, in that place.
 */
function RailGroup({
  name,
  repos,
  activeId,
  index,
  running,
  headRef,
  sections,
  save,
  onMenu,
  onRailGap,
  style,
}: {
  name: string;
  repos: (RepoRef & Partial<RepoSummary>)[];
  activeId?: string;
  index: Map<string, number>;
  running: string[];
  headRef: (el: HTMLElement | null) => void;
  sections: RepoSection[];
  save: (s: RepoSection[], done?: string) => void;
  onMenu: (m: { x: number; y: number; repo: RepoRef }) => void;
  /** Where among the ungrouped repos a repo dragged out would land; null: not there. */
  onRailGap: (at: number | null) => void;
  style?: CSSProperties;
}) {
  const [open, setOpen] = useState(false);
  // The rail as it stood when a drag left the popover, before anything slid:
  // where the drop lands is read from it, so a sliding tile can't flip it.
  const rail = useRef<{ mids: number[]; tiles: { el: HTMLElement; top: number; bottom: number }[] } | null>(null);
  const gapAt = useRef<number | null>(null);
  // Hover opens it after a beat and keeps it open while the pointer crosses
  // into it; leaving both closes it after another, unless a drag is on.
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const later = (next: boolean, ms: number) => {
    clearTimeout(timer.current);
    timer.current = setTimeout(() => setOpen(next), ms);
  };
  type Drag = { root: string; x: number; y: number; dx: number; dy: number; id: number };
  const [drag, setDrag] = useState<Drag | null>(null);
  const moving = drag !== null && (Math.abs(drag.dx) > 3 || Math.abs(drag.dy) > 3);
  const dragged = useRef(false);
  const list = useRef<HTMLDivElement>(null);
  const over = useRef<HTMLElement | null>(null);
  const hover = {
    onPointerEnter: () => later(true, 120),
    onPointerLeave: () => {
      if (!drag) later(false, 220);
    },
  };
  const active = repos.some((r) => r.id === activeId);
  const busy = repos.some((r) => running.includes(r.root) || r.refreshing);
  const PITCH = 32;
  const from = drag ? repos.findIndex((r) => r.root === drag.root) : -1;
  const inside = (x: number) => {
    const b = list.current?.getBoundingClientRect();
    return !!b && x >= b.left;
  };
  const to =
    drag && moving && inside(drag.x + drag.dx)
      ? Math.max(0, Math.min(repos.length - 1, from + Math.round(drag.dy / PITCH)))
      : from;

  const mark = (el: HTMLElement | null) => {
    if (over.current === el) return;
    over.current?.removeAttribute("data-drop-over");
    el?.setAttribute("data-drop-over", "");
    over.current = el;
  };

  // Off the popover: a group's tile (its own: nowhere), or a gap among the ungrouped repos.
  const landing = (x: number, y: number): { tile: HTMLElement | null; gap: number | null } => {
    if (inside(x)) return { tile: null, gap: null };
    rail.current ??= {
      mids: [...document.querySelectorAll<HTMLElement>("[data-rail-root]")].map((el) => {
        const b = el.getBoundingClientRect();
        return b.top + b.height / 2;
      }),
      tiles: [...document.querySelectorAll<HTMLElement>("[data-rail-group]")].map((el) => {
        const b = el.getBoundingClientRect();
        return { el, top: b.top, bottom: b.bottom };
      }),
    };
    const { tiles } = rail.current;
    // Among the group tiles, the nearest one, so the slits between them don't flicker a gap.
    if (tiles.length && y >= tiles[0].top && y < tiles[tiles.length - 1].bottom) {
      const near = tiles.reduce((a, t) =>
        Math.abs(y - (t.top + t.bottom) / 2) < Math.abs(y - (a.top + a.bottom) / 2) ? t : a,
      );
      return { tile: near.el, gap: null };
    }
    return { tile: null, gap: rail.current.mids.filter((m) => m < y).length };
  };

  const end = () => {
    mark(null);
    rail.current = null;
    gapAt.current = null;
    onRailGap(null);
    setDrag(null);
  };

  const rowDrag = (r: RepoRef) => ({
    onPointerDown: (e: PointerEvent) => {
      dragged.current = false;
      if (e.button === 0) setDrag({ root: r.root, x: e.clientX, y: e.clientY, dx: 0, dy: 0, id: e.pointerId });
    },
    onPointerMove: (e: PointerEvent<HTMLElement>) => {
      if (!drag || drag.id !== e.pointerId) return;
      const dx = e.clientX - drag.x;
      const dy = e.clientY - drag.y;
      if (!moving && Math.abs(dx) <= 3 && Math.abs(dy) <= 3) return;
      e.currentTarget.setPointerCapture(e.pointerId);
      clearTimeout(timer.current);
      setDrag({ ...drag, dx, dy });
      const { tile, gap } = landing(e.clientX, e.clientY);
      mark(tile && tile.dataset.railGroup !== name ? tile : null);
      if (gap !== gapAt.current) {
        gapAt.current = gap;
        onRailGap(gap);
      }
    },
    onPointerUp: (e: PointerEvent) => {
      if (drag && moving) {
        dragged.current = true;
        const t = landing(e.clientX, e.clientY).tile;
        if (t?.dataset.railGroup && t.dataset.railGroup !== name) {
          save(moveRepo(sections, drag.root, t.dataset.railGroup), `Moved ${r.name} to ${t.dataset.railGroup}`);
          setOpen(false);
        } else if (gapAt.current !== null) {
          save(moveRepo(sections, drag.root, null, gapAt.current), `${r.name} is ungrouped`);
          setOpen(false);
        } else if (to !== from) {
          save(moveRepo(sections, drag.root, name, to));
        }
      }
      end();
    },
    onPointerCancel: end,
    onClickCapture: swallowClickAfterDrag(dragged),
    onDragStart: (e: { preventDefault(): void }) => e.preventDefault(),
    onContextMenu: (e: { preventDefault(): void; clientX: number; clientY: number }) => {
      e.preventDefault();
      onMenu({ x: e.clientX, y: e.clientY, repo: r });
    },
  });

  const out = !!drag && moving && !inside(drag.x + drag.dx);
  const dragging = drag && moving ? repos.find((r) => r.root === drag.root) : undefined;
  const slide = (i: number): CSSProperties | undefined => {
    if (!drag || !moving) return undefined;
    // Out on the rail, only its mark follows the pointer; the row waits, faded.
    if (i === from && out) return { opacity: 0.35 };
    if (out) return { transition: "transform 150ms ease-out" };
    if (i === from) {
      return { transform: `translateY(${drag.dy}px)`, transition: "none", position: "relative", zIndex: 10 };
    }
    const dy = from < to && i > from && i <= to ? -PITCH : from > to && i >= to && i < from ? PITCH : 0;
    return { transform: dy ? `translateY(${dy}px)` : undefined, transition: "transform 150ms ease-out" };
  };

  return (
    <Popover open={open || !!drag} onOpenChange={(o) => !drag && setOpen(o)}>
      <PopoverAnchor asChild>
        <div ref={headRef} data-rail-group={name} className="group/rail relative w-fit" style={style} {...hover}>
          <Item
            compact
            noTip
            active={active}
            onClick={() => {
              clearTimeout(timer.current);
              setOpen(!open);
            }}
            icon={<GroupMark name={name} repos={repos} active={active} />}
            big
            spinning={busy}
            label={name}
          />
          <span
            aria-hidden
            className="pointer-events-none absolute inset-0 rounded-lg opacity-0 ring-2 ring-bottle transition-opacity group-data-[drop-over]/rail:opacity-100"
            style={{ width: RAIL_ITEM, height: RAIL_ITEM, marginLeft: (RAIL - RAIL_ITEM) / 2 }}
          />
        </div>
      </PopoverAnchor>
      <PopoverContent
        side="right"
        align="start"
        sideOffset={10}
        className="w-60 p-1.5"
        onOpenAutoFocus={(e) => e.preventDefault()}
        {...hover}
      >
        <PopoverArrow />
        {/* A header, not a row: a small label over a rule. */}
        <div className="mb-1 flex items-center gap-2 border-b px-2 pt-1 pb-2 text-[11px] font-semibold tracking-[0.06em] text-muted-foreground uppercase">
          <GroupMark name={name} repos={repos} className="size-3.5 rounded-[4px] p-[1px]" />
          <span className="truncate">{name}</span>
          <span className="ml-auto font-normal tracking-normal text-faint normal-case tabular-nums">
            {repos.length} {repos.length === 1 ? "repo" : "repos"}
          </span>
        </div>
        {out &&
          dragging &&
          drag &&
          createPortal(
            <span
              aria-hidden
              className="pointer-events-none fixed z-50 flex items-center justify-center rounded-lg bg-sidebar shadow-lg ring-1 ring-border"
              style={{
                left: drag.x + drag.dx - RAIL_ITEM / 2,
                top: drag.y + drag.dy - RAIL_ITEM / 2,
                width: RAIL_ITEM,
                height: RAIL_ITEM,
              }}
            >
              <RepoMark root={dragging.root} name={dragging.name} className="size-[22px]" />
            </span>,
            document.body,
          )}
        <div ref={list}>
          {repos.map((r, i) => {
            const n = index.get(r.root) ?? 0;
            const here = r.id === activeId;
            return (
              <Link
                key={r.id}
                to="/repo/$repoId"
                params={{ repoId: r.id }}
                onClick={() => setOpen(false)}
                {...rowDrag(r)}
                style={slide(i)}
                className={cn(
                  "flex h-8 items-center gap-2.5 rounded-md px-2 text-[13px] outline-none transition-colors",
                  here
                    ? "bg-bottle-soft font-semibold text-bottle"
                    : "text-foreground/85 hover:bg-foreground/[0.05] focus-visible:bg-foreground/[0.05]",
                  // It follows the pointer; hit tests look past it, at the rail.
                  drag?.root === r.root && moving && "pointer-events-none",
                  drag?.root === r.root && moving && !out && "bg-popover shadow-md ring-1 ring-border",
                )}
              >
                <RepoMark root={r.root} name={r.name} active={here} />
                <span className="min-w-0 flex-1 truncate">{r.name}</span>
                {r.generation !== undefined && <RepoState repo={r as RepoSummary} />}
                {n < 9 && (
                  <span className="font-mono text-[11px] text-faint">
                    {MOD}
                    {n + 1}
                  </span>
                )}
              </Link>
            );
          })}
        </div>
      </PopoverContent>
    </Popover>
  );
}

/**
 * A row that folds away with its group: its height eases to nothing. It
 * clips only while it folds or opens, so a dragged row's shadow shows.
 */
function Collapse({ open, gap, children }: { open: boolean; gap: number; children: ReactNode }) {
  const [clip, setClip] = useState(!open);
  useLayoutEffect(() => {
    if (!open) setClip(true);
  }, [open]);
  return (
    <div
      inert={!open}
      aria-hidden={!open || undefined}
      className="grid transition-[grid-template-rows,opacity] duration-200 ease-out"
      style={{ gridTemplateRows: open ? "1fr" : "0fr", opacity: open ? 1 : 0 }}
      onTransitionEnd={(e) => {
        if (e.target === e.currentTarget && e.propertyName === "grid-template-rows" && open) setClip(false);
      }}
    >
      <div className="min-h-0" style={{ overflow: clip ? "hidden" : "visible", paddingTop: gap }}>
        {children}
      </div>
    </div>
  );
}

/** Text that fades out as the sidebar collapses; its space stays so nothing shifts. */
function Fade({ compact, className, children }: { compact: boolean; className?: string; children: ReactNode }) {
  return (
    <span
      aria-hidden={compact || undefined}
      className={cn("truncate transition-opacity duration-150", compact && "opacity-0", className)}
    >
      {children}
    </span>
  );
}

/** A collapsed item: a square, as the rail always was. */
const RAIL_ITEM = 36;
const ITEM_HEIGHT = 36;

const ITEM =
  "group flex shrink-0 items-center overflow-hidden rounded-lg text-[13.5px] transition-[width,height,margin,background-color,color] duration-200 ease-out [&_svg]:size-4";

type LinkTarget =
  | { to: "/repo/$repoId"; params: { repoId: string } }
  | { to: "/doctor" | "/cleanup" | "/history" | "/schedule" | "/trash" | "/disk" }
  | { to: "/settings"; search: { repo?: string } };

/**
 * A sidebar row: icon slot, label, and whatever sits on the right. Its width
 * shrinks to the icon slot with the sidebar; the tooltip only shows then.
 */
function Item({
  compact,
  active = false,
  muted = false,
  link,
  onClick,
  icon,
  label,
  right,
  dot,
  count = 0,
  spinning = false,
  big = false,
  tip,
  noTip = false,
}: {
  compact: boolean;
  active?: boolean;
  muted?: boolean;
  link?: LinkTarget;
  onClick?: () => void;
  icon: ReactNode;
  label: string;
  right?: ReactNode;
  /** A status dot on the icon, shown only when collapsed. */
  dot?: string | null;
  /** A number on the icon's corner, open or collapsed. */
  count?: number;
  spinning?: boolean;
  /** Repo tiles grow more than line icons. */
  big?: boolean;
  tip?: ReactNode;
  /** No tooltip: something else names it (a popover). */
  noTip?: boolean;
}) {
  const className = cn(
    ITEM,
    active
      ? "bg-bottle-soft font-semibold text-bottle [&_svg]:text-bottle"
      : cn(
          "hover:bg-foreground/[0.045] hover:text-foreground [&_svg]:text-muted-foreground",
          muted ? "text-muted-foreground" : "text-foreground/85",
        ),
  );
  // Collapsed: 36px squares centred on the rail. Open: full-width rows.
  // The icon slot keeps its centre on the rail's axis in both.
  const style = compact
    ? { width: RAIL_ITEM, height: RAIL_ITEM, marginLeft: (RAIL - RAIL_ITEM) / 2 }
    : { width: "calc(100% - 16px)", height: ITEM_HEIGHT, marginLeft: 8 };
  const inner = (
    <>
      <span
        className="flex shrink-0 items-center justify-center transition-[width] duration-200 ease-out"
        style={{ width: compact ? RAIL_ITEM : RAIL - 16 }}
      >
        {/* Grows with the collapse; the dot and spinner ride its corner. */}
        <span
          className="relative flex transition-transform duration-200 ease-out"
          style={{ transform: compact && big ? `scale(${22 / 18})` : undefined }}
        >
          {icon}
          {spinning && (
            <Loader
              className={cn(
                "!size-2.5 absolute -right-1 -bottom-1 animate-spin rounded-full bg-sidebar !text-bottle transition-opacity duration-200 [animation-duration:1.4s]",
                compact ? "opacity-100" : "opacity-0",
              )}
            />
          )}
          {count > 0 && (
            <span className="absolute -top-1.5 -right-2 flex h-3.5 min-w-3.5 items-center justify-center rounded-full bg-muted-foreground px-[3px] font-mono text-[9px] leading-none font-medium text-sidebar ring-[1.5px] ring-sidebar">
              {count > 99 ? "99+" : count}
            </span>
          )}
          {dot && (
            <span
              className={cn(
                "absolute -top-0.5 -right-0.5 size-[5px] rounded-full ring-[1.5px] ring-sidebar transition-opacity duration-200",
                dot,
                compact ? "opacity-100" : "opacity-0",
              )}
            />
          )}
        </span>
      </span>
      <Fade compact={compact} className="min-w-0 flex-1 text-left">
        {label}
      </Fade>
      <span
        className={cn(
          "flex shrink-0 items-center gap-1.5 pr-3 transition-opacity duration-150",
          compact && "pointer-events-none opacity-0",
        )}
      >
        {right}
      </span>
    </>
  );
  const row = link ? (
    <Link
      to={link.to as never}
      params={("params" in link ? link.params : undefined) as never}
      search={("search" in link ? link.search : undefined) as never}
      aria-label={label}
      className={className}
      style={style}
    >
      {inner}
    </Link>
  ) : (
    <button type="button" aria-label={label} onClick={onClick} className={className} style={style}>
      {inner}
    </button>
  );
  // The tooltip stays mounted either way, so collapsing never remounts the row.
  return (
    <Tooltip open={compact && !noTip ? undefined : false}>
      <TooltipTrigger asChild>{row}</TooltipTrigger>
      <TooltipContent side="right">{tip ?? label}</TooltipContent>
    </Tooltip>
  );
}

/** Clone count and a dot for the golden image: sage when fresh, amber when stale; "set up" before init. */
function RepoState({ repo: r }: { repo: RepoSummary }) {
  if (r.error)
    return (
      <Tip content={r.error}>
        <span className="size-1.5 rounded-full bg-destructive" />
      </Tip>
    );
  if (r.generation === null) return <span className="text-[11px] text-amber group-hover:hidden">set up</span>;
  return (
    <Tip content={r.stale ? "Golden image is stale: a new clone would redo work" : "Golden image is fresh"}>
      <span className="flex items-center gap-1.5 group-hover:hidden">
        <span className="text-[12px] tabular-nums text-muted-foreground">{r.clones || ""}</span>
        <span className={cn("size-1.5 rounded-full", r.stale ? "bg-amber" : "bg-sage")} />
      </span>
    </Tip>
  );
}

function ServiceState() {
  const { data: on } = useService();
  if (on === undefined) return null;
  return (
    <Tip content="Background service">
      <span className={cn("flex items-center gap-1 text-[11px]", on ? "text-sage" : "text-faint")}>
        <span className={cn("size-1.5 rounded-full", on ? "bg-sage" : "border border-faint")} />
        {on ? "on" : "off"}
      </span>
    </Tip>
  );
}
