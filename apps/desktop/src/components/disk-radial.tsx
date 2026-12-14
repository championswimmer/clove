import { ArrowLeft } from "lucide-react";
import { useState } from "react";
import { BigBytes } from "@/components/big-bytes";
import { type Arc, Sunburst } from "@/components/sunburst";
import { insideName, itemTitle, KIND_LABEL, usageKey } from "@/lib/disk";
import { bytes } from "@/lib/format";
import { useDiskInside } from "@/lib/queries";
import type { Inside, RepoUsage, UsageItem } from "@/lib/types";

const pct = (part: number, whole: number) => (whole > 0 ? (part / whole) * 100 : 0);
const share = (part: number, whole: number) => {
  const p = pct(part, whole);
  return p > 0 && p < 1 ? "<1%" : `${Math.round(p)}%`;
};
/** Top folders shown as arcs; the rest go in one. */
const FOLDERS = 7;

/** What hovering an arc tells. */
type Info =
  | { kind: "item"; item: UsageItem }
  | { kind: "checkpoint"; item: UsageItem; id: string; bytes: number }
  | { kind: "folder"; item: UsageItem; name: string; bytes: number; inside: Inside; scaled: number };

/** Folders take their item's hue, lighter and lighter, so the ring reads as part of it. */
function folderColor(parent: string, n: number): string {
  return `color-mix(in oklab, ${parent} ${[92, 72, 56, 44][n % 4]}%, var(--card))`;
}

/**
 * The repo's items as rings, like 2DriveScan's sunburst: the total in the
 * centre, then the items, then checkpoints under their clone, and the open
 * clone's (or golden image's) top folders outside it.
 */
