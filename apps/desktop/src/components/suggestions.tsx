import { Copy, Lightbulb } from "lucide-react";
import { useState } from "react";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { api } from "@/lib/api";
import { useApplySuggestion, useSuggestions } from "@/lib/queries";
import { toast } from "@/lib/toast";
import type { SetupSuggestion } from "@/lib/types";
import { cn } from "@/lib/utils";

/**
 * "N setup suggestions" in the repo header: steps the golden image could
 * run, learned from what agents ran by hand in the repo's clones. Shows only
 * when there are some.
 */
export function SuggestionsBadge({ root }: { root: string }) {
  const { data, refetch } = useSuggestions(root);
  const [open, setOpen] = useState(false);
  const n = data?.suggestions.length ?? 0;
  if (!data || n === 0) return null;
  return (
    <>
      <button
        type="button"
        onClick={() => {
          setOpen(true);
          void refetch();
        }}
        className="flex h-7 items-center gap-1.5 rounded-md border border-amber/30 bg-amber/10 px-2 text-[12px] text-amber hover:bg-amber/15"
        title="Installs, builds or codegen agents ran by hand in 2 clones or more"
      >
        <Lightbulb className="size-3.5" />
        {n} setup suggestion{n === 1 ? "" : "s"}
      </button>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent width="xl" className="gap-4">
          <DialogHeader>
            <DialogTitle className="text-[15px]">Setup suggestions for {data.repo}</DialogTitle>
            <DialogDescription className="text-[13px] leading-relaxed">
              Commands agents ran by hand in this repo's clones that a step could run once in the golden image. Read
              from {data.sessions} agent session{data.sessions === 1 ? "" : "s"} in {data.clones} clone
              {data.clones === 1 ? "" : "s"}. Ask an agent to "tune clove for this repo" to test them first.
            </DialogDescription>
          </DialogHeader>
          <ul className="flex min-w-0 flex-col gap-3" aria-label="Setup suggestions">
            {data.suggestions.map((s) => (
              <SuggestionCard key={s.name} root={root} s={s} />
            ))}
          </ul>
        </DialogContent>
      </Dialog>
    </>
  );
}

const CONFIDENCE: Record<SetupSuggestion["confidence"], string> = {
  high: "text-sage",
  medium: "text-amber",
  low: "text-muted-foreground",
};

function SuggestionCard({ root, s }: { root: string; s: SetupSuggestion }) {
  const apply = useApplySuggestion(root);
  const [confirm, setConfirm] = useState(false);
  const e = s.evidence;
  const why = [
    `${e.clones.length} clones`,
    e.fixes > 0 && `fixed a missing artifact in ${e.fixes}`,
    e.confirmed > 0 && `the failing command passed after it in ${e.confirmed}`,
    e.early > 0 && `ran before the first edit in ${e.early}`,
  ].filter(Boolean);
  const copy = () =>
    void api
      .copy(s.toml)
      .then(() => toast.success("Copied the step", { id: "copied" }))
      .catch((err) => toast.error("Couldn't copy", { description: String(err) }));
  return (
    <li className="min-w-0 rounded-lg border p-3">
      <div className="flex flex-wrap items-baseline gap-x-2">
        <span className="break-all font-mono text-[13px] font-medium">{s.name}</span>
        <span className={cn("text-[12px]", CONFIDENCE[s.confidence])}>{s.confidence}</span>
        <span className="text-[12px] text-muted-foreground">
          {s.scope === "team" ? "fits .clove.toml" : "names this machine's paths"}
        </span>
      </div>
      <p className="mt-1 text-[12px] text-muted-foreground">{why.join(" · ")}</p>
      <ul className="mt-2 flex flex-col gap-0.5 font-mono text-[11.5px] [overflow-wrap:anywhere]">
        {e.commands.map((c) => (
          <li key={`c-${c.text}`}>
            <span className="text-muted-foreground">ran ×{c.count} </span>
            {c.text}
          </li>
        ))}
        {e.errors.map((c) => (
          <li key={`e-${c.text}`}>
            <span className="text-muted-foreground">after ×{c.count} </span>
            <span className="text-destructive">{c.text}</span>
          </li>
        ))}
      </ul>
      <p className="mt-1 truncate text-[11.5px] text-muted-foreground">clones: {e.clones.join(", ")}</p>
      <pre className="mt-2 whitespace-pre-wrap rounded-md bg-muted/60 p-2 font-mono text-[11.5px] leading-relaxed [overflow-wrap:anywhere]">
        {s.toml}
      </pre>
      <div className="mt-2 flex flex-wrap items-center justify-end gap-2">
        <Button size="sm" variant="ghost" className="h-7 gap-1.5 text-[12px]" onClick={copy}>
          <Copy className="size-3.5" />
          Copy
        </Button>
        {confirm ? (
          <>
            <span className="text-[12px] text-muted-foreground">Add to your config for this repo?</span>
            <Button size="sm" variant="ghost" className="h-7 text-[12px]" onClick={() => setConfirm(false)}>
              Cancel
            </Button>
            <Button
              size="sm"
              className="h-7 text-[12px]"
              disabled={apply.isPending}
              onClick={() => apply.mutate(s.name, { onSettled: () => setConfirm(false) })}
            >
              Add it
            </Button>
          </>
        ) : (
          <Button size="sm" variant="outline" className="h-7 text-[12px]" onClick={() => setConfirm(true)}>
            Add to my config
          </Button>
        )}
      </div>
    </li>
  );
}
