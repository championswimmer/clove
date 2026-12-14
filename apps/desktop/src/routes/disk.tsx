import { Link } from "@tanstack/react-router";
import { ChevronRight, HardDrive, Loader, TriangleAlert } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { PageTitle, PaneHeader } from "@/components/app-shell";
import { BigBytes } from "@/components/big-bytes";
import { RepoMark } from "@/components/sidebar";
import { type Arc, Sunburst } from "@/components/sunburst";
import { Skeleton } from "@/components/ui/skeleton";
import { elapsedLabel, useDelayed, useElapsed } from "@/hooks/use-elapsed";
import { fill, type RepoSplit, SPLIT_COLOR, splitRepo } from "@/lib/disk";
import { bytes } from "@/lib/format";
import { useDiskUsageAll, useDiskUsages, useRepoList } from "@/lib/queries";
import type { RepoRef, RepoUsage } from "@/lib/types";
import { cn } from "@/lib/utils";

const HOME = "~/.clove";
const homeColor = fill(160, 0.15);
const pct = (part: number, whole: number) => (whole > 0 ? (part / whole) * 100 : 0);
/** Repo colours: clear of the golden image's and the clones' in the outer ring. */
const HUES = [292, 345, 250, 22, 150, 120];

const PARTS: [keyof RepoSplit, string][] = [
  ["golden", "Golden image"],
  ["clones", "Clones"],
  ["trash", "Trash"],
  ["other", "Other"],
];

/** A repo on the page: listed at once, its numbers once its measure lands. */
type Row = { ref: RepoRef; usage?: RepoUsage; error?: unknown; fetching: boolean };

/**
 * `clove du --all-repos`, repo by repo: the list shows at once and each repo
 * fills in as its own measure lands; the disk's free space comes last.
 */
export function DiskPage() {
  const { data: list, isLoading: listing } = useRepoList();
  const refs = list ?? [];
  const results = useDiskUsages(refs.map((r) => r.root));
  const rows: Row[] = refs.map((ref, i) => ({
    ref,
    usage: results[i]?.data,
    error: results[i]?.error,
    fetching: !!results[i]?.isFetching,
  }));
  const measured = rows.filter((r) => r.usage);
  const pending = rows.filter((r) => !r.usage && !r.error).length;
  const done = refs.length > 0 && pending === 0;
  // Home and the disk's size only once the repos are in: it would measure them all again.
  const all = useDiskUsageAll(done);
  const refreshing = useDelayed(done && rows.some((r) => r.fetching));
  const secs = useElapsed(pending > 0 || listing);
  const [hover, setHover] = useState<string | null>(null);

  // A colour per repo in list order, so it doesn't change as measures land; biggest first, unmeasured at the end.
  const colors = new Map(refs.map((r, i) => [r.root, fill(HUES[i % HUES.length])]));
  const sorted = [...measured].sort((a, b) => (b.usage?.total_bytes ?? 0) - (a.usage?.total_bytes ?? 0));
  const ordered = [...sorted, ...rows.filter((r) => !r.usage)];
  const home = all.data?.home_bytes ?? 0;
  const total = measured.reduce((n, r) => n + (r.usage?.total_bytes ?? 0), 0) + home;
  const naive = measured.reduce((n, r) => n + (r.usage?.naive_bytes ?? 0), 0) + home;

  useEffect(() => {
    const again = () => {
      for (const r of results) void r.refetch();
      void all.refetch();
    };
    window.addEventListener("clove:refetch", again);
    return () => window.removeEventListener("clove:refetch", again);
  }, [results, all]);

  return (
    <>
      <PaneHeader>
        <PageTitle icon={<HardDrive />}>Disk usage</PageTitle>
        <span className="text-[12.5px] text-muted-foreground">
          What clove takes on this disk, shared blocks counted once
        </span>
        <div data-tauri-drag-region className="h-full flex-1" />
      </PaneHeader>
      <div className="@container min-h-0 flex-1 overflow-y-auto">
        <div className="mx-auto flex max-w-[960px] flex-col gap-4 px-6 pt-5 pb-16">
          <div className={cn("flex flex-col gap-4 transition-opacity duration-300", refreshing && "opacity-55")}>
            <DiskCard
              total={total}
              naive={naive}
              measured={measured.length}
              count={refs.length}
              listing={listing}
              secs={secs}
              refreshing={refreshing}
              disk={all.data ? { free: all.data.disk_free ?? 0, size: all.data.disk_total ?? 0 } : null}
              repos={sorted.map((r) => ({ root: r.ref.root, name: r.ref.name, bytes: r.usage?.total_bytes ?? 0 }))}
              colors={colors}
            />
            <Repos
              rows={ordered}
              colors={colors}
              total={total}
              home={all.data ? home : null}
              listing={listing}
              hover={hover}
              onHover={setHover}
            />
          </div>
          <p className="text-[12px] leading-relaxed text-faint">
            Each repo counts the blocks its clones share with its golden image once. Same as{" "}
            <span className="font-mono">clove du --all-repos</span>; a repo's Disk tab shows where its space goes.
          </p>
        </div>
      </div>
    </>
  );
}

