import { ChevronRight, HardDrive, LayoutGrid, Loader, PieChart, TriangleAlert } from "lucide-react";
import { Fragment, useEffect, useRef, useState } from "react";
import { BigBytes } from "@/components/big-bytes";
import { RepoRadial } from "@/components/disk-radial";
import { Empty } from "@/components/empty";
import { Segmented } from "@/components/segmented";
import { type Tile, Treemap } from "@/components/treemap";
import { Skeleton } from "@/components/ui/skeleton";
import { elapsedLabel, useDelayed, useElapsed } from "@/hooks/use-elapsed";
import { fill, insideKindColor, insideName, itemColors, itemTitle, KIND_LABEL, sharedOnce, usageKey } from "@/lib/disk";
import { bytes, ms, since } from "@/lib/format";
import { setPrefs, usePrefs } from "@/lib/prefs";
import { useClones, useDiskInside, useDiskUsage } from "@/lib/queries";
import type { InsideEntry, RepoUsage, Split, UsageItem } from "@/lib/types";
import { cn } from "@/lib/utils";

const keyOf = usageKey;
const pct = (part: number, whole: number) => (whole > 0 ? (part / whole) * 100 : 0);
const COLS = "grid grid-cols-[minmax(0,1fr)_88px_120px_150px_16px] items-center gap-x-3";

/** The repo's Disk tab: `clove du`, with a look inside clones on demand. */
export function DiskUsageView({ root }: { root: string }) {
  const { data, isLoading, isFetching, error, refetch } = useDiskUsage(root);
  const { data: clones } = useClones(root);
  const refreshing = useDelayed(isFetching && !!data);
  const measuring = useElapsed(isFetching);
  useEffect(() => {
    const again = () => void refetch();
    window.addEventListener("clove:refetch", again);
    return () => window.removeEventListener("clove:refetch", again);
  }, [refetch]);
  const [open, setOpen] = useState<string | null>(null);
  const [hover, setHover] = useState<string | null>(null);
  const chart = usePrefs().diskChart;
  // The radial chart opens a breakdown in place; the table and treemap follow it down.
  const [follow, setFollow] = useState(true);

  if (isLoading || (!data && !error))
    return <DiskSkeleton chart={chart} clones={clones?.length ?? null} secs={measuring} />;
  if (!data) {
    return (
      <div className="rounded-xl border border-dashed">
        <Empty icon={<HardDrive />} title="Could not measure this repo">
          {String((error as { message?: string })?.message ?? error)}
        </Empty>
      </div>
    );
  }

  const items = data.items;
  const colors = itemColors(items);
  const color = new Map(items.map((i, n) => [keyOf(i), colors[n]]));
  const known = data.split !== "unknown";
  const toggle = (k: string, scroll = true) => {
    setFollow(scroll);
    setOpen((o) => (o === k ? null : k));
    if (scroll)
      requestAnimationFrame(() =>
        document.getElementById(`du-${k}`)?.scrollIntoView({ block: "nearest", behavior: "smooth" }),
      );
  };
  const tiles: Tile[] = items
    .filter((i) => i.bytes > 0)
    .map((i) => {
      const k = keyOf(i);
      const drill = insideName(i) ? () => toggle(k) : undefined;
      return {
        key: k,
        value: i.bytes,
        color: color.get(k) ?? fill(160, 0.1),
        label: itemTitle(i),
        sub: `${bytes(i.bytes)} · ${Math.round(pct(i.bytes, data.total_bytes))}%`,
        short: bytes(i.bytes),
        title: `${itemTitle(i)}: ${bytes(i.bytes)} (${KIND_LABEL[i.kind]})`,
        hatched: i.kind === "trash",
        onClick: drill,
      };
    });

  return (
    <div className="flex flex-col gap-4">
      <Headline usage={data} refreshing={refreshing} secs={measuring} />
      <div className={cn("flex flex-col gap-4 transition-opacity duration-300", refreshing && "opacity-55")}>
        {data.split !== "exact" && <SplitWarning split={data.split} method={data.method} />}
        {known && tiles.length > 0 && (
          <div className="flex flex-col gap-2">
            <div className="flex items-center justify-between gap-4">
              <span className="text-[12px] text-faint">Click a clone or the golden image to see its folders.</span>
              <Segmented
                label="Chart"
                value={chart}
                options={[
                  { value: "treemap", label: "Treemap", icon: <LayoutGrid /> },
                  { value: "radial", label: "Radial", icon: <PieChart /> },
                ]}
                onChange={(v) => setPrefs({ diskChart: v })}
              />
            </div>
            {chart === "radial" ? (
              <RepoRadial
                root={root}
                usage={data}
                color={color}
                open={open}
                onOpen={(k) => toggle(k, false)}
                active={hover}
                onHover={setHover}
              />
            ) : (
              <Treemap tiles={tiles} height={190} active={hover ?? open} onHover={setHover} className="rounded-xl" />
            )}
          </div>
        )}
        <section className="overflow-hidden rounded-xl border bg-card">
          <div className={cn(COLS, "border-b px-4 py-2 text-[11.5px] font-medium text-muted-foreground")}>
            <span>Where it goes</span>
            <span className="text-right">On disk</span>
            <span className="text-right" title="Blocks it shares with the golden image, counted there">
              Shared with golden
            </span>
            <span className="text-right">Freed if removed</span>
            <span />
          </div>
          <ul>
            {items.map((i) => {
              const k = keyOf(i);
              const what = insideName(i);
              return (
                <Fragment key={k}>
                  <ItemRow
                    id={`du-${k}`}
                    item={i}
                    color={color.get(k) ?? ""}
                    total={data.total_bytes}
                    split={data.split}
                    open={open === k}
                    hovered={hover === k}
                    onHover={(h) => setHover(h ? k : null)}
                    onClick={what ? () => toggle(k) : undefined}
                  />
                  {open === k && what && <InsidePanel root={root} what={what} follow={follow} />}
                </Fragment>
              );
            })}
            <MainRow open={open === "main"} onClick={() => toggle("main")} />
            {open === "main" && <InsidePanel root={root} what="main" follow={follow} />}
          </ul>
        </section>
      </div>
      <p className="text-[12px] leading-relaxed text-faint">
        Measured {since(data.measured_at)} in {ms(data.took_ms)}: {data.method}. Removing a clone moves it to the trash,
        and its space comes back when the trash entry goes. Same as <span className="font-mono">clove du</span>.
      </p>
    </div>
  );
}

