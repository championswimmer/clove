import { bytes } from "@/lib/format";
import { cn } from "@/lib/utils";

/** A big number with a smaller unit: "28.7 GB". */
export function BigBytes({ value, className }: { value: number; className?: string }) {
  const [num, unit] = bytes(value).split(" ");
  return (
    <span className={cn("font-semibold tracking-tight tabular-nums", className)}>
      {num}
      <span className="ml-1 text-[0.55em] font-medium text-muted-foreground">{unit}</span>
    </span>
  );
}