export function RepoRadial({
  root,
  usage,
  color,
  open,
  onOpen,
  active,
  onHover,
}: {
  root: string;
  usage: RepoUsage;
  color: Map<string, string>;
  open: string | null;
  onOpen: (key: string) => void;
  active: string | null;
  onHover: (key: string | null) => void;
}) {
  const [hovered, setHovered] = useState<string | null>(null);
  const openItem = usage.items.find((i) => usageKey(i) === open) ?? null;
  const what = openItem ? insideName(openItem) : null;
  const { data: inside, isLoading: reading } = useDiskInside(root, what);
  const info = new Map<string, Info>();

  const checkpointArcs = (i: UsageItem, k: string, c: string): Arc[] =>
    (i.checkpoints ?? []).map((cp) => {
      const key = `${k}/cp:${cp.id}`;
      info.set(key, { kind: "checkpoint", item: i, id: cp.id, bytes: cp.own_bytes });
      return {
        key,
        group: k,
        value: cp.own_bytes,
        color: `color-mix(in oklab, ${c} 62%, var(--card))`,
        label: cp.id,
      };
    });

  // Every item, checkpoints on the next ring.
  const overview = (): Arc[] =>
    usage.items
      .filter((i) => i.bytes > 0)
      .map((i) => {
        const k = usageKey(i);
        const c = color.get(k) ?? "var(--muted)";
        info.set(k, { kind: "item", item: i });
        return {
          key: k,
          value: i.bytes,
          color: c,
          label: itemTitle(i),
          hatched: i.kind === "trash",
          onClick: insideName(i) ? () => onOpen(k) : undefined,
          children: checkpointArcs(i, k, c),
        };
      });

  // Drilled into one item, as 2DriveScan zooms into a folder: the item on the
  // first ring (its checkpoints split off), its top folders outside it.
  const zoomed = (i: UsageItem): Arc[] => {
    const k = usageKey(i);
    const c = color.get(k) ?? "var(--muted)";
    info.set(k, { kind: "item", item: i });
    const cps = checkpointArcs(i, k, c).map((a) => ({ ...a, color: `color-mix(in oklab, ${c} 55%, var(--card))` }));
    const tree = i.bytes - cps.reduce((n, a) => n + a.value, 0);
    const folders: Arc[] = [];
    if (inside && inside.bytes > 0) {
      const top = inside.entries.slice(0, FOLDERS);
      const rest = inside.entries.slice(FOLDERS).reduce((n, e) => n + e.bytes, 0);
      const all = rest > 0 ? [...top, { name: "other files", bytes: rest, files: 0 }] : top;
      all.forEach((e, n) => {
        // The ring splits the item's own bytes in the proportions of its file sizes.
        const scaled = (e.bytes / inside.bytes) * tree;
        const key = `${k}/f:${e.name}`;
        info.set(key, { kind: "folder", item: i, name: e.name, bytes: e.bytes, inside, scaled });
        folders.push({
          key,
          group: k,
          value: scaled,
          color:
            e.name === "other files"
              ? "color-mix(in oklab, var(--faint-foreground) 45%, var(--card))"
              : folderColor(c, n),
          label: e.name,
        });
      });
    } else if (reading) {
      folders.push({
        key: `${k}/reading`,
        group: k,
        value: tree,
        color: `color-mix(in oklab, ${c} 45%, var(--card))`,
        label: `reading ${what === "golden" ? "the golden image" : i.name}…`,
        pulse: true,
      });
    }
    return [
      { key: k, value: tree, color: c, label: itemTitle(i), children: folders, onClick: () => onOpen(k) },
      ...cps,
    ];
  };

  const zoom = openItem && what ? openItem : null;
  const arcs = zoom ? zoomed(zoom) : overview();

  const now = hovered ? info.get(hovered) : undefined;
  const centerValue =
    now?.kind === "item"
      ? now.item.bytes
      : now?.kind === "checkpoint"
        ? now.bytes
        : now?.kind === "folder"
          ? now.bytes
          : null;

  return (
    <div className="flex flex-wrap items-center gap-x-8 gap-y-4 rounded-xl border bg-card px-5 py-4">
      <Sunburst
        arcs={arcs}
        total={zoom ? zoom.bytes : usage.total_bytes}
        hole={64}
        rings={zoom ? [38, 50] : [46, 24]}
        box={316}
        active={zoom ? null : active}
        hovered={hovered}
        onHover={(a) => {
          setHovered(a?.key ?? null);
          onHover(a ? (a.group ?? a.key) : null);
        }}
        center={
          now && centerValue !== null ? (
            <>
              <span className="max-w-[104px] truncate text-[11px] text-muted-foreground">
                {now.kind === "item" ? itemTitle(now.item) : now.kind === "checkpoint" ? now.id : now.name}
              </span>
              <BigBytes value={centerValue} className="text-[20px] leading-tight" />
              <span className="text-[10.5px] text-faint">
                {now.kind === "folder" ? "file sizes" : share(centerValue, usage.total_bytes)}
              </span>
            </>
          ) : zoom ? (
            <>
              <span className="max-w-[104px] truncate text-[11px] text-muted-foreground">{itemTitle(zoom)}</span>
              <BigBytes value={zoom.bytes} className="text-[22px] leading-tight" />
              <span className="text-[10.5px] text-faint">on disk</span>
            </>
          ) : (
            <>
              <span className="text-[11px] text-muted-foreground">{usage.repo}</span>
              <BigBytes value={usage.total_bytes} className="text-[22px] leading-tight" />
              <span className="text-[10.5px] text-faint">on disk</span>
            </>
          )
        }
      />
      <div className="min-w-[240px] flex-1">
        {now ? (
          <Details info={now} total={usage.total_bytes} color={color.get(usageKey(now.item)) ?? ""} open={open} />
        ) : (
          <Legend
            usage={usage}
            color={color}
            zoom={zoom}
            inside={inside}
            reading={reading}
            onBack={() => zoom && onOpen(usageKey(zoom))}
          />
        )}
      </div>
    </div>
  );
}

