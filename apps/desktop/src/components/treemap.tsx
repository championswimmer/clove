import { type ReactNode, useLayoutEffect, useRef, useState } from "react";
import { squarify } from "@/lib/disk";
import { cn } from "@/lib/utils";

export type Tile = {
  key: string;
  value: number;
  color: string;
  label: string;
  sub: string;
  /** What a tile too small for `sub` shows. */
  short: string;
  title: string;
  /** Hatched: space that is going away (the trash). */
  hatched?: boolean;
  onClick?: () => void;
};

const GAP = 3;

/** Tiles sized by value, labelled when there is room. */
export function Treemap({
  tiles,
  height,
  active,
  onHover,
  className,
}: {
  tiles: Tile[];
  height: number;
  active?: string | null;
  onHover?: (key: string | null) => void;
  className?: string;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(0);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    const measure = () => setWidth(el.clientWidth);
    measure();
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);
  const rects = width
    ? squarify(
        tiles.map((t) => t.value),
        { x: 0, y: 0, w: width + GAP, h: height + GAP },
      )
    : [];

  return (
    <div ref={ref} className={cn("relative w-full", className)} style={{ height }} onMouseLeave={() => onHover?.(null)}>
      {rects.map((r, i) => {
        const t = tiles[i];
        const w = r.w - GAP;
        const h = r.h - GAP;
        if (w < 2 || h < 2) return null;
        const big = w > 72 && h > 38;
        const small = !big && w > 46 && h > 20;
        const body: ReactNode = (
          <>
            {big && <span className="block truncate text-[12px] font-semibold leading-tight">{t.label}</span>}
            {(big || small) && (
              <span
                className={cn(
                  "block truncate font-mono tabular-nums opacity-75",
                  big ? "text-[11px]" : "text-[10.5px]",
                )}
              >
                {big ? t.sub : t.short}
              </span>
            )}
          </>
        );
        const cls = cn(
          "absolute overflow-hidden rounded-[6px] px-2 py-1.5 text-left text-[var(--du-ink)] transition-[filter,box-shadow,opacity] duration-150",
          "shadow-[inset_0_0_0_1px_oklch(0_0_0/0.06),inset_0_1px_0_oklch(1_0_0/0.25)]",
          active && active !== t.key && "opacity-55",
          active === t.key && "shadow-[inset_0_0_0_2px_var(--du-ink)]",
          t.onClick && "hover:brightness-[1.06]",
        );
        const style = {
          left: r.x,
          top: r.y,
          width: w,
          height: h,
          background: t.hatched
            ? `repeating-linear-gradient(135deg, ${t.color} 0 6px, color-mix(in oklab, ${t.color} 72%, var(--card)) 6px 12px)`
            : `linear-gradient(160deg, color-mix(in oklab, ${t.color} 88%, white), ${t.color} 70%)`,
        };
        return t.onClick ? (
          <button
            key={t.key}
            type="button"
            title={t.title}
            aria-label={t.title}
            className={cls}
            style={style}
            onClick={t.onClick}
            onMouseEnter={() => onHover?.(t.key)}
          >
            {body}
          </button>
        ) : (
          <div key={t.key} title={t.title} className={cls} style={style} onMouseEnter={() => onHover?.(t.key)}>
            {body}
          </div>
        );
      })}
    </div>
  );
}