function Headline({ usage, refreshing, secs }: { usage: RepoUsage; refreshing: boolean; secs: number }) {
  const shared = sharedOnce(usage);
  const share = pct(usage.total_bytes, usage.naive_bytes);
  return (
    <section className="flex flex-wrap items-center gap-x-10 gap-y-4 rounded-xl border bg-card px-5 py-4">
      <div className={cn("min-w-0 flex-1 transition-opacity duration-300", refreshing && "opacity-55")}>
        <div className="flex items-baseline gap-2">
          <BigBytes value={usage.total_bytes} className="text-[30px] leading-none" />
          <span className="text-[13px] text-muted-foreground">on disk</span>
          {refreshing && (
            <span className="calm-in ml-2 flex items-center gap-1.5 self-center text-[11.5px] text-muted-foreground">
              <Loader className="size-3 animate-spin [animation-duration:1.4s]" />
              Measuring again{elapsedLabel(secs)}
            </span>
          )}
        </div>
        <p className="mt-2 max-w-[460px] text-[12.5px] leading-relaxed text-muted-foreground">
          {shared > 0 ? (
            <>
              Its files add up to <b className="font-medium text-foreground">{bytes(usage.naive_bytes)}</b>.{" "}
              <b className="font-medium text-foreground">{bytes(shared)}</b> of that is shared between the golden image
              and its clones, and counted once here.
            </>
          ) : (
            "Nothing is shared between its image files."
          )}
        </p>
      </div>
      {shared > 0 && (
        <div className="flex w-[300px] flex-col gap-2 text-[11.5px]">
          <CompareBar label="Counted once" value={usage.total_bytes} width={share} strong />
          <CompareBar label="Files add up to" value={usage.naive_bytes} width={100} />
        </div>
      )}
    </section>
  );
}

