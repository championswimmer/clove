import type { QueryClient } from "@tanstack/react-query";
import { api } from "./api";
import { toast } from "./toast";
import { isNameClash, restoreAsName } from "./trash";
import type { Restored } from "./types";

export type Trashed = { root: string; id: string; name: string };

/**
 * Brings a clone back from the trash with a toast either way. When its name is
 * taken now, the error toast offers `<name>-restored` instead.
 */
export async function restoreFromTrash(
  qc: QueryClient,
  root: string,
  query: string,
  name: string,
  asName: string | null = null,
): Promise<Restored | null> {
  try {
    const r = await api.restoreTrash(root, query, asName);
    toast.success(`${r.clone.name} is back`, {
      description: r.note ?? (r.branch_created ? `Its branch came back too.` : undefined),
    });
    return r;
  } catch (e) {
    const message = e instanceof Error ? e.message : String(e);
    const other = restoreAsName(asName ?? name, []);
    toast.error(`Could not restore ${name}`, {
      description: message,
      action: isNameClash(message)
        ? { label: `Restore as ${other}`, onClick: () => void restoreFromTrash(qc, root, query, name, other) }
        : undefined,
    });
    return null;
  } finally {
    void qc.invalidateQueries();
  }
}

/** Undoes several removals with one toast. Restores in reverse, so a clone is back before its forks. */
export async function restoreAllFromTrash(qc: QueryClient, items: Trashed[]) {
  if (items.length === 1) return void restoreFromTrash(qc, items[0].root, items[0].id, items[0].name);
  const failed: string[] = [];
  for (const t of [...items].reverse()) {
    try {
      await api.restoreTrash(t.root, t.id, null);
    } catch (e) {
      failed.push(`${t.name}: ${e instanceof Error ? e.message : String(e)}`);
    }
  }
  void qc.invalidateQueries();
  if (failed.length === 0) toast.success(`${items.length} clones are back`);
  else
    toast.error(`Could not restore ${failed.length} of ${items.length} clones`, {
      description: `${failed.join(". ")}. The Trash page has them.`,
    });
}