function Legend({
  usage,
  color,
  zoom,
  inside,
  reading,
  onBack,
}: {
  usage: RepoUsage;
  color: Map<string, string>;
  zoom: UsageItem | null;
  inside: Inside | undefined;
  reading: boolean;
  onBack: () => void;
}) {
  if (zoom) {
    const c = color.get(usageKey(zoom)) ?? "";
    return (
      <div className="flex flex-col gap-3 text-[12.5px]">
        <button
          type="button"
          onClick={onBack}
          className="flex w-fit items-center gap-1.5 rounded-md text-[12px] text-muted-foreground hover:text-foreground"
        >
          <ArrowLeft className="size-3.5" /> All of {usage.repo}
        </button>
        <p className="leading-relaxed text-muted-foreground">
          Inner ring: <b className="font-medium text-foreground">{itemTitle(zoom)}</b>
          {zoom.checkpoints?.length ? " and its checkpoints" : ""}. Outer ring: its top folders, splitting its{" "}
          {bytes(zoom.bytes)} in proportion to their file sizes.
        </p>
        {inside ? (
          <ul className="grid grid-cols-[repeat(auto-fill,minmax(180px,1fr))] gap-x-4 gap-y-1.5">
            {inside.entries.slice(0, FOLDERS).map((e, n) => (
              <li key={e.name} className="flex min-w-0 items-center gap-2 text-[12px]">
                <span className="size-2.5 shrink-0 rounded-[3px]" style={{ background: folderColor(c, n) }} />
                <span className="truncate font-mono text-[11.5px]">{e.name}</span>
                <span className="ml-auto font-mono text-[11.5px] text-muted-foreground tabular-nums">
                  {bytes(e.bytes)}
                </span>
              </li>
            ))}
          </ul>
        ) : reading ? (
          <p className="text-[12px] text-faint">Reading every file in it…</p>
        ) : null}
      </div>
    );
  }
  const top = usage.items.filter((i) => i.bytes > 0).slice(0, 7);
  return (
    <div className="flex flex-col gap-3 text-[12.5px]">
      <p className="leading-relaxed text-muted-foreground">
        Inner ring: what holds the space. Outer ring: checkpoints under their clone. Click a clone or the golden image
        to see its folders.
      </p>
      <ul className="grid grid-cols-[repeat(auto-fill,minmax(180px,1fr))] gap-x-4 gap-y-1.5">
        {top.map((i) => (
          <li key={usageKey(i)} className="flex min-w-0 items-center gap-2 text-[12px]">
            <span className="size-2.5 shrink-0 rounded-[3px]" style={{ background: color.get(usageKey(i)) }} />
            <span className="truncate">{itemTitle(i)}</span>
            <span className="ml-auto font-mono text-[11.5px] text-muted-foreground tabular-nums">{bytes(i.bytes)}</span>
          </li>
        ))}
      </ul>
    </div>
  );
}

function Details({ info, total, color, open }: { info: Info; total: number; color: string; open: string | null }) {
  const i = info.item;
  const drill = insideName(i);
  const rows: [string, string][] = [];
  let title = itemTitle(i);
  let sub: string = KIND_LABEL[i.kind];
  let note: string | null = null;
  if (info.kind === "item") {
    rows.push(["On disk", `${bytes(i.bytes)} · ${share(i.bytes, total)} of the total`]);
    if (i.shared_with_golden > 0) rows.push(["Shared with golden", bytes(i.shared_with_golden)]);
    rows.push([
      "Freed if removed",
      i.freed_bytes === null
        ? "can't go on its own"
        : i.kind === "golden"
          ? `${bytes(i.freed_bytes)} by a refresh`
          : bytes(i.freed_bytes),
    ]);
    if (drill) note = open === usageKey(i) ? "Click to go back to every item." : "Click to see its folders.";
  } else if (info.kind === "checkpoint") {
    title = info.id;
    sub = `checkpoint of ${i.name}`;
    rows.push(["Only it holds", bytes(info.bytes)], ["Freed if dropped", bytes(info.bytes)]);
    note = "Counted in the clone's number.";
  } else {
    title = info.name;
    sub = `in ${itemTitle(i)}`;
    rows.push(
      ["File sizes", `${bytes(info.bytes)} · ${share(info.bytes, info.inside.bytes)} of what is inside`],
      ["Arc", `${bytes(info.scaled)} of its ${bytes(i.bytes)} on disk, scaled`],
    );
    note =
      "File sizes include blocks shared with the golden image, so this ring splits its own bytes in the same proportions: an estimate, not what deleting the folder frees.";
  }
  return (
    <div className="flex flex-col gap-2.5 text-[12.5px]">
      <div className="flex min-w-0 items-center gap-2.5">
        <span className="size-3 shrink-0 rounded-[3px]" style={{ background: color }} />
        <span className="truncate font-medium">{title}</span>
        <span className="shrink-0 text-[11.5px] text-faint">{sub}</span>
      </div>
      <dl className="grid grid-cols-[132px_1fr] gap-x-3 gap-y-1">
        {rows.map(([k, v]) => (
          <div key={k} className="contents">
            <dt className="text-muted-foreground">{k}</dt>
            <dd className="font-mono text-[12px] tabular-nums">{v}</dd>
          </div>
        ))}
      </dl>
      {note && <p className="max-w-[420px] text-[11.5px] leading-relaxed text-faint">{note}</p>}
    </div>
  );
}
