import { LegendList, type LegendListRef } from "@legendapp/list/react";
import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { ArrowDown, ArrowLeft, ChevronDown, ChevronUp, Search } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ConvLinksContext, ItemView, pathsOf, type Step, Steps } from "@/components/conv-parts";
import { LiveBadge, ResumeButton, SourceIcon } from "@/components/sessions";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Skeleton } from "@/components/ui/skeleton";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { useHotkey } from "@/hooks/use-hotkey";
import { useWindowActive } from "@/hooks/use-window-active";
import { api } from "@/lib/api";
import { listen } from "@/lib/bridge";
import { countIn, type FindMatch, findText, MAX_MATCHES, paint, rangesIn } from "@/lib/conv-find";
import { since, tildify } from "@/lib/format";
import { usePrefs } from "@/lib/prefs";
import { openIn } from "@/lib/queries";
import type { AgentSession, ConversationAppended, ConversationPage, ConvItem } from "@/lib/types";

const PAGE = 200;
/** Only when the log can't be watched: how often its tail is read again. */
const FALLBACK_POLL_MS = 10_000;
/** A tail page this long with no call waiting on a result stops growing. */
const TAIL_MAX = 2 * PAGE;

/** What the conversation shows: messages, and the steps between them folded. */
type Row = ({ kind: "item"; item: Exclude<ConvItem, Step> } | { kind: "steps"; steps: Step[] }) & { key: string };

/** Rows with keys from each item's page and place in it, which survive pages going in above. */
function buildRows(pages: ConversationPage[]): Row[] {
  const out: Row[] = [];
  for (const p of pages)
    p.items.forEach((item, i) => {
      const key = `${p.start}:${i}`;
      const last = out[out.length - 1];
      if (item.kind === "tool" || item.kind === "thinking") {
        if (last?.kind === "steps") last.steps.push(item);
        else out.push({ kind: "steps", steps: [item], key });
      } else out.push({ kind: "item", item, key });
    });
  return out;
}

const lastAt = (r: Row) => (r.kind === "steps" ? r.steps[r.steps.length - 1].at : r.item.at);

/** Per user row: seconds from the prompt to the agent's last item before the next prompt. */
function turnTimes(rows: Row[]): Map<string, number> {
  const out = new Map<string, number>();
  let user: { key: string; at: number } | null = null;
  let end = 0;
  const close = () => user && out.set(user.key, end - user.at);
  for (const r of rows) {
    if (r.kind === "item" && r.item.kind === "user") {
      close();
      user = { key: r.key, at: r.item.at };
      end = r.item.at;
    } else end = Math.max(end, lastAt(r));
  }
  close();
  return out;
}

function findMatches(rows: Row[], q: string): FindMatch[] {
  const out: FindMatch[] = [];
  if (!q) return out;
  const add = (row: number, step: number, text: string) => {
    const n = countIn(text, q);
    for (let k = 0; k < n && out.length < MAX_MATCHES; k++) out.push({ row, step, n: k });
  };
  rows.forEach((r, row) => {
    if (r.kind === "item") add(row, -1, findText(r.item));
    else
      r.steps.forEach((s, step) => {
        add(row, step, findText(s));
      });
  });
  return out;
}

/** Where a session was left: its pages and the row at the top of the view. */
type Remembered = { pages: ConversationPage[]; anchor: { key: string; offset: number } | null; atEnd: boolean };
const memory = new Map<string, Remembered>();
const MEMORY_MAX = 24;

function remember(id: string, r: Remembered) {
  memory.delete(id);
  memory.set(id, r);
  if (memory.size > MEMORY_MAX) memory.delete(memory.keys().next().value as string);
}

const waiting = (p: ConversationPage) => p.items.some((i) => i.kind === "tool" && i.result === null);

/**
 * Pages loaded, kept contiguous: earlier pages in front, the tail growing as
 * the log does. Appends come from the app's watch on the log; the tail is
 * read again from its start when an append can't simply go on the end (a
 * call waiting on its result, a gap), and on focus.
 */