function DiskCard({
  total,
  naive,
  measured,
  count,
  listing,
  secs,
  refreshing,
  disk,
  repos,
  colors,
}: {
  total: number;
  naive: number;
  measured: number;
  count: number;
  listing: boolean;
  secs: number;
  refreshing: boolean;
  disk: { free: number; size: number } | null;
  repos: { root: string; name: string; bytes: number }[];
  colors: Map<string, string>;
}) {
  const shared = Math.max(0, naive - total);
  const partial = measured < count;
  const other = disk ? Math.max(0, disk.size - disk.free - total) : 0;
  return (
    <section className="rounded-xl border bg-card px-5 py-4">
      <div className="flex flex-wrap items-end justify-between gap-x-8 gap-y-2">
        <div>
          <div className="flex items-baseline gap-2">
            {measured === 0 ? (
              <Skeleton className="h-[30px] w-28" />
            ) : (
              <BigBytes value={total} className="text-[30px] leading-none" />
            )}
            <span className="text-[13px] text-muted-foreground">
              {listing
                ? "on disk"
                : partial
                  ? `on disk so far, ${measured} of ${count} repos measured`
                  : `on disk across ${count} repo${count === 1 ? "" : "s"}`}
            </span>
          </div>
          {partial || listing ? (
            <p className="calm-in mt-2 flex items-center gap-1.5 text-[12.5px] text-muted-foreground">
              <Loader className="size-3 animate-spin [animation-duration:1.4s]" />
              Measuring each repo's images{elapsedLabel(secs)}
            </p>
          ) : refreshing ? (
            <p className="calm-in mt-2 flex items-center gap-1.5 text-[12.5px] text-muted-foreground">
              <Loader className="size-3 animate-spin [animation-duration:1.4s]" />
              Measuring again
            </p>
          ) : shared > 0 ? (
            <p className="mt-2 text-[12.5px] text-muted-foreground">
              Their files add up to <b className="font-medium text-foreground">{bytes(naive)}</b>.{" "}
              <b className="font-medium text-foreground">{bytes(shared)}</b> of that is shared, and counted once here.
            </p>
          ) : null}
        </div>
        {disk && disk.size > 0 && (
          <div className="text-right text-[12.5px] text-muted-foreground">
            <b className="font-medium text-foreground tabular-nums">{bytes(disk.free)}</b> free of{" "}
            <span className="tabular-nums">{bytes(disk.size)}</span>
          </div>
        )}
      </div>
      {disk && disk.size > 0 ? (
        <>
          <div className="mt-4 flex h-3 overflow-hidden rounded-full bg-foreground/[0.06]">
            {repos.map((r) => (
              <span
                key={r.root}
                title={`${r.name}: ${bytes(r.bytes)}`}
                className="border-r border-card last:border-r-0"
                style={{ width: `${pct(r.bytes, disk.size)}%`, background: colors.get(r.root) }}
              />
            ))}
            <span
              title={`Other files: ${bytes(other)}`}
              className="bg-foreground/[0.16]"
              style={{ width: `${pct(other, disk.size)}%` }}
            />
          </div>
          <div className="mt-2.5 flex flex-wrap gap-x-5 gap-y-1 text-[11.5px] text-muted-foreground">
            <Key color={`linear-gradient(90deg, ${[...colors.values()].join(", ")})`}>
              clove <b className="font-medium text-foreground tabular-nums">{bytes(total)}</b> ·{" "}
              {pct(total, disk.size).toFixed(1)}% of the disk
            </Key>
            <Key color="color-mix(in oklab, var(--foreground) 16%, transparent)">
              Other files <span className="tabular-nums">{bytes(other)}</span>
            </Key>
            <Key color="color-mix(in oklab, var(--foreground) 6%, transparent)">
              Free <span className="tabular-nums">{bytes(disk.free)}</span>
            </Key>
          </div>
        </>
      ) : (
        <div className="mt-4">
          <Skeleton className="h-3 rounded-full" />
          <p className="mt-2.5 text-[11.5px] text-faint">The disk's size and free space come once every repo is in.</p>
        </div>
      )}
    </section>
  );
}

