import { useQueryClient } from "@tanstack/react-query";
import { TriangleAlert } from "lucide-react";
import { type FormEvent, useEffect, useRef, useState } from "react";
import {
  AlertDialog,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import { api } from "@/lib/api";
import { CloveError } from "@/lib/errors";
import { toast } from "@/lib/toast";
import { setUi, useUi } from "@/lib/ui";

/** As clove_core::repo::sanitize_name: what the name will really be. */
function sanitize(s: string) {
  return s.replace(/[^A-Za-z0-9._-]/g, "-").replace(/^[-.]+|[-.]+$/g, "");
}

/**
 * Renames one clone (`clove rename`). The folder moves, so processes working
 * in the clone would lose their working directory: clove refuses and names
 * them, and "Rename anyway" passes force.
 */
export function RenameCloneDialog() {
  const { rename } = useUi();
  const qc = useQueryClient();
  const c = rename?.clone;
  const [name, setName] = useState("");
  const [keepBranch, setKeepBranch] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [inUse, setInUse] = useState(false);
  const [busy, setBusy] = useState(false);
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (rename) {
      setName(rename.clone.name);
      setKeepBranch(false);
      setError(null);
      setInUse(false);
      setBusy(false);
      // After the dialog's own focus handling.
      requestAnimationFrame(() => input.current?.select());
    }
  }, [rename]);

  const target = sanitize(name.trim());
  const close = () => setUi({ rename: null });

  const submit = async (force: boolean) => {
    if (!rename || !target || target === rename.clone.name || busy) return;
    setBusy(true);
    setError(null);
    setInUse(false);
    try {
      const done = await api.rename(rename.root, rename.clone.name, name.trim(), keepBranch, force);
      close();
      const branch =
        done.branch_renamed && done.old_branch && done.clone.branch
          ? `Branch ${done.old_branch} → ${done.clone.branch}.`
          : done.branch_note
            ? `${done.branch_note.charAt(0).toUpperCase()}${done.branch_note.slice(1)}.`
            : undefined;
      toast.success(`Renamed ${done.from} to ${done.clone.name}`, { description: branch });
    } catch (e) {
      setError(String(e));
      setInUse(e instanceof CloveError && e.kind === "in_use");
    } finally {
      setBusy(false);
      void qc.invalidateQueries();
    }
  };

  const onSubmit = (e: FormEvent) => {
    e.preventDefault();
    void submit(false);
  };

  return (
    <AlertDialog open={!!rename} onOpenChange={(o) => !o && close()}>
      <AlertDialogContent width="md" className="gap-5">
        <AlertDialogHeader>
          <AlertDialogTitle className="text-[15px]">
            Rename <span className="font-mono">{c?.name}</span>
          </AlertDialogTitle>
          <AlertDialogDescription className="text-[13px] leading-relaxed">
            {c?.placed
              ? "It stays in the folder it was made in (clove new --path); its disk image and git registration move to the new name."
              : "Its folder, disk image and git registration move to the new name, so its path changes."}
          </AlertDialogDescription>
        </AlertDialogHeader>

        <form onSubmit={onSubmit} className="flex flex-col gap-1.5">
          <Input
            ref={input}
            value={name}
            onChange={(e) => {
              setName(e.target.value);
              setError(null);
            }}
            spellCheck={false}
            autoCapitalize="off"
            autoCorrect="off"
            aria-label="New name"
            aria-invalid={!!error || (!!name.trim() && !target)}
            className="font-mono text-[13px]"
          />
          {target && target !== name.trim() && (
            <span className="text-[12px] text-muted-foreground">
              It will be named <span className="font-mono">{target}</span>.
            </span>
          )}
        </form>

        {c?.branch && (
          <label className="flex items-center justify-between gap-4 rounded-lg border px-3 py-2.5">
            <span className="text-[13px]">
              Keep branch <span className="font-mono text-[12.5px]">{c.branch}</span> as it is
              <span className="block text-[12px] text-muted-foreground">
                Otherwise it follows the new name when it was named after the clone and was never pushed.
              </span>
            </span>
            <Switch checked={keepBranch} onCheckedChange={setKeepBranch} />
          </label>
        )}

        {error && (
          <div className="flex gap-2.5 rounded-lg border border-amber/30 bg-amber/[0.07] px-3 py-2.5 text-[12.5px] leading-relaxed">
            <TriangleAlert className="mt-0.5 size-4 shrink-0 text-amber" />
            <div className="selectable">{error}</div>
          </div>
        )}

        <AlertDialogFooter>
          <AlertDialogCancel className="h-8 text-[13px]">Cancel</AlertDialogCancel>
          {inUse ? (
            <Button variant="destructive" className="h-8 text-[13px]" disabled={busy} onClick={() => void submit(true)}>
              Rename anyway
            </Button>
          ) : (
            <Button
              className="h-8 text-[13px]"
              disabled={busy || !target || target === c?.name}
              onClick={() => void submit(false)}
            >
              Rename
            </Button>
          )}
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}