function CompareBar({
  label,
  value,
  width,
  strong,
}: {
  label: string;
  value: number;
  width: number;
  strong?: boolean;
}) {
  return (
    <div className="grid grid-cols-[92px_1fr_52px] items-center gap-2">
      <span className="text-muted-foreground">{label}</span>
      <span className="h-2 overflow-hidden rounded-full bg-foreground/[0.06]">
        <span
          className="block h-full rounded-full"
          style={{
            width: `${Math.max(2, width)}%`,
            background: strong ? `linear-gradient(90deg, ${fill(88, 1.1)}, ${fill(195)})` : "var(--faint-foreground)",
            opacity: strong ? 1 : 0.45,
          }}
        />
      </span>
      <span className={cn("text-right font-mono tabular-nums", strong ? "text-foreground" : "text-muted-foreground")}>
        {bytes(value)}
      </span>
    </div>
  );
}

function SplitWarning({ split, method }: { split: Split; method: string }) {
  return (
    <div className="flex gap-3 rounded-xl border border-amber/30 bg-amber/[0.07] px-4 py-3 text-[12.5px] leading-relaxed">
      <TriangleAlert className="mt-0.5 size-4 shrink-0 text-amber" />
      <div>
        <div className="font-medium">
          {split === "unknown" ? "Only the total is known" : "The split between items is approximate"}
        </div>
        <div className="text-muted-foreground">
          {split === "unknown"
            ? "The total is exact, but this system can't tell how it splits between clones, so the items below show no sizes."
            : "The total is exact. How it splits between items is an estimate, and can be off for clones that share more than the golden image."}{" "}
          Measured from {method}.
        </div>
      </div>
    </div>
  );
}