function useConversationPages(id: string, initial: ConversationPage[] | undefined) {
  const [pages, setPages] = useState<ConversationPage[]>(initial ?? []);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const ref = useRef(pages);
  ref.current = pages;
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  useEffect(() => {
    if (ref.current.length) return;
    api.conversation(id, null, PAGE).then(
      (p) => mounted.current && setPages([p]),
      (e) => mounted.current && setError(String(e)),
    );
  }, [id]);

  const busy = useRef(false);
  const refresh = useCallback(async () => {
    const tail = ref.current[ref.current.length - 1];
    if (!tail || busy.current) return;
    busy.current = true;
    try {
      const p = await api.conversationAfter(id, tail.start);
      if (!mounted.current) return;
      setPages((cur) => {
        const last = cur[cur.length - 1];
        if (!last || last.start !== p.start) return cur;
        if (
          p.end === last.end &&
          p.total === last.total &&
          waiting(p) === waiting(last) &&
          !!p.session.live === !!last.session.live
        )
          return cur;
        return seal([...cur.slice(0, -1), p]);
      });
    } catch {
      // What's shown stays; the next append or focus tries again.
    } finally {
      busy.current = false;
    }
  }, [id]);

  // Appends: on the end of the tail when they follow it, else a re-read.
  const onAppend = useCallback(
    (ev: ConversationAppended) => {
      const tail = ref.current[ref.current.length - 1];
      if (!tail || ev.id !== id) return;
      if (ev.start !== tail.end || waiting(tail)) {
        void refresh();
        return;
      }
      setPages((cur) => {
        const last = cur[cur.length - 1];
        if (last !== tail) return cur;
        const grown = { ...last, items: [...last.items, ...ev.items], end: ev.end, total: ev.total };
        return seal([...cur.slice(0, -1), grown]);
      });
    },
    [id, refresh],
  );

  // One watch per open conversation; a slow poll if it can't start.
  const loaded = pages.length > 0;
  useEffect(() => {
    if (!loaded) return;
    let off: (() => void) | undefined;
    let poll: ReturnType<typeof setInterval> | undefined;
    let gone = false;
    void listen<ConversationAppended>("conversation-appended", onAppend).then((u) => {
      if (gone) u();
      else off = u;
    });
    const watching = api.watchSession(id).then(
      () => true,
      () => {
        if (!gone) poll = setInterval(() => void refresh(), FALLBACK_POLL_MS);
        return false;
      },
    );
    return () => {
      gone = true;
      off?.();
      clearInterval(poll);
      void watching.then((ok) => {
        if (ok) void api.unwatchSession(id);
      });
    };
  }, [loaded, id, onAppend, refresh]);

  const loadEarlier = useCallback(async () => {
    const first = ref.current[0];
    if (!first || first.start === 0 || loading) return;
    setLoading(true);
    try {
      const p = await api.conversation(id, first.start, PAGE);
      if (mounted.current) setPages((cur) => (cur[0]?.start === first.start ? [p, ...cur] : cur));
    } finally {
      if (mounted.current) setLoading(false);
    }
  }, [id, loading]);

  return { pages, ref, error, loading, refresh, loadEarlier };
}

/** A long tail with no call waiting stops growing: new lines start a page at its end. */
function seal(pages: ConversationPage[]): ConversationPage[] {
  const p = pages[pages.length - 1];
  if (p.end - p.start < TAIL_MAX || waiting(p)) return pages;
  return [...pages, { session: p.session, items: [], start: p.end, end: p.end, total: p.total }];
}

