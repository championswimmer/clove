import type { NestedNote } from "@/lib/types";

/** Nested projects detection left out, each listed: nothing is dropped without a word. */
export function NestedNotes({ notes }: { notes: NestedNote[] }) {
  return (
    <div className="flex flex-col gap-1.5">
      {notes.map((n) => (
        <div key={n.what}>
          <div className={n.warn ? "text-amber" : "text-muted-foreground"}>{n.what}</div>
          <ul className="selectable font-mono text-[11.5px] text-muted-foreground">
            {n.dirs.map((d) => (
              <li key={d}>{d}</li>
            ))}
          </ul>
        </div>
      ))}
    </div>
  );
}