function ItemRow({
  id,
  item: i,
  color,
  total,
  split,
  open,
  hovered,
  onHover,
  onClick,
}: {
  id: string;
  item: UsageItem;
  color: string;
  total: number;
  split: Split;
  open: boolean;
  hovered: boolean;
  onHover: (on: boolean) => void;
  onClick?: () => void;
}) {
  const known = split !== "unknown";
  const approx = split === "approximate" ? "≈ " : "";
  const num = (v: number) => (known ? `${approx}${bytes(v)}` : "?");
  const named = i.kind === "clone" || i.kind === "trash";
  const freed =
    i.freed_bytes === null || !known
      ? null
      : i.kind === "golden"
        ? `${approx}${bytes(i.freed_bytes)} by a refresh`
        : num(i.freed_bytes);
  const Row = onClick ? "button" : "div";
  return (
    <li id={id} className="border-b last:border-b-0">
      <Row
        type={onClick ? "button" : undefined}
        onClick={onClick}
        onMouseEnter={() => onHover(true)}
        onMouseLeave={() => onHover(false)}
        aria-expanded={onClick ? open : undefined}
        className={cn(
          COLS,
          "w-full px-4 py-2 text-left text-[12.5px] transition-colors",
          onClick && "hover:bg-accent/60",
          (hovered || open) && "bg-accent/60",
        )}
      >
        <span className="flex min-w-0 items-center gap-2.5">
          <span
            className={cn("size-3 shrink-0 rounded-[3px]", i.kind === "trash" && "opacity-80")}
            style={{ background: color }}
          />
          <span className="flex min-w-0 flex-col gap-1">
            <span className="flex min-w-0 items-baseline gap-2">
              <span className={cn("truncate", named ? "font-mono text-[12px]" : "font-medium")}>{itemTitle(i)}</span>
              {i.kind !== "golden" && i.kind !== "state" && i.kind !== "logs" && (
                <span className="shrink-0 text-[11px] text-faint">{named ? KIND_LABEL[i.kind] : null}</span>
              )}
              {i.kind === "shared" && (
                <span className="truncate text-[11px] text-faint">mostly an older golden image</span>
              )}
            </span>
            {known && (
              <span className="h-[3px] w-full max-w-[280px] rounded-full bg-foreground/[0.05]">
                <span
                  className="block h-full rounded-full"
                  style={{ width: `${Math.max(0.6, pct(i.bytes, total))}%`, background: color }}
                />
              </span>
            )}
          </span>
        </span>
        <span className="text-right font-mono tabular-nums">{num(i.bytes)}</span>
        <span className="text-right font-mono text-muted-foreground tabular-nums">
          {i.shared_with_golden > 0 && known ? num(i.shared_with_golden) : <span className="text-faint">–</span>}
        </span>
        <span
          className="truncate text-right font-mono text-muted-foreground tabular-nums"
          title={i.freed_bytes === null ? "Can't be removed on its own" : undefined}
        >
          {freed ?? <span className="text-faint">–</span>}
        </span>
        <span className="flex justify-end text-faint">
          {onClick && <ChevronRight className={cn("size-3.5 transition-transform", open && "rotate-90")} />}
        </span>
      </Row>
      {!!i.checkpoints?.length && known && (
        <ul className="pb-1.5">
          {i.checkpoints.map((c) => (
            <li
              key={c.id}
              className={cn(COLS, "px-4 py-0.5 text-[11.5px] text-muted-foreground")}
              title="Blocks only this checkpoint holds: counted in the clone's number, freed by dropping it"
            >
              <span className="flex min-w-0 items-center gap-2 pl-[22px]">
                <span className="text-faint">↳</span>
                <span className="text-faint">checkpoint</span>
                <span className="truncate font-mono">{c.id}</span>
              </span>
              <span className="text-right font-mono tabular-nums">{num(c.own_bytes)}</span>
              <span />
              <span className="text-right font-mono tabular-nums">{num(c.own_bytes)}</span>
              <span />
            </li>
          ))}
        </ul>
      )}
    </li>
  );
}

function MainRow({ open, onClick }: { open: boolean; onClick: () => void }) {
  return (
    <li id="du-main" className="border-t bg-muted/30">
      <button
        type="button"
        onClick={onClick}
        aria-expanded={open}
        className={cn(COLS, "w-full px-4 py-2 text-left text-[12.5px] hover:bg-accent/60", open && "bg-accent/60")}
      >
        <span className="flex min-w-0 items-center gap-2.5">
          <span className="size-3 shrink-0 rounded-[3px] border border-dashed border-foreground/30" />
          <span className="font-medium">Main checkout</span>
          <span className="truncate text-[11px] text-faint">yours, not clove's: not in the total</span>
        </span>
        <span />
        <span />
        <span className="text-right text-[11.5px] text-muted-foreground">Look inside</span>
        <span className="flex justify-end text-faint">
          <ChevronRight className={cn("size-3.5 transition-transform", open && "rotate-90")} />
        </span>
      </button>
    </li>
  );
}