/** The search box: matches stay in place, Enter and Shift+Enter step through them. */
function FindBar({
  query,
  onQuery,
  count,
  at,
  onStep,
  inputRef,
}: {
  query: string;
  onQuery: (q: string) => void;
  count: number;
  at: number;
  onStep: (dir: 1 | -1) => void;
  inputRef: React.RefObject<HTMLInputElement | null>;
}) {
  return (
    <div className="relative mt-1">
      <Search className="pointer-events-none absolute top-1/2 left-2 size-3.5 -translate-y-1/2 text-faint" />
      <Input
        ref={inputRef}
        value={query}
        onChange={(e) => onQuery(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            onStep(e.shiftKey ? -1 : 1);
          } else if (e.key === "Escape") {
            e.preventDefault();
            e.stopPropagation();
            if (query) onQuery("");
            else e.currentTarget.blur();
          }
        }}
        placeholder="Find in the loaded conversation"
        aria-label="Find in the conversation"
        className="h-7 pr-28 pl-7 text-[12.5px]"
      />
      {query.trim() && (
        <div className="absolute top-1/2 right-1 flex -translate-y-1/2 items-center gap-0.5">
          <span className="px-1 text-[11.5px] text-muted-foreground tabular-nums" aria-live="polite">
            {count ? `${at + 1} of ${count}${count >= MAX_MATCHES ? "+" : ""}` : "No matches"}
          </span>
          <Button
            variant="ghost"
            size="icon-xs"
            aria-label="Previous match"
            disabled={!count}
            onClick={() => onStep(-1)}
          >
            <ChevronUp />
          </Button>
          <Button variant="ghost" size="icon-xs" aria-label="Next match" disabled={!count} onClick={() => onStep(1)}>
            <ChevronDown />
          </Button>
        </div>
      )}
    </div>
  );
}

/** A strip along the right edge: a tick per prompt by row index, the rows in view, find's matches. */
function Minimap({
  rows,
  view,
  matchRows,
  onJump,
}: {
  rows: Row[];
  view: [number, number] | null;
  matchRows: number[];
  onJump: (index: number) => void;
}) {
  const n = rows.length;
  if (n < 2) return null;
  const pct = (i: number) => `${((i + 0.5) / n) * 100}%`;
  return (
    <nav className="absolute top-3 right-1.5 bottom-3 w-3" aria-label="Prompts in the conversation">
      {view && (
        <div
          className="absolute inset-x-0 rounded-[3px] bg-foreground/[0.07]"
          style={{ top: `${(view[0] / n) * 100}%`, height: `${(Math.max(1, view[1] - view[0] + 1) / n) * 100}%` }}
        />
      )}
      {matchRows.map((i) => (
        <div
          key={`m${i}`}
          className="pointer-events-none absolute right-0 h-[2px] w-1.5 -translate-y-1/2 rounded-full bg-amber"
          style={{ top: pct(i) }}
        />
      ))}
      {rows.map((r, i) =>
        r.kind === "item" && r.item.kind === "user" ? (
          <Tooltip key={r.key}>
            <TooltipTrigger asChild>
              <button
                type="button"
                aria-label="Jump to this prompt"
                className="group/tick absolute inset-x-0 flex h-2 -translate-y-1/2 items-center"
                style={{ top: pct(i) }}
                onClick={() => onJump(i)}
              >
                <span className="h-[2px] w-full rounded-full bg-muted-foreground/50 group-hover/tick:bg-bottle" />
              </button>
            </TooltipTrigger>
            <TooltipContent side="left" className="max-w-[320px] truncate">
              {r.item.text.trim().split("\n")[0].slice(0, 160)}
            </TooltipContent>
          </Tooltip>
        ) : null,
      )}
    </nav>
  );
}

/**
 * A session's conversation in a virtual list (Legend List, as t3code's
 * timeline): only rows near the viewport mount. It opens at the newest
 * message, or where it was left; scrolling up loads earlier pages, a live
 * session's new lines come in at the end.
 * `onOpen` moves to another session: a subagent's, or back to its parent.
 */