function Key({ color, children }: { color: string; children: ReactNode }) {
  return (
    <span className="flex items-center gap-1.5">
      <span className="size-2.5 rounded-[3px]" style={{ background: color }} />
      <span>{children}</span>
    </span>
  );
}

function Repos({
  rows,
  colors,
  total,
  home,
  listing,
  hover,
  onHover,
}: {
  rows: Row[];
  colors: Map<string, string>;
  total: number;
  home: number | null;
  listing: boolean;
  hover: string | null;
  onHover: (k: string | null) => void;
}) {
  const measured = rows.filter((r) => r.usage);
  const max = Math.max(1, ...measured.map((r) => r.usage?.total_bytes ?? 0));
  const [hovered, setHovered] = useState<Arc | null>(null);
  // Rings: repos, then each repo's golden image, clones, trash and the rest.
  const arcs: Arc[] = [
    ...measured.map((r) => {
      const u = r.usage as RepoUsage;
      const s = splitRepo(u);
      return {
        key: r.ref.root,
        value: u.total_bytes,
        color: colors.get(r.ref.root) ?? homeColor,
        label: r.ref.name,
        children: PARTS.map(([k, label]) => ({
          key: `${r.ref.root}/${k}`,
          group: r.ref.root,
          value: s[k],
          color: SPLIT_COLOR[k],
          label: `${label} of ${r.ref.name}`,
          hatched: k === "trash",
        })),
      };
    }),
    ...(home ? [{ key: HOME, value: home, color: homeColor, label: HOME }] : []),
  ];

  return (
    <section className="grid items-center gap-x-8 gap-y-5 rounded-xl border bg-card px-5 py-5 @min-[720px]:grid-cols-[256px_1fr]">
      <div className="mx-auto">
        {measured.length === 0 ? (
          <div className="calm-in flex size-[256px] items-center justify-center">
            <div className="size-[212px] animate-pulse rounded-full border-[34px] border-muted" />
          </div>
        ) : (
          <Sunburst
            arcs={arcs}
            total={total}
            hole={72}
            rings={[32, 18]}
            box={256}
            labelRings={1}
            active={hover}
            hovered={hovered?.key ?? null}
            onHover={(a) => {
              setHovered(a);
              onHover(a ? (a.group ?? a.key) : null);
            }}
            center={
              hovered ? (
                <>
                  <span className="max-w-[124px] truncate text-[11px] text-muted-foreground">{hovered.label}</span>
                  <BigBytes value={hovered.value} className="text-[22px] leading-tight" />
                  <span className="text-[10.5px] text-faint tabular-nums">
                    {pct(hovered.value, total) < 1 ? "<1" : Math.round(pct(hovered.value, total))}% of clove's
                  </span>
                </>
              ) : (
                <>
                  <span className="text-[11px] text-muted-foreground">
                    {measured.length < rows.length
                      ? `${measured.length} of ${rows.length} measured`
                      : `${rows.length} repo${rows.length === 1 ? "" : "s"}`}
                  </span>
                  <BigBytes value={total} className="text-[24px] leading-tight" />
                  <span className="text-[10.5px] text-faint">on disk</span>
                </>
              )
            }
          />
        )}
      </div>
      <div className="min-w-0">
        <div className="mb-2 flex flex-wrap items-center gap-x-4 gap-y-1 pl-[30px] text-[11.5px] text-muted-foreground">
          {PARTS.map(([k, label]) => (
            <Key key={k} color={SPLIT_COLOR[k]}>
              {label}
            </Key>
          ))}
        </div>
        <ul className="flex flex-col">
          {listing &&
            [0, 1, 2].map((n) => (
              <li
                key={n}
                className="calm-in grid grid-cols-[18px_minmax(0,1fr)_120px_14px] items-center gap-x-3 px-1.5 py-2.5"
              >
                <Skeleton className="size-[18px] rounded-[5px]" />
                <span className="flex flex-col gap-2">
                  <Skeleton className="h-3 w-20" />
                  <Skeleton className="h-2 rounded-full" style={{ width: `${70 - n * 20}%` }} />
                </span>
                <Skeleton className="ml-auto h-3 w-14" />
                <span />
              </li>
            ))}
          {rows.map((r) => (
            <RepoRow
              key={r.ref.root}
              row={r}
              color={colors.get(r.ref.root)}
              max={max}
              hovered={hover === r.ref.root}
              onHover={(on) => onHover(on ? r.ref.root : null)}
            />
          ))}
          <li
            onMouseEnter={() => onHover(HOME)}
            onMouseLeave={() => onHover(null)}
            className={cn(
              "mt-1 grid grid-cols-[18px_minmax(0,1fr)_120px_14px] items-center gap-x-3 rounded-lg border-t px-1.5 pt-2.5 pb-2",
              hover === HOME && "bg-accent/70",
            )}
          >
            <span className="size-[18px] rounded-[5px]" style={{ background: homeColor }} />
            <span className="min-w-0 text-[12.5px]">
              <span className="font-mono">{HOME}</span>
              <span className="ml-2 text-[11.5px] text-faint">caches, sessions and logs outside any repo</span>
            </span>
            {home === null ? (
              <Skeleton className="ml-auto h-3 w-12" />
            ) : (
              <span className="text-right font-mono text-[12.5px] tabular-nums">{bytes(home)}</span>
            )}
            <span />
          </li>
        </ul>
      </div>
    </section>
  );
}