/** `clove du --inside`: what a clone, the golden image or the main checkout holds. */
function InsidePanel({ root, what, follow }: { root: string; what: string; follow: boolean }) {
  const { data, error, isLoading } = useDiskInside(root, what);
  const secs = useElapsed(isLoading);
  const ref = useRef<HTMLLIElement>(null);
  const shown = !isLoading;
  useEffect(() => {
    if (shown && follow) ref.current?.scrollIntoView({ block: "nearest", behavior: "smooth" });
  }, [shown, follow]);
  return (
    <li ref={ref} className="@container border-b bg-muted/40 px-4 py-4 animate-in fade-in-0 duration-200">
      {isLoading ? (
        <div className="calm-in">
          <p className="mb-3.5 flex items-center gap-1.5 text-[12.5px] text-muted-foreground">
            <Loader className="size-3 animate-spin [animation-duration:1.4s]" />
            Reading every file in{" "}
            {what === "main" ? "the main checkout" : what === "golden" ? "the golden image" : what}…{elapsedLabel(secs)}
          </p>
          <div className="grid gap-x-8 gap-y-5 @min-[620px]:grid-cols-2">
            {[0, 1].map((n) => (
              <div key={n} className="flex flex-col gap-2.5">
                <Skeleton className="h-3 w-24" />
                {n === 0 && <Skeleton className="h-2.5 rounded-full" />}
                {[0, 1, 2, 3].map((r) => (
                  <div key={r} className="grid grid-cols-[112px_1fr_56px] items-center gap-2.5">
                    <Skeleton className="h-3" style={{ width: `${80 - r * 12}%` }} />
                    <Skeleton className="h-1.5 rounded-full" style={{ width: `${70 - r * 16}%` }} />
                    <Skeleton className="ml-auto h-3 w-10" />
                  </div>
                ))}
              </div>
            ))}
          </div>
        </div>
      ) : !data ? (
        <p className="text-[12.5px] text-muted-foreground">
          Could not look inside: {String((error as { message?: string })?.message ?? error)}
        </p>
      ) : (
        <>
          <div className="mb-3.5 flex flex-wrap items-baseline gap-x-3 gap-y-1 text-[12.5px]">
            <span>
              <b className="font-semibold tabular-nums">{bytes(data.bytes)}</b> in{" "}
              <span className="tabular-nums">{data.files.toLocaleString("en-US")}</span> files
            </span>
            <span className="text-muted-foreground">
              File sizes inside, blocks shared with the golden image included: not what removing it frees.
            </span>
          </div>
          <div className="grid gap-x-8 gap-y-5 @min-[620px]:grid-cols-2">
            <div>
              <h4 className="mb-2 text-[11.5px] font-medium text-muted-foreground">By kind of folder</h4>
              <StackedBar entries={data.kinds} total={data.bytes} />
              <Bars entries={data.kinds} total={data.bytes} color={(e) => insideKindColor(e.name)} />
            </div>
            <div>
              <h4 className="mb-2 text-[11.5px] font-medium text-muted-foreground">By top folder</h4>
              <Bars
                entries={data.entries.slice(0, 7)}
                total={data.bytes}
                color={(e) => insideKindColor(e.name.replace(/\/$/, ""))}
                mono
              />
              {data.entries.length > 7 && (
                <p className="mt-1.5 text-[11.5px] text-faint">
                  {data.entries.length - 7} more, {bytes(data.entries.slice(7).reduce((n, e) => n + e.bytes, 0))}
                </p>
              )}
            </div>
          </div>
          <p className="mt-3.5 text-[11.5px] leading-relaxed text-faint">
            {data.note && <>{data.note[0].toUpperCase() + data.note.slice(1)}. </>}
            {data.volume_used !== undefined && (
              <>
                Its volume says {bytes(data.volume_used)} used. Files cloned inside the volume count once per file
                above.{" "}
              </>
            )}
            Read in {ms(data.took_ms)}.
          </p>
        </>
      )}
    </li>
  );
}

function StackedBar({ entries, total }: { entries: InsideEntry[]; total: number }) {
  return (
    <div className="mb-3 flex h-2.5 gap-px overflow-hidden rounded-full bg-foreground/[0.05]">
      {entries
        .filter((e) => e.bytes > 0)
        .map((e) => (
          <span
            key={e.name}
            title={`${e.name}: ${bytes(e.bytes)}`}
            style={{ width: `${pct(e.bytes, total)}%`, background: insideKindColor(e.name) }}
          />
        ))}
    </div>
  );
}