export function Conversation({
  id,
  onOpen,
  sessions,
}: {
  id: string;
  onOpen: (id: string) => void;
  /** Sessions linked to the clone, to name subagents on hover. */
  sessions?: AgentSession[];
}) {
  const [kept] = useState(() => memory.get(id));
  const { pages, ref: pagesRef, error, loading, refresh, loadEarlier } = useConversationPages(id, kept?.pages);
  const listRef = useRef<LegendListRef>(null);
  const pos = useRef({ anchor: kept?.anchor ?? null, atEnd: kept?.atEnd ?? true });
  const prefs = usePrefs();
  const [opened, setOpened] = useState<ReadonlySet<string>>(new Set());
  const [view, setView] = useState<[number, number] | null>(null);
  const [atEnd, setAtEnd] = useState(pos.current.atEnd);
  const [behind, setBehind] = useState(false);

  const tail = pages[pages.length - 1];
  const first = pages[0];
  const s = tail?.session;
  const loaded = pages.length > 0;
  const rows = useMemo(() => buildRows(pages), [pages]);
  const times = useMemo(() => turnTimes(rows), [rows]);
  const lastUser = useMemo(() => rows.findLast((r) => r.kind === "item" && r.item.kind === "user")?.key, [rows]);

  useEffect(
    () => () => {
      if (pagesRef.current.length) remember(id, { pages: pagesRef.current, ...pos.current });
    },
    [id, pagesRef],
  );

  // Back in front: read the tail again, for anything the watch missed.
  const live = !!s?.live;
  const active = useWindowActive();
  useEffect(() => {
    if (loaded && active) void refresh();
  }, [loaded, active, refresh]);

  // New lines while scrolled up: offer a way down after a short wait.
  const end = tail?.end ?? 0;
  const prevEnd = useRef(end);
  useEffect(() => {
    const grew = end > prevEnd.current;
    prevEnd.current = end;
    if (!grew || pos.current.atEnd) return;
    const t = setTimeout(() => !pos.current.atEnd && setBehind(true), 500);
    return () => clearTimeout(t);
  }, [end]);

  // Files the conversation names that exist in its folder become links.
  const cwd = s?.cwd ?? null;
  const candidates = useMemo(() => {
    const out = new Set<string>();
    for (const p of pages) for (const i of p.items) pathsOf(i, out);
    return [...out].sort();
  }, [pages]);
  const found = useQuery({
    queryKey: ["session-paths", cwd, candidates.join("\n")],
    queryFn: () => api.sessionPaths(cwd as string, candidates),
    enabled: !!cwd && candidates.length > 0,
    staleTime: Number.POSITIVE_INFINITY,
    placeholderData: keepPreviousData,
  });
  const links = useMemo(
    () => ({
      paths: new Map(found.data ?? []),
      openPath: (full: string) => void openIn(full, prefs.editor),
      agents: new Map((sessions ?? []).map((a) => [a.id, a])),
    }),
    [found.data, prefs.editor, sessions],
  );

  // ---- find ----
  const [query, setQuery] = useState("");
  const q = query.trim().toLowerCase();
  const matches = useMemo(() => findMatches(rows, q), [rows, q]);
  const [cur, setCur] = useState(-1);
  const at = matches.length ? Math.min(Math.max(cur, 0), matches.length - 1) : -1;
  const m = at >= 0 ? matches[at] : undefined;
  const target = m ? rows[m.row] : undefined;
  const inputRef = useRef<HTMLInputElement>(null);
  const onQuery = (v: string) => {
    setQuery(v);
    // Start from the first match at or below the top of the view.
    const next = findMatches(rows, v.trim().toLowerCase());
    const top = listRef.current?.getState().start ?? 0;
    const i = next.findIndex((x) => x.row >= top);
    setCur(i >= 0 ? i : next.length - 1);
  };
  const step = (dir: 1 | -1) => matches.length && setCur((at + dir + matches.length) % matches.length);
  useHotkey({ key: "f", meta: true }, () => {
    inputRef.current?.focus();
    inputRef.current?.select();
  });
  const matchRows = useMemo(() => [...new Set(matches.map((x) => x.row))], [matches]);

  // Paints matches on the mounted rows, and finds the active one among them.
  const activeRef = useRef<{ key: string; step: number; n: number } | null>(null);
  activeRef.current = m && target ? { key: target.key, step: m.step, n: m.n } : null;
  const activeRange = useCallback((): Range | null => {
    const root = listRef.current?.getScrollableNode();
    const a = activeRef.current;
    if (!root || !a || !q) return null;
    const row = root.querySelector(`[data-row="${CSS.escape(a.key)}"]`);
    const unit = a.step >= 0 ? row?.querySelector(`[data-step="${a.step}"]`) : row;
    if (!unit) return null;
    const rs = rangesIn(unit, q);
    return rs[Math.min(a.n, rs.length - 1)] ?? null;
  }, [q]);
  const repaint = useCallback(() => {
    const root = listRef.current?.getScrollableNode();
    paint(root && q ? rangesIn(root, q) : [], activeRange());
  }, [q, activeRange]);
  useEffect(() => {
    const root = listRef.current?.getScrollableNode();
    if (!loaded || !root) return;
    let frame = 0;
    const later = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(repaint);
    };
    const mo = new MutationObserver(later);
    mo.observe(root, { childList: true, subtree: true, characterData: true });
    later();
    return () => {
      mo.disconnect();
      cancelAnimationFrame(frame);
      paint([], null);
    };
  }, [loaded, repaint]);

  // Stepping: bring the row in (opening its group), then the match itself.
  const mKey = target?.key;
  const mStep = m?.step;
  const mRow = m?.row;
  const matchId = m && target ? `${target.key}/${m.step}/${m.n}` : null;
  useEffect(() => {
    if (!matchId || mRow === undefined) return;
    const list = listRef.current;
    if (!list) return;
    let gone = false;
    void list.scrollToIndex({ index: mRow, animated: false, viewOffset: 96 }).then(() =>
      requestAnimationFrame(() =>
        requestAnimationFrame(() => {
          if (gone) return;
          const r = activeRange();
          const root = list.getScrollableNode();
          if (r && root) {
            const box = root.getBoundingClientRect();
            const rect = r.getBoundingClientRect();
            if (rect.top < box.top + 40 || rect.bottom > box.bottom - 40)
              void list.scrollToOffset({
                offset: root.scrollTop + rect.top - box.top - box.height / 3,
                animated: false,
              });
          }
          repaint();
        }),
      ),
    );
    return () => {
      gone = true;
    };
  }, [matchId, mRow, activeRange, repaint]);

  // ---- scroll position ----
  const onScroll = useRef(0);
  const track = useCallback(() => {
    cancelAnimationFrame(onScroll.current);
    onScroll.current = requestAnimationFrame(() => {
      const list = listRef.current;
      if (!list) return;
      const st = list.getState();
      setView((v) => (v && v[0] === st.start && v[1] === st.end ? v : [st.start, st.end]));
      pos.current = {
        anchor: st.isAtEnd ? null : (list.anchorVisibleContent({ hold: false }) ?? pos.current.anchor),
        atEnd: st.isAtEnd,
      };
      setAtEnd(st.isAtEnd);
      if (st.isAtEnd) setBehind(false);
    });
  }, []);
  useEffect(() => {
    if (rows.length) track();
  }, [rows, track]);

  // Where to open: where it was left, else the end.
  const [initial] = useState(() => {
    if (!kept || kept.atEnd || !kept.anchor) return null;
    const index = buildRows(kept.pages).findIndex((r) => r.key === kept.anchor?.key);
    return index >= 0 ? { index, viewOffset: -kept.anchor.offset } : null;
  });

  // The first jump goes by estimated row sizes: settle on the measured ones.
  useEffect(() => {
    if (!initial) return;
    let frames = 0;
    let raf = 0;
    const settle = () => {
      const list = listRef.current;
      if (!list || frames++ > 6) return;
      void list.scrollToIndex({ ...initial, animated: false }).then(() => {
        raf = requestAnimationFrame(settle);
      });
    };
    raf = requestAnimationFrame(settle);
    return () => cancelAnimationFrame(raf);
  }, [initial]);

  const toggle = (key: string) =>
    setOpened((o) => {
      const next = new Set(o);
      if (!next.delete(key)) next.add(key);
      return next;
    });
  const extra = useMemo(
    () => ({ opened, mKey, mStep, times, lastUser, live }),
    [opened, mKey, mStep, times, lastUser, live],
  );
  const label = s ? (s.kind ? `${s.source_label} subagent` : s.source_label) : "";
  const parent = s?.parent;
  const more = !!first && first.start > 0;

  return (
    <ConvLinksContext.Provider value={links}>
      <div className="flex shrink-0 flex-col gap-1 border-b px-5 pt-4 pb-3">
        <div className="flex items-center gap-2">
          {parent && (
            <Button
              variant="ghost"
              size="icon-xs"
              aria-label="Back to the parent session"
              onClick={() => onOpen(parent)}
            >
              <ArrowLeft />
            </Button>
          )}
          {s && <SourceIcon source={s.source} className="text-muted-foreground" />}
          <h2 className="truncate text-[15px] font-semibold">{s?.title ?? "Conversation"}</h2>
          {s && <LiveBadge live={s.live} />}
          <div className="ml-auto flex items-center gap-2">{s && <ResumeButton s={s} />}</div>
        </div>
        <div className="flex min-w-0 items-center gap-2 text-[12px] text-muted-foreground">
          {s && (
            <>
              <span>{label}</span>
              {s.parent_title && <span className="truncate">· subagent of {s.parent_title}</span>}
              {s.cwd && <span className="truncate font-mono text-[11.5px]">· {tildify(s.cwd)}</span>}
              <span className="shrink-0">· {since(s.last_at)}</span>
            </>
          )}
        </div>
        <FindBar query={query} onQuery={onQuery} count={matches.length} at={at} onStep={step} inputRef={inputRef} />
      </div>
      {!loaded && !error ? (
        <div className="mx-auto w-full max-w-[760px] px-8 py-6">
          <Skeleton className="h-4 w-64" />
        </div>
      ) : error ? (
        <p className="mx-auto w-full max-w-[760px] px-8 py-6 text-[12.5px] text-rose">{error}</p>
      ) : (
        <div className="relative flex min-h-0 flex-1 flex-col">
          <LegendList<Row>
            ref={listRef}
            data={rows}
            keyExtractor={(r) => r.key}
            getItemType={(r) => (r.kind === "steps" ? "steps" : r.item.kind)}
            estimatedItemSize={90}
            extraData={extra}
            initialScrollAtEnd={!initial}
            initialScrollIndex={initial ?? undefined}
            maintainScrollAtEnd
            maintainVisibleContentPosition={{ data: true, size: true }}
            onStartReached={() => void loadEarlier()}
            onStartReachedThreshold={1}
            onScroll={track}
            // The minimap stands in for the scrollbar once it shows (2+ rows).
            showsVerticalScrollIndicator={rows.length < 2}
            data-testid="conversation"
            className="min-h-0 flex-1 overflow-x-hidden overscroll-y-contain [overflow-anchor:none]"
            ListHeaderComponent={
              <div className="flex h-12 items-center justify-center text-[11.5px] text-faint">
                {more ? (
                  <Button
                    variant="ghost"
                    size="xs"
                    className="h-6 text-[11.5px] text-faint"
                    disabled={loading}
                    onClick={() => void loadEarlier()}
                  >
                    {loading ? "Loading earlier…" : `Load earlier (${first.start} more lines)`}
                  </Button>
                ) : (
                  "Start of the conversation"
                )}
              </div>
            }
            ListFooterComponent={<div className="h-6" />}
            renderItem={({ item: r }) => (
              <div data-row={r.key} className="mx-auto flex w-full max-w-[824px] flex-col px-8 pb-4">
                {r.kind === "steps" ? (
                  <Steps
                    steps={r.steps}
                    open={opened.has(r.key) || (mKey === r.key && mStep !== undefined && mStep >= 0)}
                    force={mKey === r.key ? mStep : undefined}
                    onToggle={() => toggle(r.key)}
                    onAgent={onOpen}
                  />
                ) : (
                  <ItemView item={r.item} worked={times.get(r.key)} working={live && r.key === lastUser} />
                )}
              </div>
            )}
          />
          <Minimap
            rows={rows}
            view={view}
            matchRows={matchRows}
            onJump={(index) => void listRef.current?.scrollToIndex({ index, animated: true, viewOffset: 16 })}
          />
          {behind && !atEnd && (
            <button
              type="button"
              className="absolute bottom-4 left-1/2 flex -translate-x-1/2 items-center gap-1.5 rounded-full border bg-background px-3 py-1 text-[12px] shadow-md hover:bg-muted"
              onClick={() => {
                setBehind(false);
                void listRef.current?.scrollToEnd({ animated: true });
              }}
            >
              <ArrowDown className="size-3.5" /> Jump to latest
            </button>
          )}
        </div>
      )}
    </ConvLinksContext.Provider>
  );
}
