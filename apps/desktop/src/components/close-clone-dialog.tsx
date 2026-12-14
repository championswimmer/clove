import { TriangleAlert } from "lucide-react";
import { useEffect, useState } from "react";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Switch } from "@/components/ui/switch";
import { closeSteps } from "@/lib/close";
import { startOp } from "@/lib/ops";
import { usePrs } from "@/lib/queries";
import { toast } from "@/lib/toast";
import { setUi, useUi } from "@/lib/ui";

/** Closes a clone's PR, then removes it and its branches (`clove close`), after listing what it will do. */
export function CloseCloneDialog() {
  const { close } = useUi();
  const c = close?.clone;
  const { data: prs } = usePrs(close?.root);
  const [keepRemote, setKeepRemote] = useState(false);
  const [force, setForce] = useState(false);

  useEffect(() => {
    if (close) {
      setKeepRemote(false);
      setForce(false);
    }
  }, [close]);

  const pr = (c && prs?.get(c.name)?.pr) ?? null;
  const steps = c ? closeSteps(c.name, c.branch, pr, keepRemote) : [];
  return (
    <AlertDialog open={!!close} onOpenChange={(o) => !o && setUi({ close: null })}>
      <AlertDialogContent width="md" className="gap-5">
        <AlertDialogHeader>
          <AlertDialogTitle className="text-[15px]">
            Close the PR of <span className="font-mono">{c?.name}</span>?
          </AlertDialogTitle>
          <AlertDialogDescription asChild>
            <ol className="list-decimal space-y-1 pl-5 text-[13px] leading-relaxed">
              {steps.map((s) => (
                <li key={s}>{s}</li>
              ))}
            </ol>
          </AlertDialogDescription>
        </AlertDialogHeader>

        {c?.dirty && (
          <div className="flex gap-2.5 rounded-lg border border-amber/30 bg-amber/[0.07] px-3 py-2.5 text-[12.5px] leading-relaxed">
            <TriangleAlert className="mt-0.5 size-4 shrink-0 text-amber" />
            <div>
              <div className="font-medium">This clone has uncommitted changes.</div>
              <label className="mt-2 flex items-center gap-2 text-muted-foreground">
                <Switch checked={force} onCheckedChange={setForce} className="scale-[0.8]" />
                Close anyway: the changes go to the trash with it
              </label>
            </div>
          </div>
        )}

        {c?.branch && (
          <label className="flex items-center justify-between gap-4 rounded-lg border px-3 py-2.5">
            <span className="text-[13px]">Keep the remote branch</span>
            <Switch checked={keepRemote} onCheckedChange={setKeepRemote} aria-label="Keep the remote branch" />
          </label>
        )}

        <AlertDialogFooter>
          <AlertDialogCancel className="h-8 text-[13px]">Cancel</AlertDialogCancel>
          <AlertDialogAction
            variant="destructive"
            disabled={!!c?.dirty && !force}
            className="h-8 text-[13px]"
            onClick={() => {
              if (!close) return;
              startOp({
                kind: "close",
                root: close.root,
                name: close.clone.name,
                force,
                keep_remote: keepRemote,
              }).catch((e) => toast.error(`Could not close ${close.clone.name}`, { description: String(e) }));
            }}
          >
            Close PR and remove
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}