function Bars({
  entries,
  total,
  color,
  mono,
}: {
  entries: InsideEntry[];
  total: number;
  color: (e: InsideEntry) => string;
  mono?: boolean;
}) {
  return (
    <ul className="flex flex-col gap-1.5">
      {entries.map((e) => (
        <li key={e.name} className="grid grid-cols-[112px_1fr_56px] items-center gap-2.5 text-[12px]">
          <span className={cn("flex min-w-0 items-center gap-1.5", mono && "font-mono text-[11.5px]")}>
            {!mono && <span className="size-2 shrink-0 rounded-[2px]" style={{ background: color(e) }} />}
            <span className="truncate">{e.name}</span>
          </span>
          <span className="h-1.5 rounded-full bg-foreground/[0.05]">
            <span
              className="block h-full rounded-full"
              style={{ width: `${Math.max(0.5, pct(e.bytes, total))}%`, background: color(e) }}
            />
          </span>
          <span className="text-right font-mono text-muted-foreground tabular-nums">{bytes(e.bytes)}</span>
        </li>
      ))}
    </ul>
  );
}

/** The tab's shape while the first measure runs: headline, chart and table. */
export function DiskSkeleton({
  chart,
  clones,
  secs,
}: {
  chart: "treemap" | "radial";
  clones: number | null;
  secs: number;
}) {
  return (
    <div className="calm-in flex flex-col gap-4">
      <section className="flex items-center gap-10 rounded-xl border bg-card px-5 py-4">
        <div className="flex flex-1 flex-col gap-3">
          <Skeleton className="h-7 w-36" />
          <Skeleton className="h-3 w-[60%]" />
          <span className="flex items-center gap-1.5 text-[12px] text-muted-foreground">
            <Loader className="size-3 animate-spin [animation-duration:1.4s]" />
            {clones === null
              ? "Measuring its images…"
              : `Measuring the golden image and ${clones} clone${clones === 1 ? "" : "s"}…`}
            {elapsedLabel(secs)}
          </span>
        </div>
        <div className="flex w-[300px] flex-col gap-3">
          <Skeleton className="h-2 w-[30%]" />
          <Skeleton className="h-2" />
        </div>
      </section>
      {chart === "radial" ? (
        <div className="flex items-center gap-8 rounded-xl border bg-card px-5 py-4" style={{ height: 350 }}>
          <div className="flex size-[316px] shrink-0 items-center justify-center">
            <div className="size-[244px] animate-pulse rounded-full border-[46px] border-muted" />
          </div>
          <div className="flex flex-1 flex-col gap-2.5">
            {[70, 55, 62, 40].map((w) => (
              <Skeleton key={w} className="h-3" style={{ width: `${w}%` }} />
            ))}
          </div>
        </div>
      ) : (
        <div className="grid h-[190px] grid-cols-[3fr_1.4fr_1.2fr_1fr] grid-rows-2 gap-[3px]">
          <Skeleton className="row-span-2 rounded-[6px]" />
          <Skeleton className="row-span-2 rounded-[6px]" />
          <Skeleton className="rounded-[6px]" />
          <Skeleton className="rounded-[6px]" />
          <Skeleton className="rounded-[6px]" />
          <Skeleton className="rounded-[6px]" />
        </div>
      )}
      <section className="overflow-hidden rounded-xl border bg-card">
        <div className={cn(COLS, "border-b px-4 py-2 text-[11.5px] font-medium text-muted-foreground")}>
          <span>Where it goes</span>
          <span className="text-right">On disk</span>
          <span className="text-right">Shared with golden</span>
          <span className="text-right">Freed if removed</span>
          <span />
        </div>
        {[46, 38, 34, 30, 26].map((w) => (
          <div key={w} className={cn(COLS, "border-b px-4 py-3 last:border-b-0")}>
            <span className="flex items-center gap-2.5">
              <Skeleton className="size-3 rounded-[3px]" />
              <Skeleton className="h-3" style={{ width: `${w}%` }} />
            </span>
            <Skeleton className="ml-auto h-3 w-12" />
            <Skeleton className="ml-auto h-3 w-12" />
            <Skeleton className="ml-auto h-3 w-12" />
            <span />
          </div>
        ))}
      </section>
    </div>
  );
}