function RepoRow({
  row,
  color,
  max,
  hovered,
  onHover,
}: {
  row: Row;
  color: string | undefined;
  max: number;
  hovered: boolean;
  onHover: (on: boolean) => void;
}) {
  const u = row.usage;
  const secs = useElapsed(!u && !row.error);
  const body = (
    <>
      <RepoMark name={row.ref.name} />
      <span className="min-w-0">
        <span className="flex items-baseline gap-2">
          {color && <span className="size-2 shrink-0 self-center rounded-full" style={{ background: color }} />}
          <span className="truncate text-[13px] font-medium">{row.ref.name}</span>
          {u && u.split !== "exact" && (
            <span
              className="flex items-center gap-1 text-[11px] text-amber"
              title={`The split is ${u.split}: ${u.method}`}
            >
              <TriangleAlert className="size-3" />
              {u.split === "unknown" ? "total only" : "approximate"}
            </span>
          )}
          {!u && !row.error && <span className="calm-in text-[11px] text-faint">measuring{elapsedLabel(secs)}</span>}
          {!u && !!row.error && (
            <span className="truncate text-[11px] text-destructive">
              {String((row.error as { message?: string })?.message ?? row.error)}
            </span>
          )}
        </span>
        {u ? (
          <span
            className="mt-1.5 flex h-2 gap-px overflow-hidden rounded-full animate-in fade-in-0 duration-300"
            style={{ width: `${Math.max(2, pct(u.total_bytes, max))}%` }}
          >
            {PARTS.map(([k]) => {
              const s = splitRepo(u);
              return s[k] > 0 ? (
                <span
                  key={k}
                  title={`${k}: ${bytes(s[k])}`}
                  style={{ width: `${pct(s[k], u.total_bytes)}%`, background: SPLIT_COLOR[k] }}
                />
              ) : null;
            })}
          </span>
        ) : (
          <Skeleton className="calm-in mt-1.5 h-2 w-[40%] rounded-full" />
        )}
      </span>
      <span className="text-right">
        {u ? (
          <>
            <span className="block font-mono text-[12.5px] tabular-nums">{bytes(u.total_bytes)}</span>
            <span
              className="block font-mono text-[11px] whitespace-nowrap text-faint tabular-nums"
              title="Its files added up"
            >
              {bytes(u.naive_bytes)} in files
            </span>
          </>
        ) : (
          <Skeleton className="ml-auto h-3 w-14" />
        )}
      </span>
      <ChevronRight className="size-3.5 text-faint" />
    </>
  );
  return (
    <li onMouseEnter={() => onHover(true)} onMouseLeave={() => onHover(false)}>
      <Link
        to="/repo/$repoId"
        params={{ repoId: row.ref.id }}
        search={{ view: "disk" }}
        className={cn(
          "grid grid-cols-[18px_minmax(0,1fr)_120px_14px] items-center gap-x-3 rounded-lg px-1.5 py-2 transition-colors hover:bg-accent/70",
          hovered && "bg-accent/70",
        )}
      >
        {body}
      </Link>
    </li>
  );
}
